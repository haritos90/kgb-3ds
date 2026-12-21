//! What a replace on the console sets aside stays unread.

use std::fs;
use std::io;
use std::sync::Mutex;

use server::files::{Job, begin, run_as};
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use server::state::Reach;
use server::storage::joined::Storages;
use server::storage::{OnClash, Storage};

use super::{MARK, bytes_of, console, part_of, row, shows_bytes};
use crate::fixture::{Client, Fixture, nand_root};
use crate::nand::NAND_BASIC;

/// A folder a replace sets aside.
struct Area {
    /// The shared folder of its NAND part.
    shared: &'static str,
    /// The folder holding it, as the console names it.
    parent: &'static str,
    /// Its name, and where it lies inside its NAND part.
    folder: &'static str,
    place: &'static str,
    held: &'static [&'static str],
}

/// `rw/sys` in CTR NAND.
const CTR: Area = Area {
    shared: "!ctrnand",
    parent: "/:ctrnand/rw",
    folder: "sys",
    place: "rw/sys",
    held: &["SecureInfo_A", "SecureInfo_B", "SecureInfo_C", "LocalFriendCodeSeed_A", "LocalFriendCodeSeed_B"],
};
/// `sys` in TWL NAND.
const TWL: Area = Area {
    shared: "!twlnand",
    parent: "/:twlnand",
    folder: "sys",
    place: "sys",
    held: &["HWINFO_S.dat", "HWINFO_N.dat", "dev.kp"],
};

/// What runs before each removal; an error refuses it.
type Hook<'a> = &'a (dyn Fn(&str) -> io::Result<()> + Sync);

/// The console's storages, calling `hook` before each removal.
struct Hooked<'a> {
    inner: Storages,
    hook: Hook<'a>,
}

impl Fs for Hooked<'_> {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        (self.hook)(path)?;
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        (self.hook)(path)?;
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

/// Copies `source` into `target` with Replace, as the console does.
fn copy_over(fixture: &Fixture, hook: Hook<'_>, source: &str, target: &str) {
    let part = if target.starts_with("/:twlnand") { Storage::TwlNand } else { Storage::CtrNand };
    let fs = Hooked { inner: fixture.storages.with_nand_writes().toward(part), hook };
    let sources = [source.to_string()];
    run_as(
        begin(&fixture.state, Job::Copy, &sources, Reach::Console),
        &fs,
        &fixture.state,
        Job::Copy,
        &sources,
        target,
        OnClash::Replace,
    );
}

/// A replacement for `file` on the card, under `folder`.
fn restore(fixture: &Fixture, folder: &str, file: &str) {
    fs::create_dir_all(fixture.root.join(folder)).unwrap();
    fs::write(fixture.root.join(folder).join(file), b"replacement").unwrap();
}

/// The shared path of the set-aside entry `path` lies in.
fn aside_of(path: &str) -> Option<String> {
    let end = path.find("-old")? + "-old".len();
    Some(path[..end].replacen("/:ctrnand", "/!ctrnand", 1).replacen("/:twlnand", "/!twlnand", 1))
}

fn get(port: u16, path: &str) -> (u16, Vec<u8>) {
    let answer = Client::new(port).request("GET", path, &[NAND_BASIC], b"");
    (answer.status, answer.body)
}

fn listed(port: u16, folder: &str) -> String {
    Client::new(port).request("GET", &format!("/:api/ls?path={folder}"), &[NAND_BASIC], b"").text().to_string()
}

/// Each answer that carried bytes of a made-up file.
fn shown(answers: &[(String, u16, Vec<u8>)]) -> Vec<String> {
    let has_mark = |body: &[u8]| body.windows(MARK.len()).any(|window| window == MARK.as_bytes());
    answers.iter().filter(|(_, _, body)| has_mark(body)).map(|(path, status, _)| format!("{path} {status}")).collect()
}

/// Replaces a file of `area`, asking for the old one.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn replace_a_file(area: &Area) {
    let fixture = console();
    let file = area.held[0];
    restore(&fixture, "restore", file);
    let port = fixture.server.port();
    let seen = Mutex::new(None);
    let hook = |path: &str| {
        let mut seen = seen.lock().unwrap();
        if seen.is_none()
            && let Some(aside) = aside_of(path)
        {
            let (status, body) = get(port, &aside);
            *seen = Some((aside, status, body, listed(port, &format!("/{}/{}", area.shared, area.place))));
        }
        Ok(())
    };
    copy_over(&fixture, &hook, &format!("/restore/{file}"), &format!("{}/{}", area.parent, area.folder));
    let part = nand_root(&fixture.root, part_of(area.shared));
    assert_eq!(fs::read(part.join(area.place).join(file)).unwrap(), b"replacement");
    let (aside, status, body, rows) =
        seen.into_inner().unwrap().unwrap_or_else(|| panic!("the replace set the old file aside"));
    assert_eq!(shown(&[(aside.clone(), status, body)]), Vec::<String>::new());
    assert_eq!(status, 403, "{aside}");
    let name = aside.rsplit('/').next().unwrap();
    assert!(row(&rows, name).contains("\"unreadable\":true"), "{rows}");
}

#[test]
fn a_file_set_aside_by_a_replace_is_refused_and_marked_meanwhile() {
    replace_a_file(&CTR);
}

#[test]
fn a_dsi_file_set_aside_by_a_replace_is_refused_and_marked_meanwhile() {
    replace_a_file(&TWL);
}

/// Asks for each file of `area` inside the folder `aside`.
fn ask_inside(port: u16, area: &Area, aside: &str) -> Vec<(String, u16, Vec<u8>)> {
    let ask = |name: &&str| {
        let path = format!("{aside}/{name}");
        let (status, body) = get(port, &path);
        (path, status, body)
    };
    area.held.iter().map(ask).collect()
}

/// Replaces `area`'s folder, asking for the old one meanwhile.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn replace_the_folder(area: &Area) {
    let fixture = console();
    restore(&fixture, &format!("restore/{}", area.folder), area.held[0]);
    let port = fixture.server.port();
    let seen = Mutex::new(None);
    let hook = |path: &str| {
        let mut seen = seen.lock().unwrap();
        if seen.is_none()
            && let Some(aside) = aside_of(path)
        {
            *seen = Some((ask_inside(port, area, &aside), listed(port, &aside)));
        }
        Ok(())
    };
    copy_over(&fixture, &hook, &format!("/restore/{}", area.folder), area.parent);
    let (answers, rows) = seen.into_inner().unwrap().unwrap_or_else(|| panic!("the replace set the old folder aside"));
    assert_eq!(shown(&answers), Vec::<String>::new());
    assert!(answers.iter().all(|(_, status, _)| *status == 403), "{answers:?}");
    for name in area.held {
        assert!(row(&rows, name).contains("\"unreadable\":true"), "{name}: {rows}");
    }
}

#[test]
fn a_folder_set_aside_by_a_replace_is_refused_and_marked_meanwhile() {
    replace_the_folder(&CTR);
}

#[test]
fn a_dsi_folder_set_aside_by_a_replace_is_refused_and_marked_meanwhile() {
    replace_the_folder(&TWL);
}

/// Cancels the replace of `area`'s folder as the old goes.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn cancel_the_replace(area: &Area) {
    let fixture = console();
    restore(&fixture, &format!("restore/{}", area.folder), area.held[0]);
    let port = fixture.server.port();
    let cancelled = Mutex::new(None);
    // A client, then the console, cancel as the old goes.
    let hook = |path: &str| {
        let mut cancelled = cancelled.lock().unwrap();
        if cancelled.is_none()
            && let Some(aside) = aside_of(path)
        {
            let answer = Client::new(port).request("POST", "/:api/cancel?every=1", &[NAND_BASIC], b"");
            *cancelled = Some((aside, answer.text().to_string(), fixture.state.cancel_all()));
        }
        Ok(())
    };
    copy_over(&fixture, &hook, &format!("/restore/{}", area.folder), area.parent);
    let (aside, answer, by_console) =
        cancelled.into_inner().unwrap().unwrap_or_else(|| panic!("the replace set the old folder aside"));
    assert_eq!(answer, "{\"cancelled\":0,\"skipped\":1}", "the network leaves a NAND job alone");
    assert_eq!(by_console, 1);
    assert!(fixture.state.transfers().is_empty());
    let part = nand_root(&fixture.root, part_of(area.shared));
    assert!(!part.join(aside.trim_start_matches(&format!("/{}/", area.shared))).exists(), "{aside} went whole");
    let mut names: Vec<String> = fs::read_dir(part.join(area.place))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, [area.held[0]]);
    assert_eq!(fs::read(part.join(area.place).join(area.held[0])).unwrap(), b"replacement");
}

#[test]
fn a_replace_cancelled_midway_still_drops_its_whole_old_folder() {
    cancel_the_replace(&CTR);
}

#[test]
fn a_replace_cancelled_midway_still_drops_a_whole_dsi_folder() {
    cancel_the_replace(&TWL);
}

/// Replaces `area`'s folder; one old file refuses to go.
fn strand_the_old(area: &Area) {
    let fixture = console();
    restore(&fixture, &format!("restore/{}", area.folder), area.held[0]);
    let port = fixture.server.port();
    let stuck = area.held[1];
    let hook = |path: &str| {
        let refuses = path.ends_with(&format!("/{stuck}")) && aside_of(path).is_some();
        if refuses { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(()) }
    };
    copy_over(&fixture, &hook, &format!("/restore/{}", area.folder), area.parent);
    let aside = aside_of(&format!("{}/.{}.kgb-old", area.parent, area.folder)).unwrap();
    let part = nand_root(&fixture.root, part_of(area.shared));
    assert_eq!(fs::read(part.join(area.place).join(area.held[0])).unwrap(), b"replacement");
    let left = part.join(aside.trim_start_matches(&format!("/{}/", area.shared)));
    let kept: Vec<&str> = area.held.iter().copied().filter(|name| left.join(name).exists()).collect();
    assert!(kept.contains(&stuck), "the refused file stays in {}", left.display());
    for name in &kept {
        assert_eq!(fs::read(left.join(name)).unwrap(), bytes_of(&format!("{}/{name}", area.place)));
    }
    let said = format!("REMOVE {}/.{}.kgb-old: ", area.parent, area.folder);
    assert!(fixture.logged().iter().any(|line| line.starts_with(&said)), "{:?}", fixture.logged());
    let answers = ask_inside(port, area, &aside);
    assert_eq!(shown(&answers), Vec::<String>::new());
    let is_kept = |path: &str| kept.iter().any(|name| path.ends_with(&format!("/{name}")));
    assert!(answers.iter().all(|(path, status, _)| *status == if is_kept(path) { 403 } else { 404 }), "{answers:?}");
    let tree = Client::new(port).request("GET", &format!("/:api/tree?path={aside}"), &[NAND_BASIC], b"");
    assert!(!shows_bytes(&tree) && tree.text().matches("\"unreadable\":true").count() >= kept.len());
}

#[test]
fn an_old_folder_a_removal_leaves_stays_refused_and_is_logged() {
    strand_the_old(&CTR);
}

#[test]
fn an_old_dsi_folder_a_removal_leaves_stays_refused_and_is_logged() {
    strand_the_old(&TWL);
}
