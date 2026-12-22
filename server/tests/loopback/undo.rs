//! The undo space over WebDAV and its routes.

use std::sync::Arc;
use std::{fs, io};

use server::config::Settings;
use server::host::{HostFs, HostSystem, Site};
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use server::state::Finished;
use server::undo::{self, Kind};

use crate::fixture::{Fixture, cia, wait_until};

/// A server with a file and a folder to change.
fn console() -> Fixture {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.root.join("games/deep")).unwrap();
    fs::write(fixture.root.join("games/a.txt"), b"alpha").unwrap();
    fs::write(fixture.root.join("games/deep/b.txt"), b"beta").unwrap();
    fixture
}

/// The undo entry of the newest finished job.
fn last_undo(fixture: &Fixture) -> Option<u32> {
    match fixture.state.finished().pop() {
        Some(Finished::Job(job)) => job.undo,
        _ => None,
    }
}

#[test]
fn a_client_delete_is_kept_and_listed_as_done() {
    let fixture = console();
    assert_eq!(fixture.call("DELETE", "/games/deep", &[], b"").status, 204);
    assert!(!fixture.root.join("games/deep").exists());
    let id = last_undo(&fixture).unwrap();
    assert_eq!(fs::read(fixture.root.join(format!("3ds/kgb/undo/{id}/0/b.txt"))).unwrap(), b"beta");
    // Mac metadata goes for good.
    fs::write(fixture.root.join("games/._a.txt"), b"meta").unwrap();
    assert_eq!(fixture.call("DELETE", "/games/._a.txt", &[], b"").status, 204);
    assert_eq!(last_undo(&fixture), Some(id));
}

#[test]
fn the_undo_space_is_hidden_from_clients() {
    let fixture = console();
    assert_eq!(fixture.call("DELETE", "/games/a.txt", &[], b"").status, 204);
    let id = last_undo(&fixture).unwrap();
    let listed = fixture.call("PROPFIND", "/3ds/kgb", &[("Depth", "1")], b"");
    assert_eq!(listed.status, 207);
    assert!(!listed.text().contains("undo"), "{}", listed.text());
    let kept = format!("/3ds/kgb/undo/{id}/0");
    for (method, path) in [("GET", kept.as_str()), ("PROPFIND", "/3ds/kgb/undo"), ("DELETE", kept.as_str())] {
        assert_eq!(fixture.call(method, path, &[], b"").status, 404, "{method} {path}");
    }
    let tree = fixture.call("GET", "/:api/tree?path=/3ds", &[], b"");
    assert!(tree.status == 200 && !tree.text().contains("undo"), "{}", tree.text());
    let refused = [
        fixture.call("PUT", "/3ds/kgb/undo/new.txt", &[], b"x").status,
        fixture.call("MKCOL", "/3ds/kgb/undo", &[], b"").status,
        fixture.call("MOVE", "/games/deep", &[("Destination", "/3ds/kgb/undo/deep")], b"").status,
        fixture.call("COPY", &kept, &[("Destination", "/stolen.txt")], b"").status,
    ];
    assert!(refused.iter().all(|status| *status >= 400), "{refused:?}");
    assert!(fixture.root.join("games/deep/b.txt").exists() && !fixture.root.join("stolen.txt").exists());
    assert_eq!(fs::read(fixture.root.join(&kept[1..])).unwrap(), b"alpha");
}

#[test]
fn a_package_in_the_undo_space_is_not_installed_by_its_path() {
    let fixture = console();
    fs::write(fixture.root.join("games/deep/game.cia"), cia(0x0004_0000_00AB_C000, 1024)).unwrap();
    assert_eq!(fixture.call("DELETE", "/games/deep", &[], b"").status, 204);
    let kept = format!("3ds/kgb/undo/{}/0/game.cia", last_undo(&fixture).unwrap());
    for deletes in ["", "&delete=1"] {
        let refused = answer(&fixture, "POST", &format!("/:api/install?path=/{kept}{deletes}"), 403);
        assert!(refused.contains("kept for undo only"), "{refused}");
    }
    assert!(fixture.root.join(&kept).exists() && fixture.state.transfers().is_empty());
}

/// The fixture's card as the app sees it.
fn card(fixture: &Fixture) -> HostFs {
    HostFs::new(&fixture.root).unwrap()
}

#[test]
fn an_upload_over_a_file_keeps_the_old_one() {
    let fixture = console();
    assert_eq!(fixture.call("PUT", "/games/a.txt", &[], b"new").status, 204);
    assert_eq!(fs::read(fixture.root.join("games/a.txt")).unwrap(), b"new");
    let id = last_undo(&fixture).unwrap();
    let entry = &undo::entries(&card(&fixture), &fixture.state).unwrap()[0];
    assert_eq!((entry.id, entry.items[0].kind, entry.bytes()), (id, Kind::Replaced, 5));
    let restored = undo::restore(&card(&fixture), &fixture.state, id).unwrap();
    // The old file takes its name back.
    assert_eq!(restored.placed[0].at, "/games/a.txt");
    assert_eq!(fs::read(fixture.root.join("games/a.txt")).unwrap(), b"alpha");
    undo::restore(&card(&fixture), &fixture.state, restored.kept.unwrap()).unwrap();
    assert_eq!(fs::read(fixture.root.join("games/a.txt")).unwrap(), b"new");
    // A new file replaces nothing.
    assert_eq!(fixture.call("PUT", "/games/c.txt", &[], b"c").status, 201);
    assert_eq!(last_undo(&fixture), None);
}

#[test]
fn a_move_over_a_folder_comes_back_whole() {
    let fixture = console();
    fs::create_dir_all(fixture.root.join("other")).unwrap();
    fs::write(fixture.root.join("other/b.txt"), b"other").unwrap();
    assert_eq!(fixture.call("MOVE", "/other", &[("Destination", "/games/deep")], b"").status, 204);
    assert_eq!(fs::read(fixture.root.join("games/deep/b.txt")).unwrap(), b"other");
    let id = last_undo(&fixture).unwrap();
    let kinds: Vec<Kind> =
        undo::entries(&card(&fixture), &fixture.state).unwrap()[0].items.iter().map(|i| i.kind).collect();
    assert_eq!(kinds, [Kind::Replaced, Kind::Moved]);
    undo::restore(&card(&fixture), &fixture.state, id).unwrap();
    assert_eq!(fs::read(fixture.root.join("other/b.txt")).unwrap(), b"other");
    assert_eq!(fs::read(fixture.root.join("games/deep/b.txt")).unwrap(), b"beta");
}

#[test]
fn copies_over_files_moves_and_new_spellings_can_be_undone() {
    let fixture = console();
    fs::write(fixture.root.join("c.txt"), b"copy").unwrap();
    assert_eq!(fixture.call("COPY", "/c.txt", &[("Destination", "/games/a.txt")], b"").status, 204);
    let copied = last_undo(&fixture).unwrap();
    assert_eq!(fixture.call("MOVE", "/c.txt", &[("Destination", "/games/c.txt")], b"").status, 201);
    let moved = last_undo(&fixture).unwrap();
    assert_eq!(fixture.call("MOVE", "/games/deep", &[("Destination", "/games/DEEP")], b"").status, 201);
    let respelled = last_undo(&fixture).unwrap();
    for id in [respelled, moved, copied] {
        undo::restore(&card(&fixture), &fixture.state, id).unwrap();
    }
    assert_eq!(fs::read(fixture.root.join("c.txt")).unwrap(), b"copy");
    assert_eq!(fs::read(fixture.root.join("games/a.txt")).unwrap(), b"alpha");
    let names: Vec<String> = fs::read_dir(fixture.root.join("games"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(names.iter().any(|name| name == "deep"), "{names:?}");
    // Left: the copy that undoing the replace set aside.
    let left = undo::entries(&card(&fixture), &fixture.state).unwrap();
    assert_eq!((left.len(), left[0].items[0].path.as_str()), (1, "/games/a.txt"));
}

/// The JSON text of a call that answered `status`.
fn answer(fixture: &Fixture, method: &str, path: &str, status: u16) -> String {
    let reply = fixture.call(method, path, &[], b"");
    assert_eq!(reply.status, status, "{method} {path}: {}", reply.text());
    reply.text().to_string()
}

#[test]
fn the_routes_list_restore_and_forget() {
    let fixture = console();
    assert_eq!(fixture.call("DELETE", "/games/a.txt", &[], b"").status, 204);
    let first = last_undo(&fixture).unwrap();
    assert_eq!(fixture.call("DELETE", "/games/deep", &[], b"").status, 204);
    let second = last_undo(&fixture).unwrap();
    let listed = answer(&fixture, "GET", "/:api/undo", 200);
    let kept = undo::entries(&card(&fixture), &fixture.state).unwrap();
    let when = |id: u32| kept.iter().find(|entry| entry.id == id).unwrap().when;
    let entry = |id: u32, path: &str, is_folder: bool, bytes: u64| {
        let item =
            format!("{{\"kind\":\"deleted\",\"path\":\"{path}\",\"to\":null,\"dir\":{is_folder},\"bytes\":{bytes}}}");
        format!("{{\"id\":{id},\"when\":{},\"bytes\":{bytes},\"tickets\":0,\"items\":[{item}]}}", when(id))
    };
    let expected = format!(
        "{{\"size\":134217728,\"used\":9,\"entries\":[{},{}]}}",
        entry(second, "/games/deep", true, 4),
        entry(first, "/games/a.txt", false, 5)
    );
    assert_eq!(listed, expected);
    let restored = answer(&fixture, "POST", &format!("/:api/undo/restore?id={first}"), 200);
    let placed = format!("{{\"id\":{first},\"restored\":[{{\"path\":\"/games/a.txt\",\"at\":\"/games/a.txt\"}}],");
    assert_eq!(restored, placed + "\"missing\":[],\"failed\":[],\"kept\":null}");
    assert_eq!(fs::read(fixture.root.join("games/a.txt")).unwrap(), b"alpha");
    assert!(answer(&fixture, "POST", &format!("/:api/undo/restore?id={first}"), 404).contains("undo_gone"));
    assert!(answer(&fixture, "POST", "/:api/undo/forget?id=x", 400).contains("invalid_undo_id"));
    let forgotten = answer(&fixture, "POST", &format!("/:api/undo/forget?id={second}"), 200);
    assert_eq!(forgotten, format!("{{\"id\":{second},\"bytes\":4}}"));
    assert!(!fixture.root.join(format!("3ds/kgb/undo/{second}")).exists() && !fixture.root.join("games/deep").exists());
    assert_eq!(answer(&fixture, "GET", "/:api/undo", 200), "{\"size\":134217728,\"used\":0,\"entries\":[]}");
    assert_eq!(fixture.call("POST", "/:api/undo/clear", &[], b"").status, 404);
    let titles: Vec<String> = fixture
        .state
        .finished()
        .iter()
        .filter_map(|done| match done {
            Finished::Job(job) => Some(job.job.title(lang::Language::DEFAULT.locale())),
            Finished::Install(_) => None,
        })
        .collect();
    assert!(
        titles.iter().any(|title| title == "Undo a.txt") && titles.iter().any(|title| title == "Delete deep"),
        "{titles:?}"
    );
}

#[test]
fn an_entry_of_ticket_copies_says_so_and_only_the_console_forgets_it() {
    let fixture = console();
    let (card, state) = (card(&fixture), &fixture.state);
    let job = state.begin(
        server::state::Job::new(server::state::Kind::Delete, server::state::Subject::UnusedTickets),
        1,
        server::state::Reach::Anywhere,
    );
    let items = vec![undo::Item::ticket(0x0004_0000_0019_4F00, 4)];
    let mut keeping = undo::Keeping::plan(&card, state, undo::limit_now(state), items).unwrap().unwrap();
    keeping.write(0, b"tick").unwrap();
    let id = keeping.close(Some(&job.transfer)).unwrap().unwrap();
    job.end(server::state::JobEnd::Done);
    assert!(answer(&fixture, "GET", "/:api/undo", 200).contains("\"tickets\":1"));
    assert!(answer(&fixture, "GET", "/:api/recent", 200).contains(&format!("\"tickets\":true,\"undo\":{id}")));
    let refused = answer(&fixture, "POST", &format!("/:api/undo/forget?id={id}"), 403);
    assert!(refused.contains("undo_holds_tickets"), "{refused}");
    assert_eq!(undo::entries(&card, state).unwrap().len(), 1);
    undo::forget(&card, state, id, undo::Warned::OfTickets).unwrap();
    assert!(undo::entries(&card, state).unwrap().is_empty());
}

#[test]
fn the_routes_need_the_pin_and_their_methods() {
    let settings = Settings::default();
    let fixture = Fixture::configured(&settings, HostSystem::default(), None);
    for (method, path) in
        [("GET", "/:api/undo"), ("POST", "/:api/undo/forget?id=1"), ("POST", "/:api/undo/restore?id=1")]
    {
        assert_eq!(fixture.call(method, path, &[], b"").status, 401, "{method} {path}");
    }
    let open = Fixture::new();
    assert_eq!(open.call("GET", "/:api/undo/forget", &[], b"").status, 405);
    assert_eq!(open.call("POST", "/:api/undo", &[], b"").status, 405);
}

/// Room on the small card, in bytes.
const SMALL_CARD: u64 = 64 * 1024;

/// A card whose free room is `SMALL_CARD` less its files.
struct SmallCard(HostFs);

fn used(path: &std::path::Path) -> u64 {
    let each = |entry: fs::DirEntry| match entry.metadata() {
        Ok(meta) if meta.is_dir() => used(&entry.path()),
        Ok(meta) => meta.len(),
        Err(_) => 0,
    };
    fs::read_dir(path).map_or(0, |list| list.filter_map(Result::ok).map(each).sum())
}

impl SmallCard {
    /// Refuses new files and folders once the card is full.
    fn has_room(&self) -> io::Result<()> {
        if used(self.0.root()) >= SMALL_CARD { Err(io::ErrorKind::StorageFull.into()) } else { Ok(()) }
    }
}

impl Fs for SmallCard {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.0.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.0.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.0.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.has_room()?;
        self.0.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.0.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.has_room()?;
        self.0.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.0.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.0.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.0.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        Ok(Space { free: SMALL_CARD.saturating_sub(used(self.0.root())), total: SMALL_CARD })
    }
}

#[test]
fn an_upload_without_room_clears_the_oldest_entries_first() {
    let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
    let fixture = Fixture::over(&quiet, HostSystem::default(), None, |fs| Arc::new(SmallCard(fs)));
    fs::write(fixture.root.join("old.bin"), vec![1; 40 * 1024]).unwrap();
    assert_eq!(fixture.call("DELETE", "/old.bin", &[], b"").status, 204);
    assert_eq!(undo::entries(&card(&fixture), &fixture.state).unwrap().len(), 1);
    assert_eq!(fixture.call("PUT", "/new.bin", &[], &vec![2; 30 * 1024]).status, 201);
    assert_eq!(fs::read(fixture.root.join("new.bin")).unwrap().len(), 30 * 1024);
    assert!(undo::entries(&card(&fixture), &fixture.state).unwrap().is_empty());
    assert!(
        fixture.logged().iter().any(|line| line.contains("CLEAR 1 oldest undo entry 40.0K")),
        "{:?}",
        fixture.logged()
    );
    // Still too large: refused, nothing lost.
    assert_eq!(fixture.call("PUT", "/huge.bin", &[], &vec![3; 60 * 1024]).status, 507);
    assert!(fixture.root.join("new.bin").exists());
}

#[test]
fn an_extract_without_room_clears_the_oldest_entries_first() {
    let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
    let fixture = Fixture::over(&quiet, HostSystem::default(), None, |fs| Arc::new(SmallCard(fs)));
    fs::write(fixture.root.join("old.bin"), vec![1; 40 * 1024]).unwrap();
    assert_eq!(fixture.call("DELETE", "/old.bin", &[], b"").status, 204);
    fs::write(fixture.root.join("pack.zip"), crate::extract::archive("big.bin", &vec![2; 20 * 1024])).unwrap();
    let started = fixture.call("POST", "/:api/extract?path=/pack.zip", &[], b"");
    assert_eq!(started.status, 202, "{}", started.text());
    wait_until(|| fixture.root.join("pack/big.bin").metadata().is_ok_and(|meta| meta.len() == 20 * 1024));
    assert!(undo::entries(&card(&fixture), &fixture.state).unwrap().is_empty());
}

#[test]
fn an_upload_over_a_file_a_full_card_cannot_keep_is_refused() {
    let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
    let fixture = Fixture::over(&quiet, HostSystem::default(), None, |fs| Arc::new(SmallCard(fs)));
    fs::write(fixture.root.join("save.sav"), vec![1; 1024]).unwrap();
    // The new save fills the card to the last byte.
    let filler = SMALL_CARD - used(&fixture.root) - 2048;
    fs::write(fixture.root.join("filler.bin"), vec![0; usize::try_from(filler).unwrap()]).unwrap();
    assert_eq!(fixture.call("PUT", "/save.sav", &[], &vec![2; 2048]).status, 507);
    assert_eq!(fs::read(fixture.root.join("save.sav")).unwrap(), vec![1; 1024]);
    assert!(fixture.logged().iter().any(|line| line.contains("KEEP save.sav for undo: ")), "{:?}", fixture.logged());
}

#[test]
fn a_link_finds_room_in_free_space_alone_where_an_installed_upload_clears_the_oldest() {
    let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
    let system = HostSystem::default();
    let sites = system.sites.clone();
    let fixture = Fixture::over(&quiet, system, None, |fs| Arc::new(SmallCard(fs)));
    fs::write(fixture.root.join("old.bin"), vec![1; 40 * 1024]).unwrap();
    assert_eq!(fixture.call("DELETE", "/old.bin", &[], b"").status, 204);
    let package = cia(0x0004_0000_00AB_C000, 30 * 1024);
    let link = "http://192.168.1.20/game.cia";
    sites.serve(link, Site::Body { bytes: package.clone(), length: Some(package.len() as u64) });
    assert_eq!(fixture.call("POST", "/:api/install", &[("Content-Type", "text/plain")], link.as_bytes()).status, 202);
    wait_until(|| !fixture.state.finished_installs().is_empty());
    let ended = fixture.state.finished_installs().remove(0).failure.map(|fault| fault.failure.key());
    assert_eq!(ended, Some("sd_full"));
    assert_eq!(undo::entries(&card(&fixture), &fixture.state).unwrap().len(), 1);
    assert_eq!(fixture.call("PUT", "/:api/install/game.cia", &[], &package).status, 201);
    assert!(undo::entries(&card(&fixture), &fixture.state).unwrap().is_empty());
}
