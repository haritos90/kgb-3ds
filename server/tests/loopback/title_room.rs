//! An installed title goes only for one that will fit.

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};

use server::archive::pack::Zip;
use server::host::{HostSystem, Making, held};
use server::platform::{Media, Title, Titles as _};

use crate::extract::archive;
use crate::fixture::{Client, Fixture, wait_until};
use crate::package_room::{CARD, SIZES, TITLE, TMD_AT, cancel, cia_of, head_of, is_installed, over};
use crate::room::{at_rest, cut_off, installing, kept};
use crate::small_card::{Clustered, HELD, HOLD, LARGE_CLUSTER, SMALL_CLUSTER, used};
use crate::waiting::linger;
use std::time::Duration;

const MB: usize = 1 << 20;

/// A console whose newer title an older package replaces.
fn replacing(entries: usize, sizes: &[usize], making: Making, cluster: u64) -> (Fixture, Vec<u8>) {
    let system = HostSystem::default();
    // An older version replaces it instead of going over it.
    system.add_title(Title { id: TITLE, media: Some(Media::Sd), version: u16::MAX, ..Title::default() });
    (over(system, entries, sizes, making, cluster), cia_of(TITLE, sizes))
}

/// Whether the title is there, old or new.
fn has_title(fixture: &Fixture) -> bool {
    fixture.system.installed_version(TITLE, Media::Sd).is_some()
}

#[test]
fn an_undo_beside_a_replacing_install_leaves_the_new_title_in() {
    for making in Making::ALL {
        let (fixture, package) = replacing(8, &SIZES, making, SMALL_CLUSTER);
        let mut client = installing(&fixture, &package, 5 * MB);
        assert!(!has_title(&fixture), "the old one goes first");
        for id in kept(&fixture) {
            assert!(fixture.call("POST", &format!("/:api/undo/restore?id={id}"), &[], b"").status < 300);
            wait_until(|| !kept(&fixture).contains(&id));
        }
        client.send(&package[5 * MB..]);
        assert_eq!(client.response(false).status, 201, "{making:?}");
        assert!(has_title(&fixture) && is_installed(&fixture, &package, &SIZES), "{making:?}");
    }
}

#[test]
fn an_extraction_beside_a_replacing_install_leaves_the_new_title_in() {
    for making in Making::ALL {
        let (fixture, package) = replacing(1, &SIZES, making, SMALL_CLUSTER);
        fs::write(fixture.root.join("pack.zip"), archive("a.bin", &vec![1; 3 * MB])).unwrap();
        let mut client = installing(&fixture, &package, 5 * MB);
        assert!(!has_title(&fixture), "the old one goes first");
        // The package was promised all but a little.
        let ended = fixture.state.finished().len();
        let asked = fixture.call("POST", "/:api/extract?path=/pack.zip", &[], b"").status;
        wait_until(|| asked == 507 || fixture.state.finished().len() > ended);
        assert!(!fixture.root.join("pack").exists(), "{making:?}");
        assert_eq!(kept(&fixture).len(), 1, "{making:?}: it costs no entry either");
        client.send(&package[5 * MB..]);
        assert_eq!(client.response(false).status, 201, "{making:?}");
        assert!(has_title(&fixture) && is_installed(&fixture, &package, &SIZES), "{making:?}");
    }
}

#[test]
fn a_replacing_install_beside_a_writer_nobody_counted_ends_well() {
    for making in Making::ALL {
        let (fixture, package) = replacing(8, &SIZES, making, SMALL_CLUSTER);
        let mut client = installing(&fixture, &package, 5 * MB);
        // The console fills what the package was promised.
        let free = CARD.saturating_sub(used(&fixture.root)).min(6 << 20);
        fs::File::create(fixture.root.join("console.bin")).unwrap().set_len(free).unwrap();
        client.send(&package[5 * MB..]);
        assert_eq!(client.response(false).status, 201, "{making:?}");
        assert!(has_title(&fixture) && is_installed(&fixture, &package, &SIZES), "{making:?}");
    }
}

#[test]
fn a_package_that_cannot_fit_leaves_the_installed_title() {
    let (fixture, _) = replacing(0, &SIZES, Making::Whole, SMALL_CLUSTER);
    let tiny = fixture.root.join("tiny");
    fs::create_dir(&tiny).unwrap();
    (0..300).for_each(|at| fs::write(tiny.join(at.to_string()), b"1").unwrap());
    assert_eq!(fixture.call("DELETE", "/tiny", &[], b"").status, 204);
    // A large folder table might free enough; it does not.
    let more = CARD as usize - used(&fixture.root) as usize + 300 * SMALL_CLUSTER as usize + 10 * 1024;
    let package = cia_of(TITLE, &[more - head_of(1)]);
    let sent = fixture.call("PUT", "/:api/install/a.cia", &[], &package);
    assert_eq!(sent.status, 507, "{}", sent.text());
    assert!(is_untouched(&fixture));
}

/// Whether no install began, so nothing was deleted.
fn is_untouched(fixture: &Fixture) -> bool {
    has_title(fixture) && fixture.system.install_modes.lock().unwrap().is_empty()
}

fn free(fixture: &Fixture, cluster: u64) -> u64 {
    CARD.saturating_sub(held(&fixture.root, cluster))
}

/// Leaves `bytes` free, as another program would.
fn filled(fixture: &Fixture, bytes: u64, cluster: u64) {
    let taken = free(fixture, cluster) - bytes;
    fs::File::create(fixture.root.join("console.bin")).unwrap().set_len(taken).unwrap();
}

/// A ZIP of `count` files of `size` bytes.
fn many(count: usize, size: usize) -> Vec<u8> {
    let mut zip = Zip::new(0);
    let contents = vec![5; size];
    let mut bytes = Vec::new();
    for at in 0..count {
        bytes.extend(zip.begin(&format!("{at}.txt")));
        bytes.extend(&contents);
        bytes.extend(zip.end(crc32fast::hash(&contents), size as u64));
    }
    bytes.extend(zip.finish());
    bytes
}

/// An install stopped while an undo entry leaves for it.
fn waiting_for_room() -> (Fixture, Vec<u8>, Client) {
    let (fixture, package) = replacing(0, &SIZES, Making::Grows, SMALL_CLUSTER);
    fs::File::create(fixture.root.join("large.bin")).unwrap().set_len(12 << 20).unwrap();
    assert_eq!(fixture.call("DELETE", "/large.bin", &[], b"").status, 204);
    fs::write(fixture.root.join(HOLD), b"").unwrap();
    // The head alone, so nothing more waits to be read.
    let client = installing(&fixture, &package, head_of(SIZES.len()));
    wait_until(|| fixture.root.join(HELD).exists());
    assert!(is_untouched(&fixture));
    (fixture, package, client)
}

#[test]
fn a_cancel_while_room_is_made_leaves_the_installed_title() {
    let (fixture, package, mut client) = waiting_for_room();
    cancel(&fixture);
    fs::remove_file(fixture.root.join(HELD)).unwrap();
    client.send(&package[head_of(SIZES.len())..MB]);
    at_rest(&fixture);
    assert!(is_untouched(&fixture));
    assert!(!fixture.state.finished_installs()[0].is_old_gone);
}

#[test]
fn a_sender_gone_while_room_is_made_leaves_the_installed_title() {
    let (fixture, _, client) = waiting_for_room();
    drop(client);
    // Its close arrives before a request sent after it.
    assert_eq!(fixture.call("GET", "/:api/recent", &[], b"").status, 200);
    fs::remove_file(fixture.root.join(HELD)).unwrap();
    fixture.logged_at_rest();
    at_rest(&fixture);
    assert!(is_untouched(&fixture));
}

#[test]
fn a_cancel_after_the_old_title_went_is_told() {
    let (fixture, package) = replacing(0, &SIZES, Making::Grows, SMALL_CLUSTER);
    let mut client = installing(&fixture, &package, 5 * MB);
    cancel(&fixture);
    client.send(&package[5 * MB..6 * MB]);
    at_rest(&fixture);
    assert!(!has_title(&fixture));
    assert!(fixture.state.finished_installs()[0].is_old_gone);
    let recent = fixture.call("GET", "/:api/recent", &[], b"");
    assert!(recent.text().contains("\"old_version_gone\":true"), "{}", recent.text());
    let told = "INSTALL a.cia: old version no longer installed";
    assert_eq!(fixture.logged().iter().filter(|line| line.as_str() == told).count(), 1);
}

#[test]
fn small_files_beside_a_replacing_install_leave_the_new_title_in() {
    for making in Making::ALL {
        let (fixture, package) = replacing(0, &SIZES, making, LARGE_CLUSTER);
        fs::write(fixture.root.join("pack.zip"), many(1500, 1000)).unwrap();
        fs::create_dir(fixture.root.join("many")).unwrap();
        (0..60).for_each(|at| fs::write(fixture.root.join(format!("many/{at}")), [5; 1000]).unwrap());
        let mut client = installing(&fixture, &package, 5 * MB);
        assert!(!has_title(&fixture), "the old one goes first");
        // 1.5 MB of files that take 48 MB of card.
        fixture.call("POST", "/:api/extract?path=/pack.zip", &[], b"");
        wait_until(|| fixture.state.transfers().len() == 1);
        for at in 0..4 {
            fixture.call("COPY", "/many", &[("Destination", &format!("/copy-{at}"))], b"");
        }
        client.send(&package[5 * MB..]);
        assert_eq!(client.response(false).status, 201, "{making:?}");
        assert!(has_title(&fixture) && is_installed(&fixture, &package, &SIZES), "{making:?}");
    }
}

#[test]
fn folders_made_beside_a_replacing_install_leave_the_new_title_in() {
    let (fixture, package) = replacing(0, &SIZES, Making::Grows, LARGE_CLUSTER);
    fs::create_dir(fixture.root.join("empty")).unwrap();
    filled(&fixture, 32 << 20, LARGE_CLUSTER);
    let mut client = installing(&fixture, &package, 5 * MB);
    assert!(!has_title(&fixture), "the old one goes first");
    for at in 0..100 {
        assert_eq!(fixture.call("MKCOL", &format!("/made-{at}"), &[], b"").status, 507);
        let to = format!("/copied-{at}");
        assert_eq!(fixture.call("COPY", "/empty", &[("Destination", &to), ("Depth", "0")], b"").status, 507);
    }
    client.send(&package[5 * MB..]);
    assert_eq!(client.response(false).status, 201);
    assert!(has_title(&fixture) && is_installed(&fixture, &package, &SIZES));
    assert_eq!(fixture.call("MKCOL", "/made", &[], b"").status, 201);
}

#[test]
fn an_entry_made_beside_a_replacing_install_gives_it_room() {
    let (fixture, package) = replacing(0, &SIZES, Making::Grows, SMALL_CLUSTER);
    fs::File::create(fixture.root.join("large.bin")).unwrap().set_len(6 << 20).unwrap();
    let mut client = installing(&fixture, &package, 5 * MB);
    assert_eq!(fixture.call("DELETE", "/large.bin", &[], b"").status, 204);
    filled(&fixture, 21 << 20, SMALL_CLUSTER);
    client.send(&package[5 * MB..]);
    assert_eq!(client.response(false).status, 201);
    assert!(has_title(&fixture) && kept(&fixture).is_empty());
}

#[test]
fn files_deleted_beside_a_replacing_install_leave_the_new_title_in() {
    let (fixture, package) = replacing(0, &SIZES, Making::Grows, LARGE_CLUSTER);
    let names: Vec<String> = (0..20).map(|at| format!("small-{at}.txt")).collect();
    names.iter().for_each(|name| fs::write(fixture.root.join(name), [5; 1000]).unwrap());
    let mut client = installing(&fixture, &package, 5 * MB);
    // A block counts twice while it is being written.
    wait_until(|| fixture.state.transfers()[0].done() == 5 * MB as u64);
    // An upload takes all that is spare.
    let card = Clustered::<CARD, LARGE_CLUSTER>::new(crate::undo::card(&fixture));
    let spare = server::undo::spare(&card, &fixture.state).unwrap();
    let size = spare - spare % LARGE_CLUSTER;
    let upload = fixture.call("PUT", "/fits.bin", &[], &vec![2; usize::try_from(size).unwrap()]);
    assert_eq!(upload.status, 201, "{size}: {}", upload.text());
    for name in names {
        assert_eq!(fixture.call("DELETE", &format!("/{name}"), &[], b"").status, 204);
    }
    client.send(&package[5 * MB..]);
    assert_eq!(client.response(false).status, 201);
    assert!(has_title(&fixture) && is_installed(&fixture, &package, &SIZES));
}

#[test]
fn a_package_that_names_more_than_it_brings_leaves_the_installed_title() {
    let list = TMD_AT + 0xB04 + 8;
    for (what, first, is_refused) in [
        ("a longer body", 10 * MB, false),
        ("a header that names less", 10 * MB, false),
        ("a content that names less", MB, false),
        ("a content that names more", 10 * MB + 1, true),
        ("a content past the card", 45 * MB, true),
    ] {
        let (fixture, mut package) = replacing(2, &SIZES, Making::Whole, SMALL_CLUSTER);
        match what {
            "a longer body" => package.extend(vec![9; 3 * MB]),
            "a header that names less" => package[0x18..0x20].copy_from_slice(&(20 * MB as u64).to_le_bytes()),
            _ => package[list..list + 8].copy_from_slice(&(first as u64).to_be_bytes()),
        }
        fixture.system.shelf.lock().unwrap().as_mut().unwrap().sizes[0] = first as u64;
        let sent = fixture.call("PUT", "/:api/install/a.cia", &[], &package);
        assert_eq!(sent.status == 201, !is_refused, "{what}: {} {}", sent.status, sent.text());
        assert!(has_title(&fixture), "{what}");
        assert_eq!(is_untouched(&fixture), is_refused, "{what}");
    }
}

#[test]
fn a_package_of_small_contents_never_costs_the_installed_title() {
    for making in Making::ALL {
        for (entries, spare) in [(0, 6), (0, 7), (3, 6), (0, 20)] {
            // 0.8 MB of bytes take 6.4 MB of the card.
            let (fixture, package) = replacing(entries, &[4 << 10; 200], making, LARGE_CLUSTER);
            filled(&fixture, spare * MB as u64, LARGE_CLUSTER);
            let sent = fixture.call("PUT", "/:api/install/a.cia", &[], &package);
            let told = format!("{making:?}, {entries} entries, {spare} MB: {}", sent.text());
            assert_eq!(sent.status, if spare == 6 && entries == 0 { 507 } else { 201 }, "{told}");
            assert!(has_title(&fixture), "{told}");
        }
    }
}

#[test]
fn a_list_too_long_to_read_counts_a_cluster_for_each_content() {
    // 37.5 MB of card, more than the head shows.
    let sizes = vec![16; 1200];
    for (spare, status) in [(20, 507), (39, 201)] {
        let (fixture, package) = replacing(0, &sizes, Making::Grows, LARGE_CLUSTER);
        filled(&fixture, spare * MB as u64, LARGE_CLUSTER);
        let sent = fixture.call("PUT", "/:api/install/a.cia", &[], &package);
        assert_eq!(sent.status, status, "{}", sent.text());
        assert_eq!((has_title(&fixture), is_untouched(&fixture)), (true, status == 507));
    }
}

/// Numbers that look random and repeat with the seed.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % below.max(1)
    }
}

/// One request of any kind, as the dice fall.
fn anything(fixture: &Fixture, path: &str, dice: &mut Dice) {
    let size = (1 + usize::try_from(dice.roll(24)).unwrap()) * MB / 2;
    match dice.roll(8) {
        0 => cut_off(fixture, path, size),
        1 | 2 => drop(fixture.call("PUT", path, &[], &vec![3; size])),
        3 => drop(fixture.call("DELETE", path, &[], b"")),
        4 => drop(fixture.call("COPY", path, &[("Destination", "/copied.bin")], b"")),
        5 => drop(fixture.call("POST", "/:api/extract?path=/pack.zip", &[], b"")),
        6 => kept(fixture).iter().for_each(|id| {
            fixture.call("POST", &format!("/:api/undo/restore?id={id}"), &[], b"");
        }),
        _ => {
            if let Some(id) = kept(fixture).first() {
                fixture.call("POST", &format!("/:api/undo/forget?id={id}"), &[], b"");
            }
            fixture.call("DELETE", "/pack", &[], b"");
        }
    }
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper threads")]
fn jobs_of_any_kind_beside_a_replacing_install_never_cost_the_title() {
    let sizes = [6 * MB, 5 * MB, MB];
    for round in 0..6_u64 {
        let (making, cluster) = (Making::ALL[round as usize % 3], [SMALL_CLUSTER, LARGE_CLUSTER][round as usize / 3]);
        let mut dice = Dice(round * 0x9E37_79B9 + 1);
        let entries = usize::try_from(dice.roll(6)).unwrap();
        let (fixture, package) = replacing(entries, &sizes, making, cluster);
        fs::write(fixture.root.join("pack.zip"), many(40, 50_000)).unwrap();
        let is_over = AtomicBool::new(false);
        let status = std::thread::scope(|scope| {
            for lane in 0..3_u64 {
                let (fixture, is_over) = (&fixture, &is_over);
                scope.spawn(move || {
                    let mut dice = Dice(round * 77 + lane + 1);
                    while !is_over.load(Ordering::Relaxed) {
                        anything(fixture, &format!("/lane-{lane}.bin"), &mut dice);
                    }
                });
            }
            let mut client = fixture.connect();
            let length = package.len();
            client.send(
                format!("PUT /:api/install/a.cia HTTP/1.1\r\nHost: x\r\nContent-Length: {length}\r\n\r\n").as_bytes(),
            );
            for block in package.chunks(MB / 4) {
                client.send(block);
                linger(Duration::from_millis(dice.roll(12)));
            }
            let status = client.response(false).status;
            is_over.store(true, Ordering::Relaxed);
            status
        });
        at_rest(&fixture);
        assert!(has_title(&fixture), "round {round}, {making:?}: {status}");
        assert!(status == 201 || is_untouched(&fixture), "round {round}, {making:?}: {status} after a deletion");
    }
}
