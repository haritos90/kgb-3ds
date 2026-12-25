//! A package has all its card room before anything goes.

use std::fs;
use std::sync::Arc;

use server::config::Settings;
use server::host::{HostFs, HostSystem, Making, Shelf};
use server::platform::{Fs, Media, Title, Titles as _};

use crate::extract::archive;
use crate::fixture::{Fixture, cia, ranged, ticket, wait_until};
use crate::room::{at_rest, begun, installing, kept};
use crate::small_card::{Clustered, LARGE_CLUSTER, SMALL_CLUSTER, SmallCard, used};

const MB: usize = 1 << 20;
pub const CARD: u64 = 40 << 20;
pub const TITLE: u64 = 0x0004_0000_00AB_C100;
/// Where a package's list of contents begins.
pub const TMD_AT: usize = 0x2040;
/// Three contents, each larger than the free room.
pub const SIZES: [usize; 3] = [10 * MB, 10 * MB, 10 * MB];

/// Where the contents of a package of `count` begin.
pub fn head_of(count: usize) -> usize {
    TMD_AT + (0xB04 + count * 0x30).next_multiple_of(64)
}

/// A package of `title` that lists contents of `sizes`.
pub fn cia_of(title: u64, sizes: &[usize]) -> Vec<u8> {
    let mut bytes = cia(title, 0);
    bytes[0x10..0x14].copy_from_slice(&(0xB04 + sizes.len() as u32 * 0x30).to_le_bytes());
    bytes[0x18..0x20].copy_from_slice(&(sizes.iter().sum::<usize>() as u64).to_le_bytes());
    bytes.resize(head_of(sizes.len()), 0);
    bytes[TMD_AT + 0x140 + 0x9E..][..2].copy_from_slice(&(sizes.len() as u16).to_be_bytes());
    for (at, size) in sizes.iter().enumerate() {
        bytes[0x20 + at / 8] |= 0x80 >> (at % 8);
        let chunk = &mut bytes[TMD_AT + 0xB04 + at * 0x30..][..0x30];
        chunk[4..6].copy_from_slice(&(at as u16).to_be_bytes());
        chunk[8..16].copy_from_slice(&(*size as u64).to_be_bytes());
    }
    bytes.resize(bytes.len() + sizes.iter().sum::<usize>(), 0xAB);
    bytes
}

/// A card with `entries` of 4 MB in undo.
pub fn console(entries: usize, sizes: &[usize], making: Making) -> Fixture {
    over(HostSystem::default(), entries, sizes, making, SMALL_CLUSTER)
}

pub fn over(system: HostSystem, entries: usize, sizes: &[usize], making: Making, cluster: u64) -> Fixture {
    let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
    let card: fn(HostFs) -> Arc<dyn Fs> = if cluster == LARGE_CLUSTER {
        |fs| Arc::new(Clustered::<CARD, LARGE_CLUSTER>::new(fs))
    } else {
        |fs| Arc::new(SmallCard::<CARD>::new(fs))
    };
    let fixture = Fixture::over(&quiet, system, None, card);
    for at in 0..entries {
        fs::File::create(fixture.root.join(format!("old-{at}.bin"))).unwrap().set_len(4 << 20).unwrap();
        assert_eq!(fixture.call("DELETE", &format!("/old-{at}.bin"), &[], b"").status, 204);
    }
    *fixture.system.shelf.lock().unwrap() = Some(Shelf {
        root: fixture.root.clone(),
        total: CARD,
        cluster,
        start: head_of(sizes.len()) as u64,
        sizes: sizes.iter().map(|size| *size as u64).collect(),
        making,
    });
    fixture
}

/// Whether the last package and all its contents are there.
fn is_installed(fixture: &Fixture, package: &[u8], sizes: &[usize]) -> bool {
    let contents = fs::read_dir(fixture.root.join("Nintendo 3DS"))
        .map_or(0, |list| list.map(|entry| entry.unwrap().metadata().unwrap().len()).sum::<u64>() as usize);
    *fixture.system.installed.lock().unwrap() == package && contents == sizes.iter().sum::<usize>()
}

/// Cancels the one running job.
fn cancel(fixture: &Fixture) {
    let id = fixture.state.transfers()[0].id();
    assert_eq!(fixture.call("POST", &format!("/:api/cancel?id={id}"), &[], b"").status, 200);
}

#[test]
fn a_package_that_ends_in_its_head_or_is_refused_costs_no_entry() {
    let fixture = console(8, &SIZES, Making::Whole);
    let package = cia_of(TITLE, &SIZES);
    fixture.logged_at_rest();
    for sent in [0, 0x2100, 0x2A00, head_of(3) - 1] {
        let mut client = fixture.connect();
        let head = format!("PUT /:api/install/a.cia HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n", package.len());
        client.send(head.as_bytes());
        client.send(&package[..sent]);
        wait_until(|| fixture.state.connections() > 0);
        drop(client);
        fixture.logged_at_rest();
        at_rest(&fixture);
        assert_eq!(kept(&fixture).len(), 8, "{sent}");
    }
    let mut broken = package.clone();
    broken[0] = 0xFF;
    // One larger than the card, one without a head.
    for refused in [cia_of(TITLE, &[41 * MB]), broken] {
        assert!(fixture.call("PUT", "/:api/install/a.cia", &[], &refused).status >= 400);
        assert_eq!(kept(&fixture).len(), 8);
    }
}

#[test]
fn a_package_cancelled_in_the_middle_costs_its_room_and_gives_it_back() {
    for making in Making::ALL {
        let fixture = console(8, &SIZES, making);
        let before = kept(&fixture);
        let package = cia_of(TITLE, &SIZES);
        let mut client = installing(&fixture, &package, 5 * MB);
        assert_eq!(kept(&fixture), before[6..], "{making:?}: about 8 MB were free");
        cancel(&fixture);
        client.send(&package[5 * MB..6 * MB]);
        at_rest(&fixture);
        assert_eq!(kept(&fixture), before[6..], "{making:?}");
        assert_eq!(fixture.call("PUT", "/next.bin", &[], &vec![2; 30 * MB]).status, 201, "{making:?}");
        assert_eq!(kept(&fixture), before[6..], "{making:?}");
    }
}

#[test]
fn a_package_installs_whichever_way_its_files_are_made() {
    for making in Making::ALL {
        let fixture = console(8, &SIZES, making);
        let package = cia_of(TITLE, &SIZES);
        let sent = fixture.call("PUT", "/:api/install/a.cia", &[], &package);
        assert_eq!(sent.status, 201, "{making:?}: {}", sent.text());
        assert!(is_installed(&fixture, &package, &SIZES), "{making:?}");
        assert_eq!(kept(&fixture).len(), 2, "{making:?}");
    }
}

#[test]
fn a_package_sent_in_ranges_keeps_its_room_between_them() {
    for making in Making::ALL {
        let fixture = console(8, &SIZES, making);
        let package = cia_of(TITLE, &SIZES);
        let mut start = 0;
        for end in [5 * MB, 9 * MB, 21 * MB, package.len()] {
            let sent = ranged(&fixture, "/:api/install/a.cia", &package, start, end);
            assert!(sent.status < 300, "{making:?} {end}: {}", sent.text());
            // The rest of the package is spoken for.
            if end < package.len() {
                assert_eq!(fixture.call("PUT", "/second.bin", &[], &vec![2; 11 * MB]).status, 507, "{making:?} {end}");
            }
            assert_eq!(kept(&fixture).len(), 2, "{making:?} {end}");
            start = end;
        }
        assert!(is_installed(&fixture, &package, &SIZES), "{making:?}");
    }
}

#[test]
fn a_waiting_package_that_is_dropped_gives_its_room_back() {
    let fixture = console(0, &SIZES, Making::Grows);
    let package = cia_of(TITLE, &SIZES);
    let sent = ranged(&fixture, "/:api/install/a.cia", &package, 0, 5 * MB);
    assert!(sent.status < 300, "{}", sent.text());
    assert_eq!(fixture.call("PUT", "/second.bin", &[], &vec![2; 15 * MB]).status, 507);
    fixture.call("DELETE", "/:api/install/a.cia", &[], b"");
    at_rest(&fixture);
    assert_eq!(fixture.call("PUT", "/second.bin", &[], &vec![2; 38 * MB]).status, 201);
}

#[test]
fn a_package_from_the_card_and_one_that_waited_find_the_same_room() {
    const SMALL: [usize; 3] = [4 * MB, 4 * MB, MB];
    for making in Making::ALL {
        for is_sent in [true, false] {
            let fixture = console(6, &SMALL, making);
            let package = cia_of(TITLE, &SMALL);
            if is_sent {
                let hold = fixture.installer.hold().unwrap();
                assert_eq!(fixture.call("PUT", "/:api/install/a.cia", &[], &package).status, 202);
                drop(hold);
            } else {
                fs::write(fixture.root.join("a.cia"), &package).unwrap();
                assert_eq!(fixture.call("POST", "/:api/install?path=/a.cia", &[], b"").status, 202);
            }
            wait_until(|| !fixture.state.is_installing());
            at_rest(&fixture);
            assert!(*fixture.system.installed.lock().unwrap() == package, "{making:?} {is_sent}");
            assert_eq!(kept(&fixture).len(), 5, "{making:?} {is_sent}");
        }
    }
}

#[test]
fn an_upload_beside_a_half_written_package_leaves_its_room() {
    const ONE: [usize; 1] = [20 * MB];
    for making in Making::ALL {
        let fixture = console(0, &ONE, making);
        let package = cia_of(TITLE, &ONE);
        let mut client = installing(&fixture, &package, 10 * MB);
        assert_eq!(fixture.call("PUT", "/large.bin", &[], &vec![2; 24 * MB]).status, 507, "{making:?}");
        // Bytes a file may hold already count twice until written.
        let fits = if making == Making::Grows { 201 } else { 507 };
        assert_eq!(fixture.call("PUT", "/fits.bin", &[], &vec![2; 15 * MB]).status, fits, "{making:?}");
        client.send(&package[10 * MB..]);
        assert_eq!(client.response(false).status, 201, "{making:?}");
        let is_in = fixture.root.join("fits.bin").exists();
        assert!(is_in || fixture.call("PUT", "/fits.bin", &[], &vec![2; 15 * MB]).status == 201, "{making:?}");
    }
}

#[test]
fn an_upload_after_a_cancelled_one_costs_no_entry_beside_a_package() {
    const ONE: [usize; 1] = [14 * MB];
    for making in Making::ALL {
        let fixture = console(3, &ONE, making);
        let package = cia_of(TITLE, &ONE);
        // The package and one upload fit in 28 MB.
        let first = begun(&fixture, "/first.bin", 12 * MB, MB);
        let mut client = installing(&fixture, &package, MB);
        drop(first);
        wait_until(|| fixture.state.transfers().len() == 1);
        let second = fixture.call("PUT", "/second.bin", &[], &vec![2; 12 * MB]).status;
        assert_eq!(second, if making == Making::Grows { 201 } else { 507 }, "{making:?}");
        client.send(&package[MB..]);
        assert_eq!((client.response(false).status, kept(&fixture).len()), (201, 3), "{making:?}");
    }
}

#[test]
fn a_package_without_a_list_to_go_by_finds_room_as_a_whole() {
    for making in Making::ALL {
        let fixture = console(8, &SIZES, making);
        let mut package = cia_of(TITLE, &SIZES);
        // The first content claims a byte that is not there.
        package[TMD_AT + 0xB04 + 15] = 1;
        assert_eq!(fixture.call("PUT", "/:api/install/a.cia", &[], &package).status, 201, "{making:?}");
        assert!(is_installed(&fixture, &package, &SIZES), "{making:?}");
        assert_eq!(kept(&fixture).len(), 2, "{making:?}");
    }
    let fixture = console(10, &[], Making::Grows);
    assert_eq!(fixture.call("PUT", "/:api/install/a.tik", &[], &ticket(TITLE)).status, 201);
    assert!(kept(&fixture).len() >= 9, "a ticket needs next to nothing");
}

#[test]
fn a_package_of_small_contents_needs_a_cluster_for_each() {
    let small = vec![16; 1000];
    for (free, status) in [(400 << 10, 507), (900 << 10, 201)] {
        let fixture = console(0, &small, Making::Grows);
        let fill = CARD - used(&fixture.root) - free;
        fs::File::create(fixture.root.join("fill.bin")).unwrap().set_len(fill).unwrap();
        // 16 KB of bytes hold 500 KB of the card.
        let sent = fixture.call("PUT", "/:api/install/a.cia", &[], &cia_of(TITLE, &small));
        assert_eq!(sent.status, status, "{}", sent.text());
    }
}

#[test]
fn strange_lists_sent_in_any_ranges_install_with_their_room() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut roll = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let many: Vec<usize> = (0..1280).map(|at| 0x1000 + at % 7 * 0x1000).collect();
    let lists: [Vec<usize>; 3] = [many, vec![0, 5 * MB, 0, 9 * MB, 0], vec![16, 20 * MB, 16]];
    for (list, sizes) in lists.iter().enumerate() {
        let fixture = console(8, sizes, Making::ALL[list]);
        let package = cia_of(TITLE, sizes);
        let mut start = 0;
        while start < package.len() {
            let end = (start + 1 + roll(6 * MB)).min(package.len());
            let sent = ranged(&fixture, "/:api/install/a.cia", &package, start, end);
            assert!(sent.status < 300, "{list} {start}: {}", sent.text());
            start = end;
        }
        assert!(is_installed(&fixture, &package, sizes), "{list}");
        let short = package.len().saturating_sub(8 * MB).div_ceil(4 * MB);
        assert_eq!(kept(&fixture).len(), 8 - short, "{list}");
    }
}

/// A console whose newer title an older package replaces.
fn replacing(entries: usize, making: Making) -> (Fixture, Vec<u8>) {
    let system = HostSystem::default();
    // An older version replaces it instead of going over it.
    system.add_title(Title { id: TITLE, media: Some(Media::Sd), version: u16::MAX, ..Title::default() });
    (over(system, entries, &SIZES, making, SMALL_CLUSTER), cia_of(TITLE, &SIZES))
}

/// Whether the title is there, old or new.
fn has_title(fixture: &Fixture) -> bool {
    fixture.system.installed_version(TITLE, Media::Sd).is_some()
}

#[test]
fn an_undo_beside_a_replacing_install_leaves_the_new_title_in() {
    for making in Making::ALL {
        let (fixture, package) = replacing(8, making);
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
        let (fixture, package) = replacing(1, making);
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
        let (fixture, package) = replacing(8, making);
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
    let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
    let system = HostSystem::default();
    // An older version replaces it instead of going over it.
    let newer = Title { id: TITLE, media: Some(Media::Sd), version: u16::MAX, ..Title::default() };
    system.add_title(newer);
    let fixture = Fixture::over(&quiet, system, None, |fs| Arc::new(SmallCard::<CARD>::new(fs)));
    let tiny = fixture.root.join("tiny");
    fs::create_dir(&tiny).unwrap();
    (0..300).for_each(|at| fs::write(tiny.join(at.to_string()), b"1").unwrap());
    assert_eq!(fixture.call("DELETE", "/tiny", &[], b"").status, 204);
    // A large folder table might free enough; it does not.
    let more = CARD as usize - used(&fixture.root) as usize + 300 * SMALL_CLUSTER as usize + 10 * 1024;
    let package = cia_of(TITLE, &[more - head_of(1)]);
    let sent = fixture.call("PUT", "/:api/install/a.cia", &[], &package);
    assert_eq!(sent.status, 507, "{}", sent.text());
    assert!(fixture.system.install_modes.lock().unwrap().is_empty(), "nothing was deleted");
}
