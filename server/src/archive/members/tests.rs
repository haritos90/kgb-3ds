//! Members chosen by name, across formats.
#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use std::path::Path;
use std::sync::Arc;

use super::*;
use crate::archive::pack::Zip;
use crate::archive::tests::{card, fixture_files, pattern, seven_zip};
use crate::host::HostFs;
use crate::platform::Space;
use crate::state::{Job, Kind, Subject};
use crate::undo;

const ASIDE: &str = "/aside";

/// A ZIP of `members`; names ending in slashes are folders.
pub(crate) fn zip(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = Zip::new(0);
    let mut bytes = Vec::new();
    for (name, data) in members {
        if name.ends_with('/') {
            bytes.extend(zip.folder(name));
            continue;
        }
        bytes.extend(zip.begin(name));
        bytes.extend(*data);
        bytes.extend(zip.end(crc32fast::hash(data), data.len() as u64));
    }
    bytes.extend(zip.finish());
    bytes
}

/// Unpacks `/pack` as `format`, placed by `place`.
fn take(
    fs: &dyn Fs,
    state: &State,
    transfer: &Transfer,
    format: Format,
    place: Place<'_>,
) -> Result<Vec<Member>, Failure> {
    let at =
        Unpacking { fs, state, transfer, archive: "/pack", format, aside: ASIDE, load: &Load::of(20_000, 1 << 30) };
    extract(&at, place).map_err(|error| Failure::of_io(&error))
}

/// Like `take`, with a transfer of its own.
fn take_all(fs: &HostFs, state: &State, format: Format, place: Place<'_>) -> Result<Vec<Member>, Failure> {
    take(fs, state, &own(state), format, place)
}

fn own(state: &State) -> Arc<Transfer> {
    state.unlisted(Job::new(Kind::Install, Subject::Name("Sample".into())))
}

fn read(root: &Path, member: &Member) -> Vec<u8> {
    std::fs::read(root.join(&member.aside.as_ref().unwrap()[1..])).unwrap()
}

/// Places names that start with `start` below `/3ds`.
fn starting(start: &str) -> impl Fn(&str) -> io::Result<Option<String>> {
    move |name| Ok(name.strip_prefix(start).map(|rest| format!("/3ds/{rest}")))
}

#[test]
fn only_chosen_members_of_a_zip_wait_aside() {
    let bytes = zip(&[("a.txt", b"left"), ("app/", b""), ("app/one", b"first"), ("b", b"left"), ("app/two", b"2nd")]);
    let (root, fs, state) = card("members-zip", "pack", &bytes);
    let transfer = own(&state);
    transfer.add_total(100);
    let members = take(&fs, &state, &transfer, Format::Zip, &starting("app/")).unwrap();
    let names: Vec<(&str, bool)> = members.iter().map(|one| (one.to.as_str(), one.aside.is_some())).collect();
    assert_eq!(names, [("/3ds/", false), ("/3ds/one", true), ("/3ds/two", true)]);
    assert_eq!((read(&root, &members[1]), read(&root, &members[2])), (b"first".to_vec(), b"2nd".to_vec()));
    assert_eq!(transfer.progress(), (8, 108), "only what is taken counts");
    assert!(!root.join("3ds").exists());
}

#[test]
fn members_of_a_solid_7z_and_rar_come_out_whole() {
    let large = pattern(300_000);
    let (root, fs, state) = card("members-7z", "pack", &seven_zip(&large, 1 << 20));
    let members = take_all(&fs, &state, Format::SevenZip, &starting("deep/er/")).unwrap();
    assert_eq!((members.len(), members[0].to.as_str()), (1, "/3ds/big.bin"));
    assert!(read(&root, &members[0]) == large);
    // An earlier file of the block, and a folder.
    std::fs::remove_dir_all(root.join("aside")).unwrap();
    let members = take_all(&fs, &state, Format::SevenZip, &starting("docs/")).unwrap();
    assert_eq!((members.len(), read(&root, &members[0])), (1, b"seven".to_vec()));
    std::fs::remove_dir_all(root.join("aside")).unwrap();
    let members = take_all(&fs, &state, Format::SevenZip, &starting("empty")).unwrap();
    assert_eq!((members.len(), members[0].aside.as_ref()), (1, None));
    let (root, fs, state) = card("members-rar", "pack", include_bytes!("../fixtures/rar5-solid.rar"));
    let [_, (name, contents), _] = fixture_files();
    let members = take_all(&fs, &state, Format::Rar, &starting(name)).unwrap();
    assert_eq!(members.len(), 1);
    assert!(read(&root, &members[0]) == contents);
}

#[test]
fn many_members_wait_in_several_folders() {
    let names: Vec<String> = (0..FOLDER_FILES + 2).map(|n| format!("{n}")).collect();
    let members: Vec<(&str, &[u8])> = names.iter().map(|name| (name.as_str(), name.as_bytes())).collect();
    let (root, fs, state) = card("members-many", "pack", &zip(&members));
    let members = take_all(&fs, &state, Format::Zip, &starting("")).unwrap();
    assert_eq!(members.len(), FOLDER_FILES + 2);
    for (name, member) in names.iter().zip(&members) {
        assert_eq!(read(&root, member), name.as_bytes(), "{name}");
    }
    assert_eq!(std::fs::read_dir(root.join("aside/0")).unwrap().count(), FOLDER_FILES);
}

#[test]
fn a_refused_name_stops_before_anything_is_written() {
    let (root, fs, state) = card("members-refused", "pack", &zip(&[("good", b"one"), ("../bad", b"two")]));
    let place = |name: &str| match name {
        "good" => Ok(Some("/good".into())),
        _ => Err(Failure::ArchiveNameRefused.invalid()),
    };
    assert_eq!(take_all(&fs, &state, Format::Zip, &place), Err(Failure::ArchiveNameRefused));
    assert!(!root.join("aside").exists() && !root.join("good").exists());
}

#[test]
fn room_is_asked_for_what_is_taken_alone() {
    let bytes = zip(&[("app/one", b"first"), ("large", &[7; 900])]);
    let (root, fs, state) = card("members-room", "pack", &bytes);
    let room = |free: u64| Space { free: FREE_RESERVE_BYTES + free, total: 1 << 30 };
    // The member, and two folders for it to wait in.
    let needed = 3 * fs.cluster().unwrap();
    let fs = fs.with_space(room(needed - 1));
    assert_eq!(take_all(&fs, &state, Format::Zip, &starting("app/")), Err(Failure::StorageFull));
    assert!(!root.join(&ASIDE[1..]).exists());
    let fs = fs.with_space(room(needed));
    assert_eq!(take_all(&fs, &state, Format::Zip, &starting("app/")).map(|members| members.len()), Ok(1));
}

#[test]
fn members_take_undos_room_only_as_they_are_written() {
    let bytes = zip(&[("one", &[7; 900]), ("two", &[8; 900])]);
    let (root, fs, state) = card("members-undo", "pack", &bytes);
    std::fs::write(root.join("old"), vec![1; 9000]).unwrap();
    let keep = |fs: &HostFs| {
        crate::files::delete(fs, Some(fs), &state, "/old", &own(&state)).unwrap();
        undo::entries(fs, &state).unwrap().len()
    };
    assert_eq!(keep(&fs), 1);
    let fs = fs.with_space(Space { free: FREE_RESERVE_BYTES + 5, total: 1 << 30 });
    // A cancel before the first byte leaves undo whole.
    let transfer = own(&state);
    let place = |_: &str| {
        transfer.cancel();
        Ok(Some("/to".into()))
    };
    assert_eq!(take(&fs, &state, &transfer, Format::Zip, &place), Err(Failure::Cancelled));
    assert_eq!(undo::entries(&fs, &state).unwrap().len(), 1);
    // The card stays full here, whatever leaves.
    assert_eq!(take_all(&fs, &state, Format::Zip, &starting("")), Err(Failure::StorageFull));
    assert!(undo::entries(&fs, &state).unwrap().is_empty() && !root.join("aside").exists());
}

#[test]
fn a_failure_or_a_cancel_leaves_nothing_aside() {
    let mut damaged = zip(&[("one", b"first"), ("two", b"second")]);
    let at = damaged.windows(6).position(|part| part == b"second").unwrap();
    damaged[at] ^= 1;
    let (root, fs, state) = card("members-damaged", "pack", &damaged);
    assert_eq!(take_all(&fs, &state, Format::Zip, &starting("")), Err(Failure::ArchiveChecksum));
    assert!(!root.join("aside").exists());
    let (root, fs, state) = card("members-cancel", "pack", &seven_zip(&pattern(300_000), 1 << 20));
    let transfer = own(&state);
    let place = |name: &str| {
        // The cancel comes while an entry is passed over.
        transfer.cancel();
        starting("deep")(name)
    };
    assert_eq!(take(&fs, &state, &transfer, Format::SevenZip, &place), Err(Failure::Cancelled));
    assert!(!root.join("aside").exists());
}

#[test]
fn an_archive_that_is_none_is_refused() {
    let (root, fs, state) = card("members-none", "pack", b"not an archive at all, only some text");
    for format in [Format::Zip, Format::SevenZip, Format::Rar] {
        assert_eq!(take_all(&fs, &state, format, &starting("")), Err(Failure::NotAnArchive), "{format:?}");
        assert!(!root.join("aside").exists());
    }
}

/// A RAR of two members that state 2^63 bytes each.
fn endless_rar() -> Vec<u8> {
    let mut rar = rar_codec::ArchiveBuilder::new();
    rar.add_stored("a", b"x").unwrap();
    rar.add_stored("b", b"x").unwrap();
    let whole = rar.finish();
    // The signature, then blocks: checksum, size, body, data.
    let (mut bytes, mut at) = (whole[..8].to_vec(), 8);
    while at < whole.len() {
        let size = usize::from(whole[at + 4]);
        let mut body = whole[at + 5..at + 5 + size].to_vec();
        let mut data = &[][..];
        if body[0] == 2 {
            data = &whole[at + 5 + size..at + 6 + size];
            // Solid, after the first.
            body[10] = if body.last() == Some(&b'b') { 0x40 } else { 0 };
            body.splice(4..5, [[0x80; 9].as_slice(), &[1]].concat());
        }
        let region = [&[body.len() as u8][..], &body].concat();
        bytes.extend(crc32fast::hash(&region).to_le_bytes());
        bytes.extend(&region);
        bytes.extend(data);
        at += 5 + size + data.len();
    }
    bytes
}

/// A 7z of two members that state `size` bytes each.
fn stored_7z(size: u64) -> Vec<u8> {
    let long = [&[0xFF][..], &size.to_le_bytes()].concat();
    let mut header = vec![1, 4, 6, 0, 2, 9, 1, 1, 0, 7, 0x0B, 2, 0, 1, 1, 0, 1, 1, 0, 0x0C];
    header.extend([&long[..], &long].concat());
    header.extend([0, 8, 0, 0, 5, 2, 0x11, 9, 0, b'a', 0, 0, 0, b'b', 0, 0, 0, 0, 0]);
    let lengths = [2_u64.to_le_bytes(), (header.len() as u64).to_le_bytes()].concat();
    let start = [&lengths[..], &crc32fast::hash(&header).to_le_bytes()].concat();
    let signature = b"7z\xBC\xAF\x27\x1C\x00\x04";
    [&signature[..], &crc32fast::hash(&start).to_le_bytes(), &start, b"xy", &header].concat()
}

#[test]
fn sizes_past_any_card_are_refused_and_never_wrap() {
    let root = |name: &str| Ok(Some(format!("/{name}")));
    let (_, fs, state) = card("members-honest", "pack", &stored_7z(1));
    assert_eq!(take_all(&fs, &state, Format::SevenZip, &root).map(|made| made.len()), Ok(2));
    let cases = [(Format::Rar, endless_rar()), (Format::SevenZip, stored_7z(1 << 63))];
    for (format, bytes) in cases {
        let (_, fs, state) = card("members-endless", "pack", &bytes);
        let failed = take_all(&fs, &state, format, &root).unwrap_err();
        let is_told = matches!(failed, Failure::ArchiveTooLarge | Failure::ScriptBytes);
        assert!(is_told, "{format:?}: {failed:?}");
        // A look at the archive adds the same sizes up.
        fs.rename("/pack", "/pack.any").unwrap();
        let named = if format == Format::Rar { "/pack.rar" } else { "/pack.7z" };
        fs.rename("/pack.any", named).unwrap();
        crate::archive::inspect(&fs, named).unwrap();
    }
}

#[test]
fn a_cancel_is_heard_between_two_names() {
    let names: Vec<String> = (0..50).map(|at| format!("n{at}")).collect();
    let members: Vec<(&str, &[u8])> = names.iter().map(|name| (name.as_str(), &b"x"[..])).collect();
    let mut rar = rar_codec::ArchiveBuilder::new();
    for name in &names {
        rar.add_stored(name, b"x").unwrap();
    }
    let seven = seven_zip(&pattern(300), 1 << 20);
    for (format, bytes) in [(Format::Zip, zip(&members)), (Format::Rar, rar.finish()), (Format::SevenZip, seven)] {
        let (_, fs, state) = card("members-heard", "pack", &bytes);
        let (transfer, asked) = (own(&state), Cell::new(0));
        let place = |_: &str| {
            transfer.cancel();
            asked.set(asked.get() + 1);
            Ok(None)
        };
        assert_eq!(take(&fs, &state, &transfer, format, &place), Err(Failure::Cancelled), "{format:?}");
        assert_eq!(asked.get(), 1, "{format:?}");
    }
}

#[test]
fn the_archives_of_a_run_share_its_bounds() {
    let (_, fs, state) = card("members-load", "pack", &zip(&[("a", b"12345"), ("b", b"1"), ("skip", b"123456789")]));
    let place = |name: &str| Ok((name != "skip").then(|| format!("/{name}")));
    let twice = |load: &Load| {
        [(); 2].map(|()| {
            let transfer = own(&state);
            let at = Unpacking {
                fs: &fs,
                state: &state,
                transfer: &transfer,
                archive: "/pack",
                format: Format::Zip,
                aside: ASIDE,
                load,
            };
            let made = extract(&at, &place).map(|made| made.len()).map_err(|error| Failure::of_io(&error));
            discard(&fs, ASIDE);
            made
        })
    };
    assert_eq!(twice(&Load::of(4, 12)), [Ok(2), Ok(2)]);
    assert_eq!(twice(&Load::of(3, 12)), [Ok(2), Err(Failure::ScriptFiles)]);
    assert_eq!(twice(&Load::of(4, 11)), [Ok(2), Err(Failure::ScriptBytes)]);
}
