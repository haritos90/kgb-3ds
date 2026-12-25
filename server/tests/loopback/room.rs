//! Undo entries leave only for bytes that arrived.

use std::fs;
use std::sync::Arc;

use server::config::Settings;
use server::files::{Job, begin, run_as};
use server::host::{HostFs, HostSystem, Making};
use server::platform::Fs as _;
use server::state::Reach;
use server::storage::joined::Storages;
use server::storage::{OnClash, Storage};

use crate::extract::archive;
use crate::fixture::{Client, Fixture, cia, nand_root, ranged, wait_until};
use crate::small_card::{SmallCard, UNREADABLE, used};
use crate::undo::card;

const MB: usize = 1 << 20;
/// Room on the card, in bytes.
const CARD: u64 = 4 << 20;

/// A card with `kept` entries of 1 MB in undo.
fn console(kept: usize) -> Fixture {
    let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
    let fixture = Fixture::over(&quiet, HostSystem::default(), None, |fs| Arc::new(SmallCard::<CARD>::new(fs)));
    for at in 0..kept {
        fs::write(fixture.root.join(format!("old-{at}.bin")), vec![1; MB]).unwrap();
        assert_eq!(fixture.call("DELETE", &format!("/old-{at}.bin"), &[], b"").status, 204);
    }
    fixture
}

/// The undo entries, oldest first.
pub fn kept(fixture: &Fixture) -> Vec<u32> {
    server::undo::entries(&card(fixture), &fixture.state).unwrap().iter().map(|entry| entry.id).collect()
}

/// Starts a PUT of `total` bytes, sending `sent` of them.
pub fn begun(fixture: &Fixture, path: &str, total: usize, sent: usize) -> Client {
    let before = fixture.state.received_bytes();
    let mut client = fixture.connect();
    client.send(format!("PUT {path} HTTP/1.1\r\nHost: x\r\nContent-Length: {total}\r\n\r\n").as_bytes());
    client.send(&vec![7; sent]);
    wait_until(|| fixture.state.received_bytes() >= before + sent as u64);
    client
}

/// Sends half of a file and lets go without waiting.
pub fn cut_off(fixture: &Fixture, path: &str, size: usize) {
    let mut client = fixture.connect();
    client.send(format!("PUT {path} HTTP/1.1\r\nHost: x\r\nContent-Length: {size}\r\n\r\n").as_bytes());
    client.send(&vec![1; size / 2]);
}

/// Starts installing `package`, sending `sent` bytes of it.
pub fn installing(fixture: &Fixture, package: &[u8], sent: usize) -> Client {
    let before = fixture.state.received_bytes();
    let mut client = fixture.connect();
    let head = format!("PUT /:api/install/a.cia HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n", package.len());
    client.send(head.as_bytes());
    client.send(&package[..sent]);
    wait_until(|| fixture.state.received_bytes() >= before + sent as u64);
    client
}

/// Waits until the last request and its job ended.
pub fn at_rest(fixture: &Fixture) {
    wait_until(|| fixture.state.transfers().is_empty());
}

fn has(fixture: &Fixture, path: &str) -> bool {
    fixture.root.join(path).exists()
}

/// Names in the card's root that a stopped upload left.
fn parts(fixture: &Fixture) -> usize {
    let is_part = |entry: &fs::DirEntry| entry.file_name().to_string_lossy().ends_with("part");
    fs::read_dir(&fixture.root).unwrap().filter_map(Result::ok).filter(is_part).count()
}

#[test]
fn an_upload_cancelled_after_one_percent_costs_no_entry() {
    let fixture = console(3);
    let mut client = begun(&fixture, "/big.bin", 3 * MB, 3 * MB / 100);
    let id = fixture.state.transfers()[0].id();
    assert_eq!(fixture.call("POST", &format!("/:api/cancel?id={id}"), &[], b"").status, 200);
    client.send(&vec![7; MB / 8]);
    at_rest(&fixture);
    assert_eq!((kept(&fixture).len(), parts(&fixture), has(&fixture, "big.bin")), (3, 0, false));
}

#[test]
fn a_head_without_a_body_costs_no_entry() {
    let fixture = console(3);
    for path in ["/big.bin", "/:api/install/big.cia"] {
        fixture.logged_at_rest();
        let client = begun(&fixture, path, 3 * MB, 0);
        wait_until(|| fixture.state.connections() > 0);
        drop(client);
    }
    fixture.logged_at_rest();
    assert_eq!((kept(&fixture).len(), parts(&fixture)), (3, 0));
}

#[test]
fn a_broken_upload_costs_the_entries_its_bytes_needed() {
    let fixture = console(3);
    let before = kept(&fixture);
    // About 1 MB is free; the second needs an entry.
    drop(begun(&fixture, "/big.bin", 3 * MB, 3 * MB / 2));
    fixture.logged_at_rest();
    assert_eq!(kept(&fixture), before[1..], "the oldest left");
    assert_eq!((parts(&fixture), has(&fixture, "big.bin")), (0, false));
}

#[test]
fn a_whole_upload_leaves_the_entries_it_did_not_need() {
    let fixture = console(3);
    let before = kept(&fixture);
    assert_eq!(fixture.call("PUT", "/big.bin", &[], &vec![2; 5 * MB / 2]).status, 201);
    assert_eq!(fs::read(fixture.root.join("big.bin")).unwrap(), vec![2; 5 * MB / 2]);
    assert_eq!(kept(&fixture), before[2..]);
    // Not even an empty undo space holds it.
    assert_eq!(fixture.call("PUT", "/huge.bin", &[], &vec![2; 3 * MB]).status, 507);
    assert_eq!(kept(&fixture), before[2..]);
}

#[test]
fn a_card_that_fills_in_the_middle_costs_no_more_entries() {
    let fixture = console(1);
    fs::write(fixture.root.join("big.bin"), b"old").unwrap();
    let mut client = begun(&fixture, "/big.bin", 7 * MB / 2, MB);
    // Another program fills what the plan counted on.
    fs::write(fixture.root.join("other.bin"), vec![3; 3 * MB / 2]).unwrap();
    client.send(&vec![7; 5 * MB / 2]);
    at_rest(&fixture);
    assert_eq!(client.response(false).status, 507);
    assert_eq!((kept(&fixture).len(), parts(&fixture)), (1, 0));
    assert_eq!(fs::read(fixture.root.join("big.bin")).unwrap(), b"old");
}

#[test]
fn two_uploads_at_once_never_count_the_same_room() {
    let fixture = console(0);
    let mut first = begun(&fixture, "/first.bin", 5 * MB / 2, MB);
    assert_eq!(fixture.call("PUT", "/second.bin", &[], &vec![2; 2 * MB]).status, 507);
    first.send(&vec![7; 3 * MB / 2]);
    assert_eq!(first.response(false).status, 201);
    // With entries to go, the second takes those instead.
    let fixture = console(2);
    let mut first = begun(&fixture, "/first.bin", 3 * MB / 2, MB);
    assert_eq!(fixture.call("PUT", "/second.bin", &[], &vec![2; MB]).status, 201);
    assert_eq!(kept(&fixture).len(), 1);
    first.send(&vec![7; MB / 2]);
    assert_eq!(first.response(false).status, 201);
    assert_eq!(kept(&fixture).len(), 1);
}

#[test]
fn an_upload_beside_a_waiting_package_leaves_its_room() {
    let fixture = console(0);
    let hold = fixture.installer.hold().unwrap();
    let package = cia(0x0004_0000_00AB_C100, 5 * MB / 2);
    let mut sending = installing(&fixture, &package, MB);
    assert_eq!(fixture.call("PUT", "/second.bin", &[], &vec![2; 2 * MB]).status, 507);
    sending.send(&package[MB..]);
    assert_eq!(sending.response(false).status, 202);
    drop(hold);
    wait_until(|| !fixture.state.is_installing());
}

#[test]
fn an_upload_beside_an_install_leaves_its_room() {
    let fixture = console(0);
    let package = cia(0x0004_0000_00AB_C300, 5 * MB / 2);
    let mut client = installing(&fixture, &package, MB);
    assert_eq!(fixture.call("PUT", "/second.bin", &[], &vec![2; 5 * MB / 2]).status, 507);
    client.send(&package[MB..]);
    assert_eq!(client.response(false).status, 201);
    assert_eq!(fixture.call("PUT", "/second.bin", &[], &vec![2; 5 * MB / 2]).status, 201);
}

#[test]
fn a_waiting_card_package_that_is_cancelled_costs_no_entry() {
    let fixture = console(1);
    fs::write(fixture.root.join("a.cia"), cia(0x0004_0000_00AB_C400, 7 * MB / 4)).unwrap();
    let hold = fixture.installer.hold().unwrap();
    assert_eq!(fixture.call("POST", "/:api/install?path=/a.cia", &[], b"").status, 202);
    let id = fixture.state.transfers()[0].id();
    assert_eq!(fixture.call("POST", &format!("/:api/cancel?id={id}"), &[], b"").status, 200);
    drop(hold);
    at_rest(&fixture);
    assert_eq!((kept(&fixture).len(), has(&fixture, "a.cia")), (1, true));
}

#[test]
fn an_undo_while_an_upload_runs_brings_the_file_back_whole() {
    let fixture = console(3);
    let before = kept(&fixture);
    let mut client = begun(&fixture, "/big.bin", 7 * MB / 2, MB / 2);
    let restored = fixture.call("POST", &format!("/:api/undo/restore?id={}", before[2]), &[], b"");
    assert!(restored.status < 300, "{}", restored.text());
    wait_until(|| has(&fixture, "old-2.bin"));
    client.send(&vec![7; 3 * MB]);
    assert_eq!(client.response(false).status, 507);
    assert_eq!(fs::read(fixture.root.join("old-2.bin")).unwrap(), vec![1; MB]);
    assert_eq!(kept(&fixture), before[..2], "nothing left for an upload that could not end");
}

#[test]
fn a_copy_that_fails_costs_no_entry() {
    let fixture = console(1);
    fs::write(fixture.root.join(UNREADABLE), vec![4; 2 * MB]).unwrap();
    let asked = [("Destination", "/copy.bin")];
    assert!(fixture.call("COPY", &format!("/{UNREADABLE}"), &asked, b"").status >= 400);
    assert_eq!((kept(&fixture).len(), has(&fixture, "copy.bin")), (1, false));
    fs::rename(fixture.root.join(UNREADABLE), fixture.root.join("whole.bin")).unwrap();
    assert_eq!(fixture.call("COPY", "/whole.bin", &asked, b"").status, 507, "not even with an empty undo space");
    assert_eq!(kept(&fixture).len(), 1);
    fs::write(fixture.root.join("whole.bin"), vec![4; 3 * MB / 2]).unwrap();
    assert_eq!(fixture.call("COPY", "/whole.bin", &asked, b"").status, 201);
    assert!(kept(&fixture).is_empty());
}

#[test]
fn an_upload_beside_an_extraction_ends_well() {
    let fixture = console(3);
    fs::write(fixture.root.join("pack.zip"), archive("a.bin", &vec![1; MB / 4])).unwrap();
    // About 0.7 MB are free; both need an entry.
    let mut client = begun(&fixture, "/upload.bin", 5 * MB / 2, MB);
    assert_eq!(fixture.call("POST", "/:api/extract?path=/pack.zip", &[], b"").status, 202);
    wait_until(|| has(&fixture, "pack/a.bin"));
    client.send(&vec![7; 3 * MB / 2]);
    assert_eq!(client.response(false).status, 201);
    assert_eq!(fs::read(fixture.root.join("upload.bin")).unwrap(), vec![7; 5 * MB / 2]);
    assert_eq!(kept(&fixture).len(), 0);
}

#[test]
fn an_upload_begun_again_finds_the_room_its_stalled_self_held() {
    let fixture = console(1);
    let all = vec![5; 5 * MB / 2];
    let range = format!("bytes 0-{}/{}", all.len() - 1, all.len());
    let mut stalled = fixture.connect();
    let head = format!("PUT /big.bin HTTP/1.1\r\nHost: x\r\nX-KGB-Upload: abc\r\nContent-Range: {range}\r\n");
    stalled.send(format!("{head}Content-Length: {}\r\n\r\n", all.len()).as_bytes());
    stalled.send(&all[..MB]);
    wait_until(|| fixture.state.received_bytes() >= MB as u64);
    let headers = [("X-KGB-Upload", "abc"), ("Content-Range", range.as_str())];
    let again = fixture.call("PUT", "/big.bin", &headers, &all);
    assert_eq!(again.status, 201, "{}", again.text());
    drop(stalled);
    assert_eq!((kept(&fixture).len(), parts(&fixture)), (1, 0));
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper threads")]
fn many_jobs_at_once_leave_nothing_counted() {
    const ROUNDS: usize = 8;
    let fixture = &console(2);
    let package = &cia(0x0004_0000_00AB_C500, 3 * MB / 2);
    std::thread::scope(|scope| {
        for lane in 0..3 {
            scope.spawn(move || {
                let path = format!("/lane-{lane}.bin");
                for round in 0..ROUNDS {
                    let size = (1 + (round * 7 + lane * 5) % 13) * MB / 8;
                    if round % 3 == 0 {
                        cut_off(fixture, &path, size);
                    } else {
                        fixture.call("PUT", &path, &[], &vec![3; size]);
                    }
                    fixture.call("DELETE", &path, &[], b"");
                }
            });
        }
        scope.spawn(move || {
            for round in 0..ROUNDS {
                let end = if round % 2 == 0 { package.len() } else { package.len() / 2 };
                ranged(fixture, "/:api/install/a.cia", package, 0, end);
                fixture.call("DELETE", "/:api/install/a.cia", &[], b"");
            }
        });
        scope.spawn(move || {
            for _ in 0..ROUNDS {
                kept(fixture).iter().for_each(|id| {
                    fixture.call("POST", &format!("/:api/undo/restore?id={id}"), &[], b"");
                });
                fixture.call("COPY", "/lane-0.bin", &[("Destination", "/copied.bin")], b"");
            }
        });
    });
    fixture.logged_at_rest();
    at_rest(fixture);
    // Its room is its own: other programs change the computer's.
    let own = SmallCard::<{ 1 << 40 }>::new(card(fixture));
    assert_eq!(server::undo::spare(&own, &fixture.state).unwrap(), own.space().unwrap().free);
}

#[test]
fn a_move_from_nand_finds_its_room() {
    let fixture = crate::package_room::console(9, &[], Making::Grows);
    let before = kept(&fixture);
    let nand_folder = nand_root(&fixture.root, Storage::CtrNand);
    let nand = Arc::new(HostFs::new(&nand_folder).unwrap().on(Storage::CtrNand));
    fs::write(nand_folder.join("big.bin"), vec![7; 6 * MB]).unwrap();
    let sd = Arc::new(SmallCard::<{ crate::package_room::CARD }>::new(card(&fixture)));
    let console = Storages::new(sd).with_nand(Some(nand), None).with_nand_writes();
    let sources = ["/:ctrnand/big.bin".to_string()];
    let moving = begin(&fixture.state, Job::Move, &sources, Reach::Anywhere);
    // About 4 MB are free, and 4 MB stay so.
    run_as(moving, &console, &fixture.state, Job::Move, &sources, "/", OnClash::Fail);
    assert!(!nand_folder.join("big.bin").exists(), "{:?}", fixture.logged());
    assert_eq!(fs::read(fixture.root.join("big.bin")).unwrap(), vec![7; 6 * MB]);
    assert_eq!(kept(&fixture), before[2..]);
}

#[test]
fn a_folder_copied_onto_a_full_card_gives_up_entries_for_itself_too() {
    let fixture = console(3);
    fs::create_dir(fixture.root.join("folder")).unwrap();
    fs::write(fixture.root.join("folder/small.txt"), b"small").unwrap();
    let free = CARD - used(&fixture.root);
    fs::File::create(fixture.root.join("fill.bin")).unwrap().set_len(free).unwrap();
    let copied = fixture.call("COPY", "/folder", &[("Destination", "/copy")], b"");
    assert_eq!(copied.status, 201, "{}", copied.text());
    assert_eq!(fs::read(fixture.root.join("copy/small.txt")).unwrap(), b"small");
    assert_eq!(kept(&fixture).len(), 2);
}
