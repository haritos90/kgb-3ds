//! Links that drop, go on, stop and start again.

use super::*;
use crate::host::Served;
use crate::install::link::fetch::MOST_IDLE_TRIES;
use crate::install::link::part::{self, SAFE_BLOCK_BYTES};
use crate::install::link::record;
use crate::platform::{Media, Rest, Title};
use crate::state::Unfinished;

pub(super) const TAG: &str = "ETag: \"v1\"";
/// Content past one checkpoint, for file-first downloads.
pub(super) const BIG: u64 = 5 << 20;
/// Bytes the first answer sends before it drops.
pub(super) const FIRST_CUT: usize = 300_000;

/// A CIA of `content` bytes, each told apart.
pub(super) fn large_cia(content: u64, seed: u8) -> Vec<u8> {
    let mut bytes = promising(content);
    let total = crate::cia::Header::parse(&bytes).unwrap().total();
    let head = bytes.len();
    bytes.extend((head..usize::try_from(total).unwrap()).map(|at| (at % 251) as u8 ^ seed));
    bytes
}

pub(super) fn served(bytes: &[u8], head: &[&str], cuts: &[usize]) -> Site {
    let head = head.iter().map(|line| (*line).to_string()).collect();
    Site::File(Served { bytes: bytes.to_vec(), head, ranges: true, cuts: cuts.to_vec(), ..Served::default() })
}

pub(super) fn quick(name: &str, space: Option<Space>) -> Rig {
    let rig = rig_with(&format!("resume-{name}"), space);
    rig.installer.set_reconnect_pause(Duration::from_millis(1));
    rig
}

pub(super) fn downloads(rig: &Rig) -> Vec<String> {
    let folder = rig.root.join(dirs::DOWNLOADS.trim_start_matches('/'));
    let names = std::fs::read_dir(folder).map(|list| list.filter_map(std::result::Result::ok).collect::<Vec<_>>());
    let mut names: Vec<String> =
        names.unwrap_or_default().iter().map(|entry| entry.file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

/// Where each ask since the last look started.
pub(super) fn asked_from(rig: &Rig) -> Vec<Option<u64>> {
    rig.system.sites.rests().iter().map(|rest| rest.as_ref().map(|rest| rest.from)).collect()
}

pub(super) fn link(name: &str) -> String {
    format!("{SITE}/dl/{name}")
}

#[test]
fn a_drop_reconnects_and_the_part_goes_on() {
    let rig = quick("drop", None);
    let file = large_cia(BIG, 0);
    rig.serve(&link("app.cia"), served(&file, &[TAG], &[FIRST_CUT]));
    rig.send(&link("app.cia"));
    assert_eq!(rig.failure("app.cia"), None);
    assert_eq!(*rig.system.installed.lock().unwrap(), file);
    let rests = rig.system.sites.rests();
    assert_eq!(rests.len(), 2);
    assert_eq!(rests[1], Some(Rest { from: FIRST_CUT as u64, validator: "\"v1\"".into() }));
    assert_eq!(downloads(&rig), Vec::<String>::new(), "an installed part goes");
}

#[test]
fn a_redirect_carries_the_range_to_where_it_leads() {
    let rig = quick("moved", None);
    let file = large_cia(BIG, 0);
    rig.serve(&link("moved.cia"), Site::Moved(link("app.cia")));
    rig.serve(&link("app.cia"), served(&file, &[TAG], &[FIRST_CUT]));
    rig.send(&link("moved.cia"));
    assert_eq!(rig.failure("moved.cia"), None);
    assert_eq!(*rig.system.installed.lock().unwrap(), file);
    let continued = Some(Rest { from: FIRST_CUT as u64, validator: "\"v1\"".into() });
    assert_eq!(rig.system.sites.rests().last(), Some(&continued));
}

#[test]
fn a_stream_reconnects_while_its_installer_waits() {
    let file = large_cia(BIG, 0);
    // Room for the title, never for a part beside it.
    let free = file.len() as u64 + (1 << 20);
    let rig = quick("stream", Some(Space { free, total: free * 4 }));
    rig.serve(&link("app.cia"), served(&file, &[TAG], &[FIRST_CUT]));
    rig.send(&link("app.cia"));
    assert_eq!(rig.failure("app.cia"), None);
    assert_eq!(*rig.system.installed.lock().unwrap(), file);
    let asked = asked_from(&rig);
    assert_eq!(asked.len(), 2);
    assert!(asked[1].is_some_and(|from| from > 0));
}

#[test]
fn a_stream_that_cannot_go_on_fails_as_it_broke() {
    let file = large_cia(BIG, 0);
    // Room for the title, never for a part beside it.
    let free = file.len() as u64 + (1 << 20);
    let rig = quick("stream-again", Some(Space { free, total: free * 4 }));
    let mut site = Served { bytes: file.clone(), head: vec![TAG.into()], cuts: vec![FIRST_CUT], ..Served::default() };
    site.ranges = false;
    rig.serve(&link("app.cia"), Site::File(site));
    rig.send(&link("app.cia"));
    assert_eq!(rig.failure("app.cia"), Some(Failure::ConnectionClosed));
    assert_eq!(rig.installed(), Vec::<u64>::new());
    assert_eq!(asked_from(&rig), [None, Some(FIRST_CUT as u64)], "a whole answer cannot join a stream");
    rig.serve(&link("plain.cia"), served(&file, &[], &[FIRST_CUT]));
    rig.send(&link("plain.cia"));
    assert_eq!(rig.failure("plain.cia"), Some(Failure::ConnectionClosed), "no validator, no second ask");
    assert_eq!(asked_from(&rig), [None]);
}

#[test]
fn a_broken_stream_tells_that_the_old_version_went() {
    let file = large_cia(BIG, 0);
    // Room for the title, never for a part beside it.
    let free = file.len() as u64 + (1 << 20);
    for is_newer in [false, true] {
        let rig = quick(&format!("stream-lost-{is_newer}"), Some(Space { free, total: free * 4 }));
        let version = if is_newer { u16::MAX } else { 0 };
        rig.system.add_title(Title { id: TITLE, media: Some(Media::Sd), version, ..Title::default() });
        rig.serve(&link("app.cia"), served(&file, &[], &[FIRST_CUT]));
        rig.send(&link("app.cia"));
        assert_eq!(rig.failure("app.cia"), Some(Failure::ConnectionClosed));
        assert_eq!(rig.state.finished_installs().last().map(|install| install.is_old_gone), Some(is_newer));
    }
}

#[test]
fn tries_go_on_only_while_they_gain() {
    let rig = quick("bound", None);
    let file = large_cia(BIG, 0);
    let cuts = [FIRST_CUT, 0, 0, 100_000, 0, 0, 0, 0];
    rig.serve(&link("app.cia"), served(&file, &[TAG], &cuts));
    rig.send(&link("app.cia"));
    assert_eq!(rig.failure("app.cia"), Some(Failure::ConnectionClosed));
    assert_eq!(asked_from(&rig).len(), 4 + MOST_IDLE_TRIES as usize, "a gain counts again from zero");
    let id = part::id_of(&link("app.cia"));
    assert_eq!(downloads(&rig), [format!("{id}.data"), format!("{id}.info")], "a drop keeps");
    let listed = rig.state.unfinished();
    let held = (FIRST_CUT as u64 + 100_000) / SAFE_BLOCK_BYTES * SAFE_BLOCK_BYTES;
    let full = Some(link("app.cia"));
    let name = "app.cia".to_string();
    let (total, size) = (file.len() as u64, FIRST_CUT as u64 + 100_000);
    assert_eq!(listed, [Unfinished { id, link: link("app.cia"), name, held, total, size, full }]);
}

/// Sends `link` to a dropping site; waits for the pause.
pub(super) fn pausing(rig: &Rig, link: &str) -> Arc<Transfer> {
    rig.installer.set_reconnect_pause(Duration::from_secs(30));
    rig.serve(link, served(&large_cia(BIG, 0), &[TAG], &[FIRST_CUT]));
    rig.installer.install_links(link).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let running = rig.state.transfers().into_iter().find(|transfer| transfer.fills_part());
        if let Some(transfer) = running.filter(|transfer| transfer.is_reconnecting()) {
            return transfer;
        }
        assert!(Instant::now() < deadline, "the link never paused");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn cancel_removes_the_part_and_closing_keeps_it() {
    let rig = quick("cancel", None);
    let transfer = pausing(&rig, &link("app.cia"));
    assert!(rig.state.cancel(transfer.id()));
    rig.settle();
    assert_eq!(rig.failure("app.cia"), Some(Failure::Cancelled));
    assert_eq!(downloads(&rig), Vec::<String>::new());
    assert_eq!(rig.state.unfinished(), []);
    pausing(&rig, &link("closing.cia"));
    rig.installer.stop();
    rig.settle();
    assert_eq!(downloads(&rig).len(), 2, "closing keeps the part and its record");
}

/// The same card, as the app's next run finds it.
pub(super) fn restarted(rig: &Rig) -> (Arc<Installer>, Arc<State>, Arc<dyn Fs>) {
    let fs: Arc<dyn Fs> = Arc::new(HostFs::new(&rig.root).unwrap());
    let state = State::new(Settings::default());
    read_unfinished(fs.as_ref(), &state);
    let installer = Installer::start(rig.system.clone(), fs.clone(), state.clone()).unwrap();
    installer.set_reconnect_pause(Duration::from_millis(1));
    (installer, state, fs)
}

pub(super) fn settle(state: &State) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.is_installing() {
        assert!(Instant::now() < deadline, "a link never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A run that ends with `file` kept unfinished at `link`.
pub(super) fn kept(rig: &Rig, link: &str, file: &[u8], head: &[&str]) {
    let idle = vec![0; MOST_IDLE_TRIES as usize];
    rig.serve(link, served(file, head, &[[FIRST_CUT].as_slice(), &idle].concat()));
    rig.send(link);
    assert_eq!(rig.failure(&job_name(link)), Some(Failure::ConnectionClosed));
    rig.system.sites.rests();
}

#[test]
fn after_a_restart_the_same_link_goes_on_by_itself() {
    let rig = quick("restart", None);
    let file = large_cia(BIG, 0);
    kept(&rig, &link("app.cia"), &file, &[TAG]);
    rig.installer.stop();
    let (installer, state, _fs) = restarted(&rig);
    let safe = FIRST_CUT as u64 / SAFE_BLOCK_BYTES * SAFE_BLOCK_BYTES;
    let listed = state.unfinished();
    assert_eq!((listed.len(), listed[0].held, listed[0].full.clone()), (1, safe, Some(link("app.cia"))));
    rig.serve(&link("app.cia"), served(&file, &[TAG], &[]));
    installer.install_links(&link("app.cia")).unwrap();
    settle(&state);
    assert_eq!(*rig.system.installed.lock().unwrap(), file);
    assert_eq!(asked_from(&rig), [Some(safe)]);
    assert_eq!(state.unfinished(), []);
    installer.stop();
}

#[test]
fn resume_asks_with_the_kept_link_and_delete_removes() {
    let rig = quick("resume", None);
    let file = large_cia(BIG, 0);
    let (full, other_full) = (format!("{}?token=abc", link("app.cia")), format!("{}?k=1", link("other.cia")));
    kept(&rig, &other_full, &file, &[TAG]);
    kept(&rig, &full, &file, &[TAG]);
    rig.installer.stop();
    let (installer, state, _fs) = restarted(&rig);
    let (id, other) = (part::id_of(&full), part::id_of(&other_full));
    let listed = state.unfinished();
    let kept_link = |id: &str| listed.iter().find(|kept| kept.id == id).map(|kept| kept.full.clone());
    assert_eq!(kept_link(&id), Some(Some(full.clone())), "the query comes from the kept links");
    assert_eq!(kept_link(&other), Some(None), "a link no longer kept is sent again");
    rig.serve(&full, served(&file, &[TAG], &[]));
    installer.resume_download(&id).unwrap();
    settle(&state);
    assert_eq!(*rig.system.installed.lock().unwrap(), file);
    assert!(installer.delete_download(&other));
    assert_eq!(downloads(&rig), Vec::<String>::new());
    assert_eq!(state.unfinished(), []);
    installer.stop();
}

#[test]
fn a_link_with_a_query_sent_in_another_request_says_send_it_again() {
    let rig = quick("relink", None);
    let sent = format!("{}?k=1", link("app.cia"));
    kept(&rig, &sent, &large_cia(BIG, 0), &[TAG]);
    rig.body(&link("note.cia"), b"nope", None);
    rig.send(&link("note.cia"));
    assert_eq!(rig.state.unfinished()[0].full, Some(sent.clone()), "known while the app runs");
    rig.installer.stop();
    let (installer, state, _fs) = restarted(&rig);
    assert_eq!(state.unfinished()[0].full, None);
    assert!(installer.resume_download(&part::id_of(&sent)).is_err());
    installer.stop();
}

#[test]
fn a_link_without_a_query_resumes_by_itself() {
    let rig = quick("plain-link", None);
    kept(&rig, &link("app.cia"), &large_cia(BIG, 0), &[TAG]);
    rig.body(&link("note.cia"), b"nope", None);
    rig.send(&link("note.cia"));
    assert_eq!(rig.state.unfinished()[0].full, Some(link("app.cia")));
}

#[test]
fn a_changed_file_never_joins_the_old_part() {
    let rig = quick("changed", None);
    let (old, new) = (large_cia(BIG, 0), large_cia(BIG, 0x77));
    kept(&rig, &link("app.cia"), &old, &[TAG]);
    rig.serve(&link("app.cia"), served(&new, &["ETag: \"v2\""], &[]));
    rig.send(&link("app.cia"));
    assert_eq!(*rig.system.installed.lock().unwrap(), new, "a new tag sends the whole file");
    kept(&rig, &link("app.cia"), &old, &[TAG]);
    let mut careless =
        Served { bytes: new.clone(), head: vec!["ETag: \"v2\"".into()], ranges: true, ..Served::default() };
    careless.ignores_if_range = true;
    rig.serve(&link("app.cia"), Site::File(careless));
    rig.send(&link("app.cia"));
    assert_eq!(*rig.system.installed.lock().unwrap(), new, "a rest of another file is dropped");
    let safe = FIRST_CUT as u64 / SAFE_BLOCK_BYTES * SAFE_BLOCK_BYTES;
    assert_eq!(asked_from(&rig), [Some(safe), None]);
}

#[test]
fn a_settled_date_proves_the_file_and_a_weak_tag_does_not() {
    let rig = quick("dates", None);
    let file = large_cia(BIG, 0);
    let stamp = |at: u64| crate::time::http_date(at).to_string();
    let (modified, date) =
        (format!("Last-Modified: {}", stamp(1_764_583_200)), format!("Date: {}", stamp(1_764_583_201)));
    rig.serve(&link("app.cia"), served(&file, &[&modified, &date], &[FIRST_CUT]));
    rig.send(&link("app.cia"));
    assert_eq!(*rig.system.installed.lock().unwrap(), file);
    rig.serve(&link("weak.cia"), served(&file, &["ETag: W/\"v1\""], &[FIRST_CUT]));
    rig.send(&link("weak.cia"));
    assert_eq!(rig.failure("weak.cia"), Some(Failure::ConnectionClosed));
    assert_eq!(downloads(&rig), Vec::<String>::new(), "a part nothing proves goes");
}

#[test]
fn room_for_the_file_and_the_title_decides_file_first() {
    let file = large_cia(BIG, 0);
    let whole = file.len() as u64;
    let card = HostFs::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit")).unwrap();
    let need = start::room_first(whole, crate::undo::file_most(whole, card.cluster()), card.cluster());
    for (name, free, parts) in [("at", need, 2), ("under", need - 1, 0), ("over", need + 1, 2)] {
        let rig = quick(&format!("room-{name}"), Some(Space { free, total: need * 2 }));
        kept(&rig, &link("app.cia"), &file, &[TAG]);
        assert_eq!(downloads(&rig).len(), parts, "{name}");
    }
}

#[test]
fn a_program_goes_on_and_lands_through_its_part() {
    let rig = quick("program", None);
    let bytes = program(400_000);
    rig.serve(&link("My%20App.3dsx"), served(&bytes, &[TAG], &[150_000]));
    rig.send(&link("My%20App.3dsx"));
    assert_eq!(rig.failure("My App.3dsx"), None);
    assert_eq!(std::fs::read(rig.root.join("3ds/My App.3dsx")).unwrap(), bytes);
    assert_eq!(asked_from(&rig), [None, Some(150_000)]);
    assert_eq!(downloads(&rig), Vec::<String>::new());
}

#[test]
fn a_record_naming_another_place_starts_again() {
    let rig = quick("elsewhere", None);
    let (sent, bytes) = (link("My%20App.3dsx"), program(400_000));
    kept(&rig, &sent, &bytes, &[TAG]);
    rig.installer.stop();
    let fs = HostFs::new(&rig.root).unwrap();
    let id = part::id_of(&sent);
    let record = part::read_record(&fs, &id).unwrap();
    let elsewhere = record::Landing::Place("/3ds/Other.3dsx".into());
    part::write_record(&fs, &id, &record::Record { landing: elsewhere, ..record }).unwrap();
    let (installer, state, _fs) = restarted(&rig);
    rig.serve(&sent, served(&bytes, &[TAG], &[]));
    installer.install_links(&sent).unwrap();
    settle(&state);
    assert_eq!(asked_from(&rig), [None], "starts again from zero");
    assert_eq!(std::fs::read(rig.root.join("3ds/My App.3dsx")).unwrap(), bytes);
    assert!(!rig.root.join("3ds/Other.3dsx").exists());
    installer.stop();
}

#[test]
fn a_long_file_name_keeps_short_part_names() {
    let rig = quick("long-name", None);
    let name = format!("{}.cia", "n".repeat(251));
    kept(&rig, &link(&name), &large_cia(BIG, 0), &[TAG]);
    let id = part::id_of(&link(&name));
    assert_eq!(downloads(&rig), [format!("{id}.data"), format!("{id}.info")]);
}
