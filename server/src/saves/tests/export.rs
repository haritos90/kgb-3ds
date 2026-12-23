//! A backup's ZIP, read back by the archive reader.

use std::io::{self, Write};
use std::path::PathBuf;

use super::bench::{Bench, bench, bench_named, files, first_save};
use super::faulty::Op;
use crate::archive;
use crate::card::dirs;
use crate::config::Settings;
use crate::failure::Failure;
use crate::host::HostSystem;
use crate::platform::Fs;
use crate::pump::BUFFER_SIZE;
use crate::saves::{Backup, Export, backups};
use crate::state::{Job, Kind, Reach, State, Subject, Transfer};
use crate::storage::Unpack;
use crate::storage::saves::tests::GAME;

fn export(bench: &Bench, backup: &Backup) -> Export {
    Export::new(&bench.sd, &bench.game, backup, None).unwrap()
}

/// The archive `export` sends from `fs`, and how it ended.
fn sent_from(bench: &Bench, fs: &dyn Fs, export: &Export) -> (Vec<u8>, io::Result<()>) {
    let active =
        bench.state.begin(Job::new(Kind::Download, Subject::Path("/backup".into())), export.length, Reach::Anywhere);
    let mut out = Vec::new();
    let sent = export.send(fs, (&HostSystem::default(), &bench.state), &active.transfer, &mut out);
    (out, sent)
}

/// The whole archive; its progress ends at its length.
fn sent(bench: &Bench, export: &Export) -> Vec<u8> {
    let (bytes, result) = sent_from(bench, &bench.sd, export);
    result.unwrap();
    assert_eq!(bytes.len() as u64, export.length);
    bytes
}

/// The folder `bytes` unpack into, read by the archive reader.
fn unpacked(bench: &Bench, bytes: &[u8]) -> PathBuf {
    std::fs::write(bench.on_disk("/pack.zip"), bytes).unwrap();
    let state = State::new(Settings::default());
    archive::extract(&bench.sd, &bench.sd, &state, "/pack.zip", Unpack::default(), Reach::Anywhere);
    bench.on_disk("/pack")
}

/// The entry names the directory lists, in order.
fn names(bytes: &[u8]) -> Vec<String> {
    let short = |at: usize| usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
    let end = bytes.len() - 22;
    let count = short(end + 10);
    let mut at = u32::from_le_bytes(bytes[end + 16..end + 20].try_into().unwrap()) as usize;
    let mut found = Vec::new();
    for _ in 0..count {
        let name = at + 46;
        found.push(String::from_utf8(bytes[name..name + short(at + 28)].to_vec()).unwrap());
        at = name + short(at + 28) + short(at + 30) + short(at + 32);
    }
    found
}

fn old_version(bench: &Bench) -> Backup {
    let version = format!("{}/{}/20200101-000000", dirs::SAVES, bench.game.folder);
    for (path, bytes) in [("main.sav", &b"old"[..]), ("slot/2.sav", b"older")] {
        let at = bench.on_disk(&format!("{version}/{path}"));
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, bytes).unwrap();
    }
    backups(&bench.sd, &bench.game).into_iter().find(|backup| backup.path == version).unwrap()
}

#[test]
fn a_new_version_is_its_notes_then_its_save_tree() {
    let bench = bench("export-new");
    let made = bench.back_up().unwrap();
    let export = export(&bench, &made);
    let bytes = sent(&bench, &export);
    assert_eq!(names(&bytes), ["backup.ini", "save/", "save/main.sav", "save/slot/", "save/slot/2.sav"]);
    let unpacked = unpacked(&bench, &bytes);
    assert_eq!(
        std::fs::read(unpacked.join("backup.ini")).unwrap(),
        std::fs::read(bench.on_disk(&made.path).join("backup.ini")).unwrap()
    );
    assert_eq!(files(&unpacked.join("save")), first_save());
    let stamp = made.name();
    assert_eq!(export.name, format!("Skyglider Resort 0004000000126300 {stamp}.zip"));
}

#[test]
fn an_old_version_is_its_plain_files() {
    let bench = bench("export-old");
    let old = old_version(&bench);
    let export = export(&bench, &old);
    let bytes = sent(&bench, &export);
    assert_eq!(names(&bytes), ["main.sav", "slot/", "slot/2.sav"]);
    let unpacked = unpacked(&bench, &bytes);
    let expected = [("main.sav".to_string(), b"old".to_vec()), ("slot/2.sav".to_string(), b"older".to_vec())];
    assert_eq!(files(&unpacked), expected);
    assert_eq!(export.name, "Skyglider Resort 0004000000126300 20200101-000000.zip");
}

#[test]
fn an_empty_save_leaves_the_notes_and_a_bare_save_folder() {
    let bench = bench("export-empty");
    std::fs::remove_dir_all(bench.shelf.save(GAME)).unwrap();
    std::fs::create_dir_all(bench.shelf.save(GAME)).unwrap();
    let made = bench.back_up().unwrap();
    let bytes = sent(&bench, &export(&bench, &made));
    assert_eq!(names(&bytes), ["backup.ini", "save/"]);
    let unpacked = unpacked(&bench, &bytes);
    assert!(unpacked.join("save").is_dir() && unpacked.join("backup.ini").is_file());
    assert!(files(&unpacked.join("save")).is_empty());
}

#[test]
fn nested_folders_empty_files_and_unicode_names_come_through() {
    let bench = bench("export-tree");
    bench.shelf.fill(GAME, &[("a/b/c/deep.sav", b"deep"), ("zero.sav", b""), ("Pokémon/日本語 ✓.sav", b"unicode")]);
    std::fs::create_dir_all(bench.shelf.save(GAME).join("hollow/inner")).unwrap();
    let made = bench.back_up().unwrap();
    let bytes = sent(&bench, &export(&bench, &made));
    let expected = [
        "backup.ini",
        "save/",
        "save/Pokémon/",
        "save/Pokémon/日本語 ✓.sav",
        "save/a/",
        "save/a/b/",
        "save/a/b/c/",
        "save/a/b/c/deep.sav",
        "save/hollow/",
        "save/hollow/inner/",
        "save/main.sav",
        "save/slot/",
        "save/slot/2.sav",
        "save/zero.sav",
    ];
    assert_eq!(names(&bytes), expected);
    let unpacked = unpacked(&bench, &bytes).join("save");
    assert_eq!(std::fs::read(unpacked.join("a/b/c/deep.sav")).unwrap(), b"deep");
    assert_eq!(std::fs::read(unpacked.join("zero.sav")).unwrap(), b"");
    assert_eq!(std::fs::read(unpacked.join("Pokémon/日本語 ✓.sav")).unwrap(), b"unicode");
    assert!(unpacked.join("hollow/inner").is_dir());
}

/// Bytes that differ from block to block.
fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|n| (n % 251) as u8 ^ (n / 4096) as u8).collect()
}

/// Counts the biggest piece written at once.
struct Pieces {
    bytes: Vec<u8>,
    biggest: usize,
}

impl Write for Pieces {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.biggest = self.biggest.max(bytes.len());
        self.bytes.extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Cancels once the first bytes are out.
struct Cancelling(Vec<u8>, std::sync::Arc<Transfer>);
impl Write for Cancelling {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.extend(bytes);
        self.1.cancel();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_big_file_goes_out_in_blocks_never_whole() {
    let bench = bench("export-big");
    let big = pattern(BUFFER_SIZE * 9 + 123);
    std::fs::write(bench.shelf.save(GAME).join("big.sav"), &big).unwrap();
    let made = bench.back_up().unwrap();
    let export = export(&bench, &made);
    let active =
        bench.state.begin(Job::new(Kind::Download, Subject::Path("/backup".into())), export.length, Reach::Anywhere);
    let mut out = Pieces { bytes: Vec::new(), biggest: 0 };
    export.send(&bench.sd, (&HostSystem::default(), &bench.state), &active.transfer, &mut out).unwrap();
    assert!(out.biggest <= BUFFER_SIZE, "{}", out.biggest);
    assert_eq!(out.bytes.len() as u64, export.length);
    assert_eq!(std::fs::read(unpacked(&bench, &out.bytes).join("save/big.sav")).unwrap(), big);
}

#[test]
fn a_damaged_version_is_refused_before_anything_is_sent() {
    let bench = bench("export-damaged");
    let made = bench.back_up().unwrap();
    std::fs::write(bench.on_disk(&made.path).join("save/main.sav"), b"firsT").unwrap();
    let refused = Export::new(&bench.sd, &bench.game, &made, None).err();
    assert_eq!(refused.as_ref().and_then(Failure::carried), Some(Failure::BackupDamaged));
    std::fs::remove_file(bench.on_disk(&made.path).join("save/slot/2.sav")).unwrap();
    std::fs::write(bench.on_disk(&made.path).join("save/main.sav"), b"first").unwrap();
    let refused = Export::new(&bench.sd, &bench.game, &made, None).err();
    assert_eq!(refused.as_ref().and_then(Failure::carried), Some(Failure::BackupDamaged));
}

#[test]
fn a_cancel_stops_the_stream_before_the_next_piece() {
    let bench = bench("export-cancel");
    let made = bench.back_up().unwrap();
    let export = export(&bench, &made);
    let active =
        bench.state.begin(Job::new(Kind::Download, Subject::Path("/backup".into())), export.length, Reach::Anywhere);
    let transfer = active.transfer.clone();
    let mut out = Cancelling(Vec::new(), transfer);
    let sent = export.send(&bench.sd, (&HostSystem::default(), &bench.state), &active.transfer, &mut out);
    let stopped = sent.unwrap_err();
    assert_eq!(Failure::carried(&stopped), Some(Failure::Cancelled));
    assert!((out.0.len() as u64) < export.length);
}

#[test]
fn a_version_removed_while_it_streams_ends_the_stream_with_a_failure() {
    let bench = bench("export-removed");
    let made = bench.back_up().unwrap();
    let export = export(&bench, &made);
    let (faulty, version) = (bench.faulty(), bench.on_disk(&made.path));
    faulty.on(Op::Open, "save/slot/2.sav", move || std::fs::remove_dir_all(&version).unwrap());
    let (bytes, sent) = sent_from(&bench, &faulty, &export);
    assert_eq!(sent.unwrap_err().kind(), io::ErrorKind::NotFound);
    assert!((bytes.len() as u64) < export.length);
    assert!(backups(&bench.sd, &bench.game).is_empty());
}

#[test]
fn a_download_is_named_by_the_game_its_id_and_the_stamp_and_safe_anywhere() {
    let name_of = |title: &str| {
        let bench = bench_named("export-name", title);
        let made = bench.back_up().unwrap();
        (export(&bench, &made).name, made.name().to_string())
    };
    let (name, stamp) = name_of("A/B: C*? \"x\" <y>|z. ");
    assert_eq!(name, format!("A B C x y z 0004000000126300 {stamp}.zip"));
    let (name, stamp) = name_of(&"é".repeat(80));
    assert_eq!(name, format!("{} 0004000000126300 {stamp}.zip", "é".repeat(50)));
    assert!(name.len() < 255);
    let (name, stamp) = name_of("");
    assert_eq!(name, format!("0004000000126300 {stamp}.zip"));
}
