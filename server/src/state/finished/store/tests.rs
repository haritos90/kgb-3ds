//! The Done file: rows return, damage gives none.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use super::*;
use crate::host::HostFs;
use crate::state::{Outcome, Subject, VersionsOf};

const PHONE: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));
const ENDED_AT: u64 = 1_795_702_591;

/// An empty card with the app's folder.
fn card(name: &str) -> HostFs {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/done-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
    HostFs::new(&root).unwrap()
}

/// Writes `bytes` as they are, to make damage.
fn put(fs: &dyn Fs, path: &str, bytes: &[u8]) {
    let mut file = fs.create(path, None).unwrap();
    file.write(bytes).unwrap();
    file.finish().unwrap();
}

/// A job's row; other parts differ to tell them apart.
fn job(kind: Kind, subject: Subject, end: JobEnd) -> FinishedJob {
    FinishedJob {
        job: Job::new(kind, subject),
        done: 1_234_567_890_123,
        total: 2_345_678_901_234,
        counts_items: true,
        found: 7,
        skipped: 3,
        end,
        took: Duration::from_millis(61_250),
        undo: Some(9),
        peer: Some(PHONE),
        ended_at: Some(ENDED_AT),
        seq: 0,
        moved: Vec::new(),
        deleted: Vec::new(),
    }
}

/// An install's row.
fn install(name: &str, failure: Option<Fault>, warning: Option<Fault>) -> FinishedInstall {
    let versions = Versions { from: Version::parse("1.0.0"), to: Version::parse("1.2.3"), ..Versions::default() };
    let took = Duration::from_millis(41_250);
    FinishedInstall {
        versions,
        peer: Some(PHONE),
        warning,
        ended_at: Some(ENDED_AT),
        ..FinishedInstall::new(name, 3_341_984, took, failure)
    }
}

/// The row of a script that installed the app `name`.
fn of_app(name: &str, of: VersionsOf) -> FinishedInstall {
    let row = install(name, None, None);
    FinishedInstall { versions: Versions { of, ..row.versions }, ..row }
}

/// A row for every kind, subject, end and outcome.
fn every_row() -> Vec<Finished> {
    let fault = |failure: Failure, detail: &str| Fault {
        failure,
        detail: Some(detail.into()).filter(|text: &String| !text.is_empty()),
    };
    let subjects = [
        Subject::Path("/3ds/Lantern Bay/save.bin".into()),
        Subject::Name("Lantern Bay.cia".into()),
        Subject::Items(12),
        Subject::InFolder { folder: "/music/Albums".into(), count: 5 },
        Subject::Title("Pocket Garden · Base, Update".into()),
        Subject::PendingTitles,
        Subject::UnusedTickets,
        Subject::UnusedMods,
        Subject::SpeedTest,
        Subject::Check(Check::App),
        Subject::Check(Check::List),
        Subject::Check(Check::Games),
        Subject::UndoSpace,
        Subject::None,
    ];
    let ends = [
        JobEnd::Done,
        JobEnd::Cancelled,
        JobEnd::Dropped(fault(Failure::NandOff, "")),
        JobEnd::Failed(fault(Failure::SdFull, "")),
        JobEnd::Failed(fault(Failure::Failed, "os error 5")),
        JobEnd::Newer("0.99.0".into()),
        JobEnd::Ready,
        JobEnd::Warned(fault(Failure::ListStale, "")),
    ];
    let by_kind =
        Kind::ALL.into_iter().map(|kind| job(kind, Subject::Path(format!("/{}", kind.as_str())), JobEnd::Done));
    let by_subject = subjects.into_iter().map(|subject| job(Kind::Copy, subject, JobEnd::Done));
    let by_end = ends.into_iter().map(|end| job(Kind::Check, Subject::Check(Check::List), end));
    let installs = [
        install("Pocket Garden.cia", None, None),
        install("Full.cia", Some(fault(Failure::SdFull, "")), None),
        install("Stopped.cia", Some(Failure::Cancelled.into()), None),
        install("Stale.cia", None, Some(Failure::ListStale.into())),
        FinishedInstall { dsiware: Some(43), ..install("Puzzle Blocks.cia", None, None) },
        FinishedInstall { ended_at: None, ..install("Timeless.cia", None, None) },
        FinishedInstall { needs_seed: true, ..install("Crystal Harbor.cia", None, None) },
        FinishedInstall::new("ticket.tik", 0, Duration::ZERO, None),
        of_app("Lantern Bay", VersionsOf::App),
        of_app("Lantern Bay 2.0", VersionsOf::AppUpdate),
    ];
    let timeless_job =
        FinishedJob { ended_at: None, ..job(Kind::Copy, Subject::Path("/old.bin".into()), JobEnd::Done) };
    let jobs = by_kind.chain(by_subject).chain(by_end).chain([timeless_job]).map(Finished::Job);
    jobs.chain(installs.into_iter().map(Finished::Install)).collect()
}

/// `rows` as read back: whole milliseconds.
fn after_a_restart(rows: &[Finished]) -> Vec<Finished> {
    let millis = |took: Duration| Duration::from_millis(took.as_millis() as u64);
    let read = |row: &Finished| match row {
        Finished::Install(install) => {
            Finished::Install(FinishedInstall { took: millis(install.took), ..install.clone() })
        }
        Finished::Job(ended) => Finished::Job(FinishedJob { took: millis(ended.took), seq: 0, ..ended.clone() }),
    };
    rows.iter().map(read).collect()
}

#[test]
fn every_kind_subject_end_and_outcome_reads_back_as_written() {
    let rows = every_row();
    assert!(rows.len() > FINISHED_KEPT, "the test keeps more than the list does");
    for chunk in rows.chunks(FINISHED_KEPT) {
        assert_eq!(decode(encode(chunk).as_bytes()), Some(after_a_restart(chunk)));
    }
    let outcomes = |rows: &[Finished]| {
        rows.iter()
            .map(|row| match row {
                Finished::Install(install) => install.outcome(),
                Finished::Job(ended) => ended.outcome(),
            })
            .collect::<Vec<Outcome>>()
    };
    let read: Vec<Finished> =
        rows.chunks(FINISHED_KEPT).flat_map(|chunk| decode(encode(chunk).as_bytes()).unwrap()).collect();
    assert_eq!(outcomes(&read), outcomes(&rows));
    for outcome in [Outcome::Success, Outcome::Warning, Outcome::Failure, Outcome::Neutral] {
        assert!(outcomes(&read).contains(&outcome), "{outcome:?}");
    }
}

#[test]
fn a_row_written_before_the_dsiware_count_time_or_seed_flag_reads_without_them() {
    let blocks = FinishedInstall { dsiware: Some(43), needs_seed: true, ..install("Puzzle Blocks.cia", None, None) };
    let line = install_line(&blocks);
    let drop_last = |text: &str| text.rsplit_once(FIELD).map(|(kept, _)| kept.to_string()).unwrap();
    let without_seed = drop_last(&line);
    let without_time = drop_last(&without_seed);
    let older = drop_last(&without_time);
    let read = |line: &str| match row(line) {
        Some(Finished::Install(install)) => (install.dsiware, install.ended_at, install.needs_seed),
        other => panic!("{other:?}"),
    };
    assert_eq!(read(&line), (Some(43), Some(ENDED_AT), true));
    assert_eq!(read(&without_seed), (Some(43), Some(ENDED_AT), false));
    assert_eq!(read(&without_time), (Some(43), None, false));
    assert_eq!(read(&older), (None, None, false));
}

#[test]
fn every_trailing_install_field_combination_and_legacy_row_decodes_cleanly() {
    let backup = "/3ds/kgb/saves/dsiware/000480044B4A4F4A/2026-12-20_010203";
    for dsiware in [None, Some(43)] {
        for ended_at in [None, Some(ENDED_AT)] {
            for needs_seed in [false, true] {
                for save in [SaveNote::None, SaveNote::Kept, SaveNote::Restored, SaveNote::BackupKept] {
                    for save_backup in [None, Some(backup.to_string())] {
                        let entry = FinishedInstall {
                            dsiware,
                            ended_at,
                            needs_seed,
                            save,
                            save_backup: save_backup.clone(),
                            ..install("Harbor.cia", None, None)
                        };
                        let line = install_line(&entry);
                        let fields: Vec<&str> = line.split(FIELD).collect();
                        let expected_len = if save == SaveNote::None && save_backup.is_none() { 14 } else { 16 };
                        assert_eq!(fields.len(), expected_len, "{line:?}");
                        if dsiware.is_none() {
                            assert_eq!(fields[11], "", "{line:?}");
                        }
                        if ended_at.is_none() {
                            assert_eq!(fields[12], "", "{line:?}");
                        }
                        if expected_len == 16 && save == SaveNote::None {
                            assert_eq!(fields[14], "", "{line:?}");
                        }
                        let rows = vec![Finished::Install(entry.clone())];
                        assert_eq!(decode(encode(&rows).as_bytes()), Some(after_a_restart(&rows)));
                    }
                }
            }
        }
    }
    let eleven = "i\tOld.cia\t\t1.0.0\t1024\t500\t\t\t\t\t\n";
    let twelve = "i\tGame.cia\t1.0.0\t1.1.0\t4096\t2000\t192.168.1.20\t\t\t\t\t41\n";
    let twelve_empty = "i\tPlain.cia\t1.0.0\t1.1.0\t4096\t2000\t192.168.1.20\t\t\t\t\t\n";
    let thirteen = format!("i\tTimed.cia\t1.0.0\t1.1.0\t4096\t2000\t192.168.1.20\t\t\t\t\t42\t{ENDED_AT}\n");
    let fourteen = format!("i\tSeed.cia\t1.0.0\t1.1.0\t4096\t2000\t192.168.1.20\t\t\t\t\t\t{ENDED_AT}\t1\n");
    let body = format!("{MAGIC}\t1\n{eleven}{twelve}{twelve_empty}{thirteen}{fourteen}");
    let read = decode(sealed(&body, 5).as_bytes()).unwrap();
    let got: Vec<_> = read
        .iter()
        .map(|item| {
            let item = item.as_install().unwrap();
            (item.dsiware, item.ended_at, item.needs_seed, item.save, item.save_backup.clone())
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (None, None, false, SaveNote::None, None),
            (Some(41), None, false, SaveNote::None, None),
            (None, None, false, SaveNote::None, None),
            (Some(42), Some(ENDED_AT), false, SaveNote::None, None),
            (None, Some(ENDED_AT), true, SaveNote::None, None),
        ]
    );
}

#[test]
fn an_install_that_lost_the_old_version_round_trips() {
    for save_backup in [None, Some("/3ds/kgb/saves/3ds/Harbor/2026-12-20_010203".to_string())] {
        for of in [VersionsOf::Title, VersionsOf::App] {
            let mut gone = FinishedInstall { save_backup: save_backup.clone(), ..install("Harbor.cia", None, None) };
            gone.is_old_gone = true;
            gone.versions.of = of;
            assert_eq!(install_line(&gone).split(FIELD).count(), 18);
            let rows = vec![Finished::Install(gone)];
            assert_eq!(decode(encode(&rows).as_bytes()), Some(after_a_restart(&rows)));
        }
    }
}

#[test]
fn a_legacy_timeless_done_file_reads_every_row_without_a_time() {
    let old_job = "j\tcopy\tpath\t/a.bin\t\t10\t10\t0\t0\t1500\t\t192.168.1.20\tdone\t\t\t0\n";
    let oldest_job = "j\tdelete\tpath\t/b.bin\t\t1\t1\t0\t0\t200\t\t\tdone\t\t\n";
    let old_install = "i\tGame.cia\t1.0.0\t1.1.0\t4096\t2000\t192.168.1.20\t\t\t\t\t41\n";
    let oldest_install = "i\tOld.cia\t\t1.0.0\t1024\t500\t\t\t\t\t\n";
    let body = format!("{MAGIC}\t1\n{old_job}{oldest_job}{old_install}{oldest_install}");
    let read = decode(sealed(&body, 4).as_bytes()).unwrap();
    assert_eq!(read.len(), 4);
    assert!(read.iter().all(|item| item.ended_at().is_none()));
    assert_eq!(read[2].as_install().and_then(|install| install.dsiware), Some(41));
    assert_eq!(read[2].as_install().map(|install| install.needs_seed), Some(false));
    assert_eq!(read[3].as_install().map(|install| install.name.as_str()), Some("Old.cia"));
    assert_eq!(read[3].as_install().map(|install| install.needs_seed), Some(false));
}

#[test]
fn save_notes_and_backup_paths_round_trip_through_the_store() {
    let path = "/3ds/kgb/saves/dsiware/000480044B4A4F4A/2026-12-20_010203";
    let rows = vec![
        Finished::Install(FinishedInstall { save: SaveNote::Kept, ..install("a.cia", None, None) }),
        Finished::Install(FinishedInstall { save: SaveNote::Restored, ..install("b.cia", None, None) }),
        Finished::Install(FinishedInstall {
            save: SaveNote::BackupKept,
            save_backup: Some(path.into()),
            ..install("c.cia", None, Some(Fault { failure: Failure::SaveSizeChanged, detail: Some(path.into()) }))
        }),
    ];
    let back = decode(encode(&rows).as_bytes()).unwrap();
    let pairs: Vec<(SaveNote, Option<String>)> =
        back.into_iter().filter_map(|row| row.as_install().map(|i| (i.save, i.save_backup.clone()))).collect();
    assert_eq!(pairs, [(SaveNote::Kept, None), (SaveNote::Restored, None), (SaveNote::BackupKept, Some(path.into()))]);
}

#[test]
fn every_failure_keeps_its_key_and_what_the_system_said() {
    let faults: Vec<Fault> = Failure::ALL
        .into_iter()
        .map(|failure| Fault { failure, detail: Some(format!("{failure} said \"no\"\tand\nmore \\ here")) })
        .collect();
    for chunk in faults.chunks(FINISHED_KEPT) {
        let rows: Vec<Finished> =
            chunk.iter().map(|fault| Finished::Install(install("a.cia", Some(fault.clone()), None))).collect();
        let read = decode(encode(&rows).as_bytes()).unwrap();
        let failures: Vec<Option<Fault>> =
            read.into_iter().map(|row| row.as_install().and_then(|install| install.failure.clone())).collect();
        assert_eq!(failures, chunk.iter().cloned().map(Some).collect::<Vec<_>>());
    }
}

#[test]
fn the_longest_and_non_latin_names_read_back() {
    let longest = "ä".repeat(TEXT_BYTES_MAX / 2);
    assert_eq!(longest.len(), TEXT_BYTES_MAX);
    let names = [
        longest,
        "a".repeat(TEXT_BYTES_MAX),
        "ゲーム 🎮 Pokémon — Ωmega.3dsx".into(),
        "tab\there\nnew \\ line\r".into(),
    ];
    for name in names {
        let rows = [
            Finished::Job(job(Kind::Upload, Subject::Path(name.clone()), JobEnd::Done)),
            Finished::Job(job(
                Kind::Copy,
                Subject::InFolder { folder: name.clone(), count: 2 },
                JobEnd::Newer(name.clone()),
            )),
            Finished::Install(install(&name, None, None)),
        ];
        assert_eq!(decode(encode(&rows).as_bytes()), Some(after_a_restart(&rows)), "{name:.20}");
    }
}

#[test]
fn a_name_past_the_limit_is_cut_at_a_letter() {
    let long = "ä".repeat(TEXT_BYTES_MAX);
    let rows = [Finished::Job(job(Kind::Delete, Subject::Path(long), JobEnd::Done))];
    let read = decode(encode(&rows).as_bytes()).unwrap();
    let Finished::Job(ended) = &read[0] else { panic!("a job") };
    let Subject::Path(path) = &ended.job.subject else { panic!("a path") };
    assert_eq!(path.len(), TEXT_BYTES_MAX);
    assert!(path.chars().all(|letter| letter == 'ä'));
}

/// The file's text with its last line made for `body`.
fn sealed(body: &str, rows: usize) -> String {
    format!("{body}{END}{FIELD}{rows}{FIELD}{:08x}\n", crc32fast::hash(body.as_bytes()))
}

#[test]
fn a_file_from_a_later_version_loses_only_what_it_added() {
    let known = "j\tdelete\tpath\t/a.txt\t\t1\t2\t0\t0\t1500\t\t192.168.1.20\tdone\t\t\n";
    let wider = "j\tdelete\tpath\t/b.txt\t\t1\t2\t0\t0\t1500\t\t\tdone\t\t\tfuture\tcolumns\n";
    let unknown_kind = "j\tteleport\tpath\t/c.txt\t\t1\t2\t0\t0\t1500\t\t\tdone\t\t\n";
    let unknown_subject = "j\tdelete\tbookmark\t/d.txt\t\t1\t2\t0\t0\t1500\t\t\tdone\t\t\n";
    let unknown_row = "x\tsomething\tnew\n";
    let unknown_failure = "i\te.cia\t\t\t5\t10\t\tnot_a_failure_yet\tsaid\t\t\n";
    let body = format!("{MAGIC}\t1\n{known}{wider}{unknown_kind}{unknown_subject}{unknown_row}{unknown_failure}");
    let read = decode(sealed(&body, 6).as_bytes()).unwrap();
    let names: Vec<String> = read
        .iter()
        .map(|row| match row {
            Finished::Job(ended) => ended.job.path().unwrap_or_default().to_string(),
            Finished::Install(install) => install.name.clone(),
        })
        .collect();
    assert_eq!(names, ["/a.txt", "/b.txt", "e.cia"]);
    let Finished::Install(stranger) = &read[2] else { panic!("an install") };
    assert_eq!(stranger.failure, Some(Fault { failure: Failure::Failed, detail: Some("said".into()) }));
    // A format this version cannot read is no list.
    let later = format!("{MAGIC}\t2\n{known}");
    assert_eq!(decode(sealed(&later, 1).as_bytes()), None);
}

#[test]
fn a_legacy_hash_row_is_dropped_when_restoring_done_history() {
    let upload = "j\tupload\tpath\t/notes.txt\t\t11\t11\t0\t0\t50\t\t192.168.1.20\tdone\t\t\t0\n";
    let hash = "j\thash\tpath\t/big.cia\t\t1024\t1024\t0\t0\t50\t\t\tdone\t\t\t0\n";
    let title = "i\tGame.cia\t\t1.0.0\t4096\t2000\t192.168.1.20\t\t\t\t\t\n";
    let body = format!("{MAGIC}\t1\n{upload}{hash}{title}");
    let read = decode(sealed(&body, 3).as_bytes()).unwrap();
    let names: Vec<String> = read
        .iter()
        .map(|row| match row {
            Finished::Job(ended) => ended.job.path().unwrap_or_default().to_string(),
            Finished::Install(install) => install.name.clone(),
        })
        .collect();
    assert_eq!(names, ["/notes.txt", "Game.cia"]);
}

#[test]
fn a_row_counts_bytes_unless_its_line_says_items() {
    let older = "j\tcopy\tpath\t/a.bin\t\t1\t2\t0\t0\t1500\t\t\tdone\t\t\n";
    let newer = "j\tdelete\tpath\t/b\t\t1\t2\t0\t0\t1500\t\t\tdone\t\t\t1\n";
    let read = decode(sealed(&format!("{MAGIC}\t1\n{older}{newer}"), 2).as_bytes()).unwrap();
    let counts_items = |row: &Finished| matches!(row, Finished::Job(ended) if ended.counts_items);
    assert_eq!(read.iter().map(counts_items).collect::<Vec<_>>(), [false, true]);
}

#[test]
fn a_file_cut_at_any_length_or_changed_in_any_byte_reads_as_none() {
    let whole = encode(&every_row()[..FINISHED_KEPT]);
    assert!(decode(whole.as_bytes()).is_some());
    for length in 0..whole.len() {
        assert_eq!(decode(&whole.as_bytes()[..length]), None, "cut at {length}");
    }
    let mut bytes = whole.into_bytes();
    for at in (0..bytes.len()).step_by(7) {
        bytes[at] ^= 0x01;
        assert_eq!(decode(&bytes), None, "changed at {at}");
        bytes[at] ^= 0x01;
    }
    assert_eq!(decode(b""), None);
    assert_eq!(decode(sealed("", 0).as_bytes()), None, "no header");
    assert_eq!(decode(encode(&[]).as_bytes()), Some(Vec::new()));
}

#[test]
fn the_most_a_file_holds_stays_within_what_is_read() {
    // Tabs are the letters that cost two bytes each.
    let longest = "\t".repeat(TEXT_BYTES_MAX);
    let noisy = Fault { failure: Failure::ArchiveNameRefused, detail: Some("\t".repeat(DETAIL_BYTES_MAX)) };
    let row = |at: usize| match at % 2 {
        0 => {
            let ended = job(Kind::Move, Subject::Path(longest.clone()), JobEnd::Newer(longest.clone()));
            Finished::Job(FinishedJob { undo: Some(u32::MAX), ended_at: Some(u64::MAX), ..ended })
        }
        _ => Finished::Install(FinishedInstall {
            size: u64::MAX,
            took: Duration::from_millis(u64::MAX),
            ended_at: Some(u64::MAX),
            ..install(&longest, Some(noisy.clone()), Some(noisy.clone()))
        }),
    };
    let rows: Vec<Finished> = (0..FINISHED_KEPT).map(row).collect();
    let size = encode(&rows).len() as u64;
    assert!(size < FILE_BYTES_MAX / 2, "the largest the format makes: {size} bytes");
    assert_eq!(decode(encode(&rows).as_bytes()).map(|read| read.len()), Some(FINISHED_KEPT));
    // In use a row is about a hundred bytes.
    let plain = encode(&[Finished::Job(job(Kind::Copy, Subject::Path("/3ds/Lantern Bay.3dsx".into()), JobEnd::Done))]);
    assert!(plain.len() < 160, "{} bytes", plain.len());
}

mod keeping;
