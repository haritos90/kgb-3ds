use std::path::PathBuf;
use std::sync::mpsc;

use super::*;
use crate::host::HostFs;
use crate::tests::waiting::is_silent;

const LANGUAGE: u8 = 1;

/// An empty card with the app's folder.
fn fresh(name: &str) -> io::Result<HostFs> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/kept-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("3ds/kgb"))?;
    HostFs::new(&root)
}

fn game() -> (Build, Arc<Reading>) {
    let reading = Reading {
        product: "CTR-P-ABCE".into(),
        items: None,
        installed: Some(1_795_564_800),
        name: "A game".into(),
        full_name: Some("A game: the long name".into()),
        publisher: "A studio".into(),
        region: 2,
        small: (0..ICON_PIXELS as u16).collect(),
        starts: None,
    };
    (Build { id: 0x0004_0000_0012_6300, media: Media::Sd, version: 1040, size: 1 << 30 }, Arc::new(reading))
}

fn dlc() -> (Build, Arc<Reading>) {
    let items = Some(Items { installed: 3, total: Some(12) });
    let reading = Reading { items, name: "Añadidos".into(), ..Reading::default() };
    (Build { id: 0x0004_008C_0012_6300, media: Media::Nand, version: 0, size: 4096 }, Arc::new(reading))
}

/// A DSiWare forwarder and the game file it starts.
fn forwarder() -> (Build, Arc<Reading>) {
    let reading = Reading {
        name: "Puzzle Town".into(),
        starts: Some(Probed::card("/roms/nds/Puzzle Town.nds".into())),
        ..dlc().1.as_ref().clone()
    };
    (Build { id: 0x0004_8004_4B5A_5A41, media: Media::Nand, version: 0, size: 1 << 20 }, Arc::new(reading))
}

/// A RetroArch own-core icon and a Red Viper forwarder.
fn emu_icons() -> Vec<(Build, Arc<Reading>)> {
    let own = Reading {
        name: "Pocket Lantern".into(),
        starts: Some(Probed {
            path: "/roms/gb/Pocket Lantern.gbc".into(),
            runner: Runner::Core(CoreInfo { key: "gambatte".into(), version: Some(2), mode: CoreMode::Own }),
        }),
        ..Reading::default()
    };
    let shared = Reading {
        name: "Sky Racer".into(),
        starts: Some(Probed {
            path: "/roms/snes/Sky Racer.sfc".into(),
            runner: Runner::Core(CoreInfo { key: "snes9x2010".into(), version: None, mode: CoreMode::Shared }),
        }),
        ..Reading::default()
    };
    let vb = Reading {
        name: "Star Volley".into(),
        starts: Some(Probed { path: String::new(), runner: Runner::RedViper }),
        ..Reading::default()
    };
    vec![
        (Build { id: 0x0004_0000_0931_0000, media: Media::Sd, version: 2, size: 4 << 20 }, Arc::new(own)),
        (Build { id: 0x0004_0000_0931_0100, media: Media::Sd, version: 0, size: 300 << 10 }, Arc::new(shared)),
        (Build { id: 0x0004_0000_0931_0200, media: Media::Sd, version: 0, size: 2 << 20 }, Arc::new(vb)),
    ]
}

struct BlockingOpenFs {
    inner: HostFs,
    entered: mpsc::Sender<()>,
    release: Mutex<Option<mpsc::Receiver<()>>>,
}

impl Fs for BlockingOpenFs {
    fn list(&self, path: &str, each: &mut dyn FnMut(crate::platform::Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }

    fn stat(&self, path: &str) -> io::Result<crate::platform::Entry> {
        self.inner.stat(path)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn crate::platform::FileRead>> {
        if let Some(wait) = self.release.locked().take() {
            self.entered.send(()).ok();
            wait.recv().ok();
        }
        self.inner.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn crate::platform::FileWrite>> {
        self.inner.create(path, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn crate::platform::FileWrite>> {
        self.inner.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }

    fn space(&self) -> io::Result<crate::platform::Space> {
        self.inner.space()
    }
}

#[test]
fn a_packed_file_reads_back_the_same() {
    let mut rows = vec![game(), dlc(), forwarder()];
    rows.extend(emu_icons());
    let title = forwarder().1.title(&forwarder().0);
    assert_eq!(
        title.starts.as_ref().map(|starts| (starts.path.as_str(), starts.is_there)),
        Some(("/roms/nds/Puzzle Town.nds", None))
    );
    assert_eq!(Reading::of(&title).and_then(|reading| reading.starts), forwarder().1.starts.clone());
    assert_eq!(unpack(LANGUAGE, &pack(LANGUAGE, &rows)), Some(rows));
    assert_eq!(unpack(LANGUAGE, &pack(LANGUAGE, &[])), Some(Vec::new()));
}

#[test]
fn h3t3_rejects_inconsistent_probed_runner_states() {
    let build = Build { id: 0x0004_0000_0931_0000, media: Media::Sd, version: 1, size: 1 << 20 };
    let bad = [
        Probed { path: String::new(), runner: Runner::Card },
        Probed {
            path: String::new(),
            runner: Runner::Core(CoreInfo { key: "gambatte".into(), version: Some(1), mode: CoreMode::Own }),
        },
        Probed {
            path: "/roms/gb/Game.gb".into(),
            runner: Runner::Core(CoreInfo { key: String::new(), version: None, mode: CoreMode::Own }),
        },
        Probed {
            path: "/roms/gb/Game.gb".into(),
            runner: Runner::Core(CoreInfo { key: "gambatte".into(), version: Some(0), mode: CoreMode::Own }),
        },
        Probed { path: "/roms/vb/Game.vb".into(), runner: Runner::RedViper },
    ];
    for starts in bad {
        let reading = Arc::new(Reading { name: "Bad".into(), starts: Some(starts.clone()), ..Reading::default() });
        let bytes = pack(LANGUAGE, &[(build, reading)]);
        assert_eq!(unpack(LANGUAGE, &bytes), None, "{starts:?}");
    }
}

#[test]
fn an_older_h3t2_cache_upgrades_quietly_on_restore() {
    let fs = fresh("upgrade-h3t2").unwrap();
    let mut old = b"H3T2".to_vec();
    old.push(LANGUAGE);
    old.extend(0u32.to_le_bytes());
    old.extend(crc32fast::hash(&old).to_le_bytes());
    card::write_whole(&fs, TITLES_FILE, &old).unwrap();
    assert_eq!(unpack(LANGUAGE, &old), None);
    let kept = Kept::default();
    kept.begin(&fs, LANGUAGE);
    assert_eq!(kept.of(&game().0), None);
    kept.keep(&fs, LANGUAGE, vec![game()]).unwrap();
    let fresh_kept = Kept::default();
    fresh_kept.restore(&fs, LANGUAGE);
    assert_eq!(fresh_kept.of(&game().0), Some(game().1));
}

#[test]
fn a_card_title_is_not_kept() {
    let (build, reading) = game();
    let on_card = (Build { media: Media::GameCard, ..build }, reading);
    assert_eq!(unpack(LANGUAGE, &pack(LANGUAGE, &[on_card, dlc()])), Some(vec![dlc()]));
}

#[test]
fn a_damaged_cut_or_foreign_file_reads_as_none() {
    let bytes = pack(LANGUAGE, &[game(), dlc()]);
    assert_eq!(unpack(LANGUAGE + 1, &bytes), None);
    for at in [0, 4, 9, 40, bytes.len() - 1] {
        let mut damaged = bytes.clone();
        damaged[at] ^= 1;
        assert_eq!(unpack(LANGUAGE, &damaged), None, "byte {at}");
    }
    assert!((0..bytes.len()).step_by(7).all(|cut| unpack(LANGUAGE, &bytes[..cut]).is_none()));
}

#[test]
fn readings_come_back_in_the_next_run_and_a_same_list_writes_nothing() {
    let fs = fresh("next-run").unwrap();
    let first = Kept::default();
    first.begin(&fs, LANGUAGE);
    assert_eq!(first.of(&game().0), None);
    first.keep(&fs, LANGUAGE, vec![game(), dlc()]).unwrap();
    let next = Kept::default();
    next.restore(&fs, LANGUAGE);
    assert_eq!(next.of(&game().0), Some(game().1));
    fs.remove_file(TITLES_FILE).unwrap();
    next.keep(&fs, LANGUAGE, vec![game(), dlc()]).unwrap();
    assert!(fs.stat(TITLES_FILE).is_err(), "an unchanged list wrote the file");
    next.keep(&fs, LANGUAGE, vec![dlc()]).unwrap();
    assert!(fs.stat(TITLES_FILE).is_ok());
    assert_eq!(next.of(&game().0), None);
}

#[test]
fn an_install_forgets_every_build_of_its_title() {
    let kept = Kept::default();
    let (build, reading) = game();
    let older = Build { version: 0, ..build };
    kept.held.locked().readings = sort_readings(vec![(build, reading.clone()), (older, reading), dlc()]);
    kept.forget(build.id);
    assert_eq!((kept.of(&build), kept.of(&older), kept.of(&dlc().0).is_some()), (None, None, true));
    kept.clear();
    assert_eq!(kept.of(&dlc().0), None);
}

#[test]
fn what_is_dropped_while_a_scan_runs_stays_dropped() {
    let fs = fresh("dropped").unwrap();
    let kept = Kept::default();
    kept.begin(&fs, LANGUAGE);
    kept.forget(game().0.id);
    kept.keep(&fs, LANGUAGE, vec![game(), dlc()]).unwrap();
    assert_eq!((kept.of(&game().0), kept.of(&dlc().0).is_some()), (None, true));
    kept.begin(&fs, LANGUAGE);
    kept.keep(&fs, LANGUAGE, vec![game(), dlc()]).unwrap();
    assert!(kept.of(&game().0).is_some());
    kept.begin(&fs, LANGUAGE);
    kept.clear();
    kept.keep(&fs, LANGUAGE, vec![game(), dlc()]).unwrap();
    assert_eq!((kept.of(&game().0), kept.of(&dlc().0)), (None, None));
    let next = Kept::default();
    next.begin(&fs, LANGUAGE);
    assert_eq!(next.of(&dlc().0), None);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn concurrent_restore_waits_for_first_load_and_does_not_clobber_keep() {
    let fs = fresh("concurrent-restore").unwrap();
    let seed = Kept::default();
    seed.begin(&fs, LANGUAGE);
    seed.keep(&fs, LANGUAGE, vec![game(), dlc()]).unwrap();

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/kept-unit/concurrent-restore");
    let (enter_tx, enter_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel();
    let slow = Arc::new(BlockingOpenFs {
        inner: HostFs::new(&root).unwrap(),
        entered: enter_tx,
        release: Mutex::new(Some(go_rx)),
    });
    let kept = Arc::new(Kept::default());
    let first = {
        let (kept, slow) = (kept.clone(), slow.clone());
        std::thread::spawn(move || kept.restore(slow.as_ref(), LANGUAGE))
    };
    enter_rx.recv().unwrap();
    assert!(kept.held.try_locked().is_some());

    let (seen_tx, seen_rx) = mpsc::channel();
    let second = {
        let kept = kept.clone();
        let fast = HostFs::new(&root).unwrap();
        std::thread::spawn(move || {
            kept.begin(&fast, LANGUAGE);
            seen_tx.send(kept.of(&game().0)).ok();
            kept.keep(&fast, LANGUAGE, vec![dlc()]).unwrap();
        })
    };
    assert!(is_silent(&seen_rx));
    go_tx.send(()).unwrap();
    first.join().unwrap();
    let seen = seen_rx.recv().unwrap();
    second.join().unwrap();

    assert_eq!(seen, Some(game().1));
    assert_eq!((kept.of(&game().0), kept.of(&dlc().0)), (None, Some(dlc().1)));
}

#[test]
fn sort_readings_sorts_unsorted_builds_and_keeps_last_duplicate() {
    let (first_build, first_reading) = game();
    let (second_build, second_reading) = dlc();
    let updated = Arc::new(Reading { name: "Updated".into(), ..first_reading.as_ref().clone() });
    let sorted = sort_readings(vec![
        (second_build, second_reading.clone()),
        (first_build, first_reading),
        (first_build, updated.clone()),
    ]);
    assert_eq!(sorted, vec![(first_build, updated), (second_build, second_reading)]);
}
