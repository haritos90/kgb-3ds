//! Which stop keeps a part, and resume checks.

use super::resume::{BIG, FIRST_CUT, TAG, asked_from, downloads, kept, large_cia, link, pausing, quick, served};
use super::*;
use crate::host::Served;
use crate::install::link::fetch::MOST_IDLE_TRIES;
use crate::install::link::part::{self, SAFE_BLOCK_BYTES};
use crate::install::saves::Left;
use crate::platform::{Media, Title};

/// First drop offset, cut back to a safe block.
const SAFE: u64 = FIRST_CUT as u64 / SAFE_BLOCK_BYTES * SAFE_BLOCK_BYTES;

fn wait_for(rig: &Rig, what: &str, found: impl Fn(&Transfer) -> bool) -> Arc<Transfer> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(transfer) = rig.state.transfers().into_iter().find(|transfer| found(transfer)) {
            return transfer;
        }
        assert!(Instant::now() < deadline, "{what} never showed");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Holds the install queue with a paused program until `go`.
fn held_queue(rig: &Rig) -> Arc<AtomicBool> {
    let go = Arc::new(AtomicBool::new(false));
    let held = link("held.3dsx");
    rig.serve(&held, Site::Paused { bytes: program(64 * 1024), at: 0x1000, go: go.clone() });
    rig.installer.enqueue_links(&[&held]).unwrap();
    wait_for(rig, "the held link", |transfer| transfer.job().kind == Kind::Install);
    go
}

/// Rig on `system` over the card at `root`.
fn rig_at(root: PathBuf, mut system: HostSystem, settings: &Settings) -> Rig {
    let fs: Arc<dyn Fs> = Arc::new(HostFs::new(&root).unwrap());
    system.info.ip = OWN.into();
    let system = Arc::new(system);
    let state = State::new(*settings);
    let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
    installer.set_reconnect_pause(Duration::from_millis(1));
    Rig { installer, system, state, root, fs }
}

#[test]
fn cancelling_a_queued_resume_keeps_the_part_and_its_row() {
    let rig = quick("keeps-queued", None);
    let url = link("app.cia");
    kept(&rig, &url, &large_cia(BIG, 0), &[TAG]);
    let id = part::id_of(&url);
    let data = rig.root.join(part::data_path(&id).trim_start_matches('/'));
    let before = std::fs::read(&data).unwrap();
    assert_eq!(before.len(), FIRST_CUT);
    let go = held_queue(&rig);
    rig.installer.resume_download(&id).unwrap();
    let queued = wait_for(&rig, "the queued resume", |transfer| transfer.job().kind == Kind::Queued);
    assert!(rig.state.cancel(queued.id()));
    go.store(true, Ordering::Release);
    rig.settle();
    assert_eq!(downloads(&rig).len(), 2);
    assert_eq!(std::fs::read(&data).unwrap(), before, "part bytes untouched");
    assert!(asked_from(&rig).iter().all(Option::is_none), "the cancelled resume asked for nothing");
    assert_eq!(rig.state.unfinished().len(), 1, "its row is back");
}

#[test]
fn a_link_waiting_holds_its_row_from_resume_and_delete() {
    let rig = quick("keeps-waiting", None);
    let file = large_cia(BIG, 0);
    kept(&rig, &link("app.cia"), &file, &[TAG]);
    let id = part::id_of(&link("app.cia"));
    let go = held_queue(&rig);
    rig.installer.enqueue_links(&[&link("app.cia")]).unwrap();
    assert!(rig.installer.is_link_busy(&id));
    rig.installer.resume_download(&id).unwrap();
    assert!(!rig.installer.delete_download(&id), "the waiting job owns it");
    let queued = rig.state.transfers().iter().filter(|transfer| transfer.job().kind == Kind::Queued).count();
    assert_eq!(queued, 1, "nothing new waits");
    rig.serve(&link("app.cia"), served(&file, &[TAG], &[]));
    go.store(true, Ordering::Release);
    rig.settle();
    assert_eq!(*rig.system.installed.lock().unwrap(), file);
    assert_eq!(asked_from(&rig), [None, Some(SAFE)]);
}

#[test]
fn only_its_own_cancel_removes_a_running_download() {
    for name in ["all", "update"] {
        let rig = quick(&format!("keeps-cancel-{name}"), None);
        pausing(&rig, &link("app.cia"));
        let cancelled = if name == "all" { rig.state.cancel_all() } else { rig.state.cancel_installs(false) };
        assert_eq!(cancelled, 1, "{name}");
        rig.settle();
        assert_eq!(rig.failure("app.cia"), Some(Failure::Cancelled), "{name}");
        assert_eq!(downloads(&rig).len(), 2, "{name} keeps the part");
        assert_eq!(rig.state.unfinished().len(), 1, "{name} lists it");
    }
}

#[test]
fn tries_that_only_regain_lost_bytes_still_end() {
    let rig = quick("keeps-spin", None);
    // Unprovable rests; every whole answer drops at one byte.
    let cuts: Vec<usize> = (0..20).flat_map(|_| [FIRST_CUT, 0]).collect();
    rig.serve(&link("app.cia"), served(&large_cia(BIG, 0), &[TAG, "Content-Range: bytes 0-0/1"], &cuts));
    rig.send(&link("app.cia"));
    let asked = asked_from(&rig);
    assert!(asked.len() <= 1 + 2 * MOST_IDLE_TRIES as usize, "{} asks: {asked:?}", asked.len());
}

#[test]
fn pauses_double_while_tries_gain_nothing() {
    let rig = rig_with("keeps-pauses", None);
    let pause = Duration::from_millis(150);
    rig.installer.set_reconnect_pause(pause);
    let started = Instant::now();
    kept(&rig, &link("app.cia"), &large_cia(BIG, 0), &[TAG]);
    // Pauses after the gain: 1 + 2 + 4.
    assert!(started.elapsed() >= pause * 7, "{:?}", started.elapsed());
}

#[test]
fn a_busy_answer_to_a_resume_is_tried_again() {
    let rig = quick("keeps-busy", None);
    let file = large_cia(BIG, 0);
    kept(&rig, &link("app.cia"), &file, &[TAG]);
    let site = Served { bytes: file.clone(), head: vec![TAG.into()], ranges: true, busy: 1, ..Served::default() };
    rig.serve(&link("app.cia"), Site::File(site));
    rig.send(&link("app.cia"));
    assert_eq!(*rig.system.installed.lock().unwrap(), file);
    assert_eq!(asked_from(&rig), [Some(SAFE), Some(SAFE)]);
}

#[test]
fn a_resumed_part_is_checked_before_its_rest_and_kept_after_a_passing_refusal() {
    let fine = quick("keeps-battery", None);
    kept(&fine, &link("app.cia"), &large_cia(BIG, 0), &[TAG]);
    fine.installer.stop();
    // Same card on next run, battery now low.
    let mut system = HostSystem::default();
    (system.info.battery, system.info.is_charging) = (Some(3), false);
    let rig = rig_at(fine.root.clone(), system, &Settings::default());
    rig.serve(&link("app.cia"), served(&large_cia(BIG, 0), &[TAG], &[]));
    rig.send(&link("app.cia"));
    assert_eq!(rig.failure("app.cia"), Some(Failure::BatteryCritical));
    assert_eq!(asked_from(&rig), [], "refused before its rest is asked");
    assert_eq!(downloads(&rig).len(), 2, "the part stays for later");
}

#[test]
fn a_kept_part_of_the_version_installed_is_refused_and_removed() {
    let fine = quick("keeps-same-version", None);
    kept(&fine, &link("app.cia"), &large_cia(BIG, 0), &[TAG]);
    fine.installer.stop();
    // Same card on next run, package now matches running app.
    let mut system = HostSystem::default();
    (system.own, system.replaces) = (Some((TITLE, Media::Sd)), true);
    let rig = rig_at(fine.root.clone(), system, &Settings::default());
    rig.system.add_title(Title { id: TITLE, media: Some(Media::Sd), version: 0x0410, ..Title::default() });
    rig.serve(&link("app.cia"), served(&large_cia(BIG, 0), &[TAG], &[]));
    rig.send(&link("app.cia"));
    assert_eq!(rig.failure("app.cia"), Some(Failure::SameVersion));
    assert_eq!(asked_from(&rig), []);
    assert_eq!(downloads(&rig), Vec::<String>::new());
}

#[test]
fn a_lost_write_keeps_a_recorded_part() {
    let rig = quick("keeps-lost", None);
    let shown = link("app.cia");
    kept(&rig, &shown, &large_cia(BIG, 0), &[TAG]);
    let id = part::id_of(&shown);
    let active = rig.state.begin_resumed("app.cia", BIG, SAFE);
    let way = going::Way::Part { id: id.clone(), landing: record::Landing::Install, _claim: None };
    let going = going::Going {
        way,
        sink: pump::Sink::Lost,
        tally: part::Tally::starting_at(SAFE),
        length: Some(BIG),
        validator: Some(proof::Validator::Tag("\"v1\"".into())),
        hop: Some([3; 32]),
        seed: None,
        pending: None,
    };
    rig.installer.end_short(Box::new(going), &active.transfer, "app.cia", &mut Left::default());
    assert_eq!(downloads(&rig), [format!("{id}.data"), format!("{id}.info")]);
}

#[test]
fn resume_unlists_before_waking_worker_and_keeps_row_on_fast_refusal() {
    let fine = quick("keeps-fast-refusal", None);
    let url = link("app.cia");
    kept(&fine, &url, &large_cia(BIG, 0), &[TAG]);
    fine.installer.stop();
    let id = part::id_of(&url);
    let mut system = HostSystem::default();
    (system.info.battery, system.info.is_charging) = (Some(3), false);
    let rig = rig_at(fine.root.clone(), system, &Settings::default());
    read_unfinished(rig.installer.fs.as_ref(), &rig.state);
    let saw_listed = Arc::new(AtomicBool::new(false));
    let (flag, state) = (saw_listed.clone(), rig.state.clone());
    *rig.system.on_spawn.lock().unwrap() = Some(Box::new(move |_| {
        flag.store(!state.unfinished().is_empty(), Ordering::Release);
    }));
    rig.installer.resume_download(&id).unwrap();
    rig.settle();
    assert!(!saw_listed.load(Ordering::Acquire), "row must leave before worker wakes");
    assert_eq!(rig.failure("app.cia"), Some(Failure::BatteryCritical));
    assert_eq!(rig.state.unfinished().len(), 1, "fast refusal keeps row");
    for _ in 0..10 {
        rig.installer.resume_download(&id).unwrap();
        rig.settle();
        assert_eq!(rig.state.unfinished().len(), 1);
    }
    // A failed enqueue restores the unfinished row.
    rig.installer.stop();
    assert!(rig.installer.resume_download(&id).is_err());
    assert_eq!(rig.state.unfinished().len(), 1);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn concurrent_resumes_enqueue_one_job_at_most() {
    let rig = quick("keeps-concurrent", None);
    let url = link("app.cia");
    let file = large_cia(BIG, 0);
    kept(&rig, &url, &file, &[TAG]);
    let id = part::id_of(&url);
    let go = held_queue(&rig);
    let barrier = Arc::new(std::sync::Barrier::new(4));
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let (installer, barrier, id) = (rig.installer.clone(), barrier.clone(), id.clone());
            std::thread::spawn(move || {
                barrier.wait();
                installer.resume_download(&id)
            })
        })
        .collect();
    for handle in threads {
        assert!(handle.join().unwrap().is_ok());
    }
    let queued = rig.state.transfers().iter().filter(|row| row.job().kind == Kind::Queued).count();
    assert_eq!(queued, 1, "concurrent resume must not duplicate");
    rig.serve(&url, served(&file, &[TAG], &[]));
    go.store(true, Ordering::Release);
    rig.settle();
    assert_eq!(*rig.system.installed.lock().unwrap(), file);
}

/// A DSiWare CIA (installed to NAND) of `content` bytes.
fn large_nand_cia(content: u64) -> Vec<u8> {
    let mut bytes = cia(0x0004_8004_00AB_C000);
    bytes[CONTENT_SIZE_AT..CONTENT_SIZE_AT + 8].copy_from_slice(&content.to_le_bytes());
    let total = crate::cia::Header::parse(&bytes).unwrap().total();
    bytes.resize(usize::try_from(total).unwrap(), 0x5A);
    bytes
}

#[test]
fn resuming_a_query_link_after_last_links_changed_keeps_its_full_link() {
    let rig = quick("keeps-query-full", None);
    let sent = format!("{}?token=secret", link("app.cia"));
    kept(&rig, &sent, &large_cia(BIG, 0), &[TAG]);
    rig.body(&link("other.cia"), b"nope", None);
    rig.send(&link("other.cia"));
    assert_eq!(rig.state.unfinished()[0].full, Some(sent.clone()));
    // Refuse resume with HTML; the relisted row must keep full.
    let page = b"<!DOCTYPE html><title>Sign in</title>".to_vec();
    rig.serve(&sent, Site::File(Served { bytes: page, ..Served::default() }));
    rig.installer.resume_download(&part::id_of(&sent)).unwrap();
    rig.settle();
    assert_eq!(rig.failure("app.cia"), Some(Failure::UnsupportedPackage));
    assert_eq!(rig.state.unfinished()[0].full, Some(sent));
}

#[test]
fn resuming_a_nand_cia_refuses_when_sd_lacks_room_for_coming_bytes() {
    let file = large_nand_cia(BIG);
    let url = link("dsiware.cia");
    let mut system = HostSystem::default();
    system.info.twl = Some(Space { free: 32 << 20, total: 64 << 20 });
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit/keeps-nand-sd");
    std::fs::remove_dir_all(&root).ok();
    let fine = rig_at(root.clone(), system, &Settings::default());
    kept(&fine, &url, &file, &[TAG]);
    fine.installer.stop();
    // Next run: NAND has room, SD lacks coming bytes.
    let mut system = HostSystem::default();
    system.info.ip = OWN.into();
    system.info.twl = Some(Space { free: 32 << 20, total: 64 << 20 });
    let fs: Arc<dyn Fs> = Arc::new(HostFs::new(&root).unwrap().with_space(Space { free: 1 << 20, total: 1 << 30 }));
    let system = Arc::new(system);
    let state = State::new(Settings::default());
    let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
    installer.set_reconnect_pause(Duration::from_millis(1));
    let rig = Rig { installer, system, state, root, fs };
    rig.serve(&url, served(&file, &[TAG], &[]));
    rig.send(&url);
    assert_eq!(rig.failure("dsiware.cia"), Some(Failure::SdFull));
    assert_eq!(asked_from(&rig), []);
    assert_eq!(downloads(&rig).len(), 2);
}

#[test]
fn an_own_package_link_is_refused_even_with_debug_on() {
    let file = large_cia(BIG, 0);
    let url = link("app.cia");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit/keeps-vouch-start");
    std::fs::remove_dir_all(&root).ok();
    let mut system = HostSystem::default();
    (system.own, system.replaces) = (Some((TITLE, Media::Sd)), true);
    let rig = rig_at(root, system, &Settings { is_debug: true, ..Settings::default() });
    rig.serve(&url, served(&file, &[TAG], &[]));
    rig.send(&url);
    assert_eq!(rig.failure("app.cia"), Some(Failure::UnsignedRelease));
    assert!(rig.installed().is_empty());
    assert_eq!(downloads(&rig), Vec::<String>::new());
    // A kept part is refused in check_kept with debug on.
    let fine = quick("keeps-vouch-resume", None);
    kept(&fine, &url, &file, &[TAG]);
    fine.installer.stop();
    let mut system = HostSystem::default();
    (system.own, system.replaces) = (Some((TITLE, Media::Sd)), true);
    let rig = rig_at(fine.root.clone(), system, &Settings { is_debug: true, ..Settings::default() });
    rig.serve(&url, served(&file, &[TAG], &[]));
    rig.send(&url);
    assert_eq!(rig.failure("app.cia"), Some(Failure::UnsignedRelease));
    assert_eq!(asked_from(&rig), []);
    assert_eq!(downloads(&rig), Vec::<String>::new());
    // A whole part is refused in install_part with debug on.
    let mut active = rig.state.begin_resumed("app.cia", file.len() as u64, file.len() as u64);
    let result = complete_whole(&rig, &url, &file, &mut active);
    assert_eq!(result.err().map(|fault| fault.failure), Some(Failure::UnsignedRelease));
    assert!(rig.installed().is_empty());
    assert_eq!(downloads(&rig), Vec::<String>::new());
}

/// Plants a whole part and runs `complete` with `active`.
fn complete_whole(
    rig: &Rig,
    url: &str,
    file: &[u8],
    active: &mut crate::state::Active,
) -> Result<crate::install::Installed> {
    let fs = rig.installer.fs.as_ref();
    crate::card::ensure_dirs(fs, dirs::DOWNLOADS).unwrap();
    let id = part::id_of(url);
    let whole = file.len() as u64;
    let mut writer = fs.create(&part::data_path(&id), None).unwrap();
    writer.write(file).unwrap();
    writer.finish().unwrap();
    let rec = record::Record {
        link: url.into(),
        landing: record::Landing::Install,
        length: whole,
        validator: Some(proof::Validator::Tag("\"v1\"".into())),
        flushed: whole,
        hop: Some([3; 32]),
        is_whole_link: true,
    };
    part::write_record(fs, &id, &rec).unwrap();
    let handle = fs.append(&part::data_path(&id), None).unwrap();
    let going = going::Going::part(rig.installer.fs.clone(), handle, &id, record::Landing::Install, None, Some(rec));
    let at = fetch::Try { link: url, shown: url, name: "app.cia", id: &id };
    rig.installer.complete(going, &at, active, &mut Left::default())
}

#[test]
fn complete_keeps_part_on_cancel_all_or_closing_and_removes_on_cancel_alone() {
    let file = large_cia(BIG, 0);
    let url = link("app.cia");
    for (name, alone, closing, kept_files) in
        [("alone", true, false, 0), ("all", false, false, 2), ("closing", true, true, 2)]
    {
        let rig = quick(&format!("keeps-complete-{name}"), None);
        let mut active = rig.state.begin_resumed("app.cia", file.len() as u64, file.len() as u64);
        if alone {
            active.transfer.cancel_alone();
        } else {
            active.transfer.cancel();
        }
        if closing {
            rig.installer.stop();
        }
        let result = complete_whole(&rig, &url, &file, &mut active);
        assert_eq!(result.err().map(|fault| fault.failure), Some(Failure::Cancelled), "{name}");
        assert_eq!(downloads(&rig).len(), kept_files, "{name}");
    }
}

#[test]
fn nand_full_keeps_whole_part_on_complete_and_resume() {
    let file = large_nand_cia(BIG);
    let url = link("dsiware.cia");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit/keeps-nand-full");
    std::fs::remove_dir_all(&root).ok();
    let mut system = HostSystem::default();
    system.info.twl = Some(Space { free: 0, total: 64 << 20 });
    let rig = rig_at(root, system, &Settings::default());
    let mut active = rig.state.begin_resumed("dsiware.cia", file.len() as u64, file.len() as u64);
    let result = complete_whole(&rig, &url, &file, &mut active);
    assert_eq!(result.err().map(|fault| fault.failure), Some(Failure::NandFull));
    assert_eq!(downloads(&rig).len(), 2, "complete keeps whole part on nand full");
    drop(active);
    rig.serve(&url, served(&file, &[TAG], &[]));
    rig.send(&url);
    assert_eq!(rig.failure("dsiware.cia"), Some(Failure::NandFull));
    assert_eq!(asked_from(&rig), []);
    assert_eq!(downloads(&rig).len(), 2, "resume keeps whole part on nand full");
}
