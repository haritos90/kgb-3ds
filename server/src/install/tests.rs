//! The install queue against a stand-in console.

mod admission;
mod startup;
mod worker;

use super::park::Report;
use super::prefix::cia;
use super::*;
use crate::config::Settings;
use crate::files::tripwire::{Act, Moment, Op, Snag};
use crate::host::{HostFs, HostSystem};
use crate::platform::Titles;
use crate::pump::Sink;
use crate::state::FinishedInstall;
use std::time::{Duration, Instant};

mod homebrew;

#[test]
fn service_cleans_spools_and_keeps_copy_sources() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/install-unit")
        .join(std::process::id().to_string());
    std::fs::create_dir_all(root.join("3ds/kgb/queue")).unwrap();
    // An earlier run's spools, one of a name too long.
    let long = format!("3ds/kgb/queue/0badf00d-part-~{}", "0A".repeat(16));
    for leftover in ["3ds/kgb/queue/leftover", &long] {
        std::fs::write(root.join(leftover), b"old").unwrap();
    }
    let fs = Arc::new(HostFs::new(&root).unwrap());
    let system = Arc::new(HostSystem::default());
    let state = State::new(Settings::default());
    let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while root.join("3ds/kgb/queue/leftover").exists() || root.join(&long).exists() || state.log_len() == 0 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let first = state.with_log_page(Some(0), 1, |mut page| {
        page.lines.next().map(|line| line.text(lang::Language::DEFAULT.locale()))
    });
    assert!(first.unwrap().contains("queue of 2 leftovers"));
    let bytes = cia(0x0004000000000100);
    std::fs::write(root.join("source.cia"), &bytes).unwrap();
    let slot = installer.reserve().unwrap();
    installer
        .enqueue(Queued {
            path: "/source.cia".into(),
            name: "copy.cia".into(),
            size: bytes.len() as u64,
            origin: Origin::Card { deletes_source: false, chosen: None },
            release: None,
            crowd: Crowd::silent(),
            warnings: Warnings::default(),
        })
        .unwrap();
    std::fs::write(root.join("3ds/kgb/queue/spool.cia"), &bytes).unwrap();
    let spool = format!("{QUEUE}/spool.cia");
    installer
        .enqueue(Queued {
            path: spool,
            name: "spool.cia".into(),
            size: bytes.len() as u64,
            origin: Origin::Spool,
            release: None,
            crowd: Crowd::silent(),
            warnings: Warnings::default(),
        })
        .unwrap();
    drop(slot);
    let deadline = Instant::now() + Duration::from_secs(5);
    while state.is_installing() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(state.installs_ok(), 2);
    assert!(root.join("source.cia").exists());
    assert!(!root.join("3ds/kgb/queue/spool.cia").exists());
    assert_eq!(system.titles(false).unwrap()[0].size, bytes.len() as u64);
    let slot = installer.reserve().unwrap();
    installer
        .enqueue(Queued {
            path: "/source.cia".into(),
            name: "cancelled.cia".into(),
            size: bytes.len() as u64,
            origin: Origin::Card { deletes_source: true, chosen: None },
            release: None,
            crowd: Crowd::silent(),
            warnings: Warnings::default(),
        })
        .unwrap();
    assert_eq!(state.cancel_installs(true), 1);
    drop(slot);
    while state.is_installing() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(state.installs_failed(), 1);
    assert!(root.join("source.cia").exists());
    installer.stop();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_streamed_install_is_named_against_the_installed_version() {
    use crate::state::InstallKind;
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit/streamed");
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let fs = Arc::new(HostFs::new(&root).unwrap());
    let state = State::new(Settings::default());
    let installer = Installer::start(Arc::new(HostSystem::default()), fs, state.clone()).unwrap();
    let title = 0x0004_0000_0009_9900;
    for (version, kind) in
        [(0x0410, InstallKind::Install), (0x0420, InstallKind::Update), (0x0400, InstallKind::Downgrade)]
    {
        let mut bytes = cia(title);
        bytes[0x221C..0x221E].copy_from_slice(&u16::to_be_bytes(version));
        installer.install_from(&mut bytes.as_slice(), "image.cia", bytes.len() as u64);
        let install = state.finished_installs().pop().unwrap();
        assert_eq!(install.failure, None);
        assert_eq!(install.versions.kind(), kind, "{version:#x}");
    }
    // Streamed installs need no queue thread; a queued one does.
    assert!(!installer.has_worker.load(Ordering::Acquire));
    let bytes = cia(title);
    std::fs::write(root.join("queued.cia"), &bytes).unwrap();
    installer
        .enqueue(Queued {
            path: "/queued.cia".into(),
            name: "queued.cia".into(),
            size: bytes.len() as u64,
            origin: Origin::Card { deletes_source: false, chosen: None },
            release: None,
            crowd: Crowd::silent(),
            warnings: Warnings::default(),
        })
        .unwrap();
    assert!(installer.has_worker.load(Ordering::Acquire));
    installer.stop();
}

#[test]
fn a_closing_called_off_lets_the_queue_go_on() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit/called-off");
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let fs = Arc::new(HostFs::new(&root).unwrap());
    let state = State::new(Settings::default());
    let installer = Installer::start(Arc::new(HostSystem::default()), fs, state.clone()).unwrap();
    let bytes = cia(0x0004_0000_0009_9A00);
    std::fs::write(root.join("queued.cia"), &bytes).unwrap();
    // A page's refusal wakes the queue; the lights only reopen.
    for (is_woken, installs) in [(true, 1), (false, 2)] {
        let slot = installer.reserve().unwrap();
        installer
            .enqueue(Queued {
                path: "/queued.cia".into(),
                name: "queued.cia".into(),
                size: bytes.len() as u64,
                origin: Origin::Card { deletes_source: false, chosen: None },
                release: None,
                crowd: Crowd::silent(),
                warnings: Warnings::default(),
            })
            .unwrap();
        state.begin_closing();
        drop(slot);
        // The queue thread meets the closing and sleeps.
        std::thread::sleep(Duration::from_millis(100));
        state.reopen();
        if is_woken {
            installer.resume();
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while state.installs_ok() < installs {
            assert!(Instant::now() < deadline, "the queued install never started, woken: {is_woken}");
            std::thread::sleep(Duration::from_millis(5));
        }
        settled(&state);
    }
    installer.stop();
}

/// Waits until no install runs or waits.
fn settled(state: &State) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while state.is_installing() {
        assert!(Instant::now() < deadline, "the install never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_release_on_the_card_installs_only_as_signed() {
    use crate::bytes::hex;
    use crate::signature::tests::{stand_in_key, stand_in_signature};
    use sha2::{Digest, Sha256};
    const OWN: u64 = 0x0004_0000_0009_9B00;
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit/release");
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let mut system = HostSystem::default();
    (system.own, system.replaces) = (Some((OWN, Media::Sd)), true);
    let shared_system = Arc::new(system);
    let state = State::new(Settings::default());
    let fs = Arc::new(HostFs::new(&root).unwrap());
    let installer = Installer::start_trusting(shared_system.clone(), fs, state.clone(), stand_in_key()).unwrap();
    let package = prefix::newest(cia(OWN));
    std::fs::write(root.join("update.cia"), &package).unwrap();
    let signed = |bytes: &[u8]| {
        let line = format!("0.40.0\t{}", hex(&Sha256::digest(bytes)));
        let signature = stand_in_signature(format!("{line}\n").as_bytes());
        (line, signature)
    };
    let failure = |result: Result<()>| result.err().map(|fault| fault.failure);
    let last = || state.finished_installs().pop().and_then(|install| install.failure).map(|fault| fault.failure);
    let (line, signature) = signed(&package);
    let refused = installer.install_release("/update.cia", "update.cia", &line, &[0; 64]);
    assert_eq!(failure(refused), Some(Failure::ReleaseSignatureWrong));
    // Signed for other bytes: fails at its end, file kept.
    let (other, other_signature) = signed(b"other");
    installer.install_release("/update.cia", "update.cia", &other, &other_signature).unwrap();
    settled(&state);
    assert_eq!(last(), Some(Failure::ReleaseMismatch));
    assert!(root.join("update.cia").exists() && shared_system.titles(false).unwrap().is_empty());
    installer.install_release("/update.cia", "update.cia", &line, &signature).unwrap();
    settled(&state);
    assert_eq!(last(), None);
    assert!(!root.join("update.cia").exists() && *shared_system.installed.lock().unwrap() == package);
    // Another title is no release of this app.
    std::fs::write(root.join("other.cia"), cia(0x0004_0000_0009_9C00)).unwrap();
    let (line, signature) = signed(&cia(0x0004_0000_0009_9C00));
    let refused = installer.install_release("/other.cia", "other.cia", &line, &signature);
    assert_eq!(failure(refused), Some(Failure::ReleaseMismatch));
    installer.stop();
}

fn installer_in(name: &str) -> io::Result<(Arc<Installer>, Arc<State>, Arc<HostFs>)> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root)?;
    let fs = Arc::new(HostFs::new(&root)?);
    let state = State::new(Settings::default());
    let installer = Installer::start(Arc::new(HostSystem::default()), fs.clone(), state.clone())?;
    Ok((installer, state, fs))
}

fn paused(state: &Arc<State>, name: &str) -> Live {
    let active = state.begin_install(None, name, 10, Versions::default());
    active.transfer.add(4);
    Live {
        name: name.into(),
        total: 10,
        title: 1,
        media: Media::Sd,
        active,
        check: None,
        seed: None,
        save: SaveGuard::none(),
    }
}

#[test]
fn the_slot_has_one_holder_and_frees_when_it_goes() {
    let (installer, _state, _fs) = installer_in("slot-holder").unwrap();
    assert!(installer.is_idle());
    let slot = installer.reserve().unwrap();
    assert!(!installer.is_idle() && installer.reserve().is_none());
    drop(slot);
    assert!(installer.is_idle() && installer.reserve().is_some());
}

#[test]
fn the_slot_is_free_after_a_panic() {
    let (installer, _state, _fs) = installer_in("slot-panic").unwrap();
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _slot = installer.reserve().unwrap();
        panic!("an install dies");
    }));
    assert!(panicked.is_err() && installer.is_idle());
}

#[test]
fn the_slot_is_free_after_a_failed_streamed_install() {
    let (installer, state, _fs) = installer_in("slot-failed").unwrap();
    installer.install_from(&mut b"not a package".as_slice(), "bad.cia", 13);
    let install = state.finished_installs().pop().unwrap();
    assert!(install.failure.is_some() && installer.is_idle());
    assert!(installer.reserve().is_some());
}

#[test]
fn the_slot_is_free_after_a_cancelled_streamed_install() {
    let (installer, state, _fs) = installer_in("slot-cancelled").unwrap();
    state.begin_closing();
    installer.install_from(&mut cia(0x0004_0000_0009_9B00).as_slice(), "a.cia", 1);
    let install = state.finished_installs().pop().unwrap();
    assert!(install.failure.is_some_and(|fault| fault.is_cancelled()));
    state.reopen();
    assert!(installer.is_idle() && installer.reserve().is_some());
}

#[test]
fn a_paused_install_keeps_the_slot_until_resumed_or_dropped() {
    let (installer, state, fs) = installer_in("slot-parked").unwrap();
    let slot = installer.reserve().unwrap();
    installer.park(slot, paused(&state, "p.cia"), Sink::File(fs.create("/p.part", None).unwrap()), None);
    assert!(!installer.is_idle() && installer.reserve().is_none());
    assert_eq!(installer.parked_bytes("p.cia"), Some(4));
    assert!(installer.unpark("other.cia", 4, 10).unwrap().is_none());
    assert!(installer.unpark("p.cia", 3, 10).is_err());
    let back = installer.unpark("p.cia", 4, 10).unwrap().unwrap();
    assert!(installer.parked_bytes("p.cia").is_none() && installer.reserve().is_none());
    drop(back);
    assert!(installer.is_idle());
    let slot = installer.reserve().unwrap();
    installer.park(slot, paused(&state, "q.cia"), Sink::File(fs.create("/q.part", None).unwrap()), None);
    installer.discard("q.cia", Report::Quiet);
    assert!(installer.is_idle());
    installer.stop();
}

#[test]
fn an_install_the_list_is_slow_to_show_ends_as_a_warning_and_a_good_one_does_not() {
    use crate::state::Outcome;
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit/stale");
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let fs = Arc::new(HostFs::new(&root).unwrap());
    let bytes = cia(0x0004_0000_0009_9D00);
    std::fs::write(root.join("queued.cia"), &bytes).unwrap();
    let ends = |state: &State| -> Vec<(Option<Failure>, Option<Failure>, Outcome)> {
        let kinds = |fault: Option<Fault>| fault.map(|fault| fault.failure);
        let end = |install: FinishedInstall| {
            (kinds(install.failure.clone()), kinds(install.warning.clone()), install.outcome())
        };
        state.finished_installs().into_iter().map(end).collect()
    };
    let slow = HostSystem::default().slow();
    let state = State::new(Settings::default());
    let limit = Duration::from_millis(20);
    let installer = Installer::start_waiting(Arc::new(slow), fs.clone(), state.clone(), RELEASE_KEY, limit);
    installer.install_from(&mut bytes.as_slice(), "Streamed.cia", bytes.len() as u64);
    let source = Origin::Card { deletes_source: false, chosen: None };
    installer
        .enqueue(Queued {
            path: "/queued.cia".into(),
            name: "Queued.cia".into(),
            size: bytes.len() as u64,
            origin: source,
            release: None,
            crowd: Crowd::silent(),
            warnings: Warnings::default(),
        })
        .unwrap();
    settled(&state);
    let stale = (None, Some(Failure::ListStale), Outcome::Warning);
    assert_eq!(ends(&state), [stale, stale]);
    assert_eq!((state.installs_ok(), state.installs_failed()), (2, 0), "the install itself went through");
    let line = state
        .with_log_since(0, |fresh| fresh.lines.map(|line| line.text(lang::Language::DEFAULT.locale())).next_back());
    assert!(
        line.is_some_and(|line| line.starts_with("INSTALL Queued.cia") && line.ends_with(": list may be out of date"))
    );
    installer.stop();
    let (installer, state, _fs) = installer_in("not-stale").unwrap();
    installer.install_from(&mut bytes.as_slice(), "Streamed.cia", bytes.len() as u64);
    assert_eq!(ends(&state), [(None, None, Outcome::Success)]);
    installer.stop();
}

#[test]
fn a_hold_waits_for_installs_and_installs_wait_for_it() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit/hold");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let fs = Arc::new(HostFs::new(&root).unwrap());
    let installer = Installer::start(Arc::new(HostSystem::default()), fs, State::new(Settings::default())).unwrap();
    let slot = installer.reserve().unwrap();
    assert!(installer.hold().is_none());
    drop(slot);
    let held = installer.hold().unwrap();
    assert!(installer.reserve().is_none() && !installer.is_idle());
    drop(held);
    assert!(installer.reserve().is_some());
    installer.stop();
}

#[test]
fn a_homebrew_copy_that_fails_keeps_the_older_one() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit/homebrew-over");
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("apps")).unwrap();
    std::fs::create_dir_all(root.join("3ds")).unwrap();
    std::fs::write(root.join("apps/tool.3dsx"), b"new build").unwrap();
    std::fs::write(root.join("3ds/tool.3dsx"), b"old build").unwrap();
    let state = State::new(Settings::default());
    let emptied: Moment = Box::new(|op| (op == Op::Open("/apps/tool.3dsx")).then_some(Act::Empty));
    let fs = Arc::new(Snag { inner: HostFs::new(&root).unwrap(), state: state.clone(), at: emptied });
    let installer = Installer::start(Arc::new(HostSystem::default()), fs, state).unwrap();
    assert!(installer.place_homebrew("/apps/tool.3dsx").is_err());
    let files =
        std::fs::read_dir(root.join("3ds")).unwrap().map(io::Result::unwrap).filter(|entry| entry.path().is_file());
    let left: Vec<_> = files.map(|entry| entry.file_name()).collect();
    assert_eq!(left, ["tool.3dsx"]);
    assert_eq!(std::fs::read(root.join("3ds/tool.3dsx")).unwrap(), b"old build");
    installer.stop();
}

#[test]
fn expiring_parked_install_never_wipes_a_newer_lease() {
    use std::net::{IpAddr, Ipv4Addr};

    use super::park::{Parked, Report};
    use crate::pump::Sink;
    use crate::state::{UploadAsk, Versions, install_claim_key};

    let peer_a = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));
    let peer_b = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 21));
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit/park-expire-lease");
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let state = State::new(Settings::default());
    let fs = Arc::new(HostFs::new(&root).unwrap());
    let installer = Installer::start(Arc::new(HostSystem::default()), fs.clone(), state.clone()).unwrap();
    let key = install_claim_key("Game.cia");

    // Sender A's parked install held an earlier lease, then expired.
    let first = state
        .claim_upload(&key, None, UploadAsk::Start { peer: peer_a, token: Some("tok-a"), is_ranged: true }, String::new)
        .unwrap();
    let lease_a = first.claim.hold_part(100_000, peer_a, first.tag.clone().unwrap(), None);
    drop(first);
    state.release_part_lease(&key, lease_a);

    // Sender B starts a new spooled install.
    let second = state
        .claim_upload(&key, None, UploadAsk::Start { peer: peer_b, token: Some("tok-b"), is_ranged: true }, String::new)
        .unwrap();
    second.claim.hold_part(100_000, peer_b, second.tag.clone().unwrap(), Some("/3ds/kgb/queue/spool-Game.cia".into()));
    drop(second);

    // Expiring Sender A's handle keeps Sender B's lease.
    let active = state.begin_install(Some(peer_a), "Game.cia", 100_000, Versions::default());
    let sink = Sink::File(fs.create("/scratch.tmp", None).unwrap());
    let live = Live {
        name: "Game.cia".into(),
        total: 100_000,
        title: 0,
        media: Media::Sd,
        active,
        check: None,
        seed: None,
        save: SaveGuard::none(),
    };
    let parked = Parked { live, sink, until: Instant::now(), lease: Some(lease_a) };
    installer.expire(parked, Report::Quiet);

    let resume_b = UploadAsk::Resume { peer: peer_b, total: 100_000, token: Some("tok-b") };
    assert!(state.claim_upload(&key, None, resume_b, String::new).is_ok());
    installer.stop();
}
