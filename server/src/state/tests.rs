//! The log, the transfer list and the finished list.

use std::time::{Duration, Instant};

use lang::Language;

use super::sessions::filled;
use super::*;
use crate::config::{Check, Pin};
use crate::failure::{Failure, Fault};
use crate::message::Kind as MessageKind;
use crate::period::PIN_TURN;
use crate::version::Version;

fn english(line: &Line) -> String {
    line.text(Language::DEFAULT.locale())
}

fn named(kind: Kind, name: &str) -> Job {
    Job::new(kind, Subject::Name(name.into()))
}

fn at(kind: Kind, path: &str) -> Job {
    Job::new(kind, Subject::Path(path.into()))
}

/// The English text of every line after `seq`.
fn texts_since(state: &State, seq: u64) -> Vec<String> {
    state.with_log_since(seq, |fresh| fresh.lines.map(english).collect())
}

#[test]
fn log_window() {
    let state = State::new(Settings::default());
    let n = LOG_LINES as u64 + 36;
    for i in 0..n {
        state.log(Note::device_connected(&format!("line {i}")));
    }
    let last = |text: &str| text.replace("Device ", "").replace(" connected", "");
    let all = texts_since(&state, 0);
    assert_eq!(state.with_log_since(0, |fresh| fresh.seq), n);
    assert_eq!((all.len(), state.log_len()), (LOG_LINES, LOG_LINES));
    assert_eq!(last(&all[LOG_LINES - 1]), format!("line {}", n - 1));
    assert_eq!(texts_since(&state, n - 2).len(), 2);
    assert!(texts_since(&state, n).is_empty());
    let page = |first, rows| {
        state.with_log_page(first, rows, |page| (page.lines.map(english).collect::<Vec<_>>(), page.first))
    };
    let (newest, first) = page(None, 14);
    assert_eq!((newest.len(), first), (14, LOG_LINES - 14));
    assert_eq!(last(&newest[13]), format!("line {}", n - 1));
    let (lines, first) = page(Some(3), 14);
    assert!(first == 3 && last(&lines[0]) == "line 39");
    assert_eq!(page(Some(9999), 14).1, LOG_LINES - 14);
    let empty = State::new(Settings::default());
    assert_eq!(empty.with_log_page(None, 14, |page| (page.lines.len(), page.first, page.total)), (0, 0, 0));
}

#[test]
fn lines_keep_their_message_kind_and_order() {
    let state = State::new(Settings::default());
    state.log(Note::listening(80));
    state.log(Note::file_uploaded("/a", Figures { bytes: 1024, rate: None, busy: None }));
    state.log(Note::wifi_lost("Home"));
    state.log_err::<()>(Err(Failure::StorageFull.io(io::ErrorKind::StorageFull)), |cause| {
        Note::list_failed("/b", cause)
    });
    let seen: Vec<_> = state.with_log_since(0, |fresh| fresh.lines.map(|line| (line.kind(), english(line))).collect());
    assert_eq!(
        seen,
        [
            (MessageKind::Info, "LISTEN on port 80".to_string()),
            (MessageKind::Success, "PUT /a 1.0K".to_string()),
            (MessageKind::Warning, "WIFI Home lost".to_string()),
            (MessageKind::Error, "LIST /b: not enough space".to_string()),
        ]
    );
    assert!(state.with_log_since(0, |mut fresh| fresh.lines.all(|line| line.time().len() == 8)));
    let middle: Vec<_> = state.with_log_page(Some(1), 2, |page| page.lines.map(Line::kind).collect());
    assert_eq!(middle, [MessageKind::Success, MessageKind::Warning]);
}

/// Home at `home`, the log screen at `screen`, debug `debug`.
fn levels(home_log: Level, system_log: Option<Level>, debug: bool) -> Settings {
    Settings { is_debug: debug, home_log, system_log, ..Settings::default() }
}

/// One line of each level: key, normal, verbose.
fn log_each_level(state: &State) {
    state.log(Note::listening(80));
    state.log(Note::device_connected("a"));
    state.log(Note::device_name_asked("a", 1));
}

#[test]
fn a_line_is_kept_only_while_a_view_shows_its_level() {
    let (key, normal, verbose) = (Level::Key, Level::Normal, Level::Verbose);
    let kept = |settings: Settings| {
        let state = State::new(settings);
        log_each_level(&state);
        (state.wants_verbose(), state.with_log_since(0, |fresh| fresh.lines.map(Line::level).collect::<Vec<_>>()))
    };
    assert_eq!(kept(Settings::default()), (false, vec![key, normal]));
    assert_eq!(kept(levels(verbose, None, false)), (true, vec![key, normal, verbose]));
    // The log screen, never set, shows verbose lines while debugging.
    assert_eq!(kept(levels(normal, None, true)), (true, vec![key, normal, verbose]));
    assert_eq!(kept(levels(normal, Some(normal), true)), (false, vec![key, normal]));
    assert_eq!(kept(levels(key, Some(key), false)), (false, vec![key]));
}

#[test]
fn each_view_shows_up_to_its_level_and_follows_a_change_at_once() {
    let state = State::new(levels(Level::Verbose, None, true));
    log_each_level(&state);
    let home = |level| state.with_log_since(0, |fresh| fresh.shown(level).map(english).collect::<Vec<_>>());
    assert_eq!(home(Level::Key), ["LISTEN on port 80"]);
    assert_eq!(home(Level::Normal), ["LISTEN on port 80", "Device a connected"]);
    assert_eq!(home(Level::Verbose).len(), 3);
    let screen = || (state.log_len(), state.with_log_page(None, 9, |page| page.lines.map(english).last()));
    let newest = |text: &str| Some(text.to_string());
    assert_eq!(screen(), (3, newest("NAME a asked 1 DNS server")));
    state.set_settings(levels(Level::Verbose, Some(Level::Key), true));
    assert_eq!(screen(), (1, newest("LISTEN on port 80")));
    state.set_settings(levels(Level::Key, Some(Level::Normal), false));
    assert_eq!(screen(), (2, newest("Device a connected")));
    state.log(Note::device_name_asked("b", 1));
    assert_eq!(state.with_log_since(0, |fresh| fresh.seq), 3);
}

#[test]
fn a_log_of_statistics_stays_in_its_budget_and_routine_lines_fill_it_whole() {
    let stats = State::new(levels(Level::Verbose, None, false));
    let words = "key=1234567 ".repeat(40);
    (0..LOG_LINES).for_each(|_| stats.log(Note::transfer_stats_in("PUT /3ds/kgb/a.cia", &words)));
    let kept = stats.with_log_since(0, |fresh| fresh.lines.len());
    assert!(stats.log.locked().held_bytes() <= LOG_BYTES && kept < LOG_LINES / 3, "{kept}");
    let routine = State::new(Settings::default());
    let figures = Figures { bytes: 3 << 20, rate: Some(1 << 20), busy: Some(40) };
    (0..LOG_LINES).for_each(|_| routine.log(Note::file_uploaded("/roms/gba/A Long Game Name (Europe).gba", figures)));
    assert_eq!(routine.log_len(), LOG_LINES);
}

#[test]
fn one_fault_reads_the_same_wherever_it_is_logged() {
    let state = State::new(Settings::default());
    let error = io::Error::new(io::ErrorKind::NotFound, "rc 1");
    let fault = Fault::of_io(&error);
    state.log(Note::list_failed("/a", &error));
    state.log(Note::list_failed("/a", fault.clone()));
    assert_eq!(state.log_err::<()>(Err(error), |cause| Note::list_failed("/a", cause)), None);
    let line = format!("LIST /a: {}", fault.record(Language::DEFAULT));
    assert_eq!(texts_since(&state, 0), [line.as_str(); 3]);
    assert_eq!(line, "LIST /a: not found (rc 1)");
    assert_eq!(fault.line(Language::DEFAULT), "Not found, check the path (rc 1)");
}

#[test]
fn transfer_lifecycle() {
    let state = State::new(Settings::default());
    let installing = state.begin(named(Kind::Install, "a.cia"), 10, Reach::Anywhere);
    let queued = state.begin(named(Kind::Queued, "b.cia"), 10, Reach::Anywhere);
    assert!(state.is_installing());
    assert_eq!((installing.transfer.phase(), queued.transfer.phase()), (Phase::Running, Phase::Waiting));
    assert_eq!(state.cancel_installs(false), 1);
    assert!(installing.transfer.is_cancelled() && !queued.transfer.is_cancelled());
    // Listed while it stops, so screens can say so.
    assert_eq!((installing.transfer.phase(), queued.transfer.phase()), (Phase::Stopping, Phase::Waiting));
    assert_eq!(state.transfers()[0].phase().as_str(), "stopping");
    assert_eq!(state.cancel_installs(true), 2);
    drop(installing);
    drop(queued);
    assert!(!state.is_installing() && state.transfers().is_empty());
    let (copy, fetch) = (
        state.begin(named(Kind::Copy, "a"), 10, Reach::Anywhere),
        state.begin(at(Kind::Download, "/b"), 10, Reach::Anywhere),
    );
    assert!(state.is_writing() && !state.is_installing());
    drop(copy);
    assert!(!state.is_writing());
    drop(fetch);
}

fn kinds(state: &State) -> Vec<Option<Kind>> {
    let kind = |x: &Finished| if let Finished::Job(finished_job) = x { Some(finished_job.job.kind) } else { None };
    state.finished().iter().map(kind).collect()
}

#[test]
fn scans_and_checks_write_nothing_and_end_in_the_finished_list() {
    let state = State::new(Settings::default());
    let (scan, check) =
        (state.begin(Kind::TitleScan.into(), 4, Reach::Anywhere), state.begin(Kind::Check.into(), 2, Reach::Anywhere));
    assert!(!state.is_writing() && !state.is_installing() && state.transfer_count() == 2);
    scan.transfer.add(4);
    (0..3).for_each(|_| scan.transfer.found_one());
    scan.end(JobEnd::Done);
    state.finish_install(FinishedInstall::new("a.cia", 1, Duration::ZERO, None));
    check.end(JobEnd::Newer("0.22.0".into()));
    assert!(state.transfers().is_empty() && state.finished_installs().len() == 1);
    assert_eq!(state.installs_ok(), 1);
    assert_eq!(kinds(&state), [Some(Kind::TitleScan), None, Some(Kind::Check)]);
    let Some(Finished::Job(first)) = state.finished().first().cloned() else { panic!("a scan first") };
    assert_eq!((first.done, first.total, first.found, first.end), (4, 4, 3, JobEnd::Done));
    // A new scan replaces the last one; installs stay.
    state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere).end(JobEnd::Cancelled);
    assert_eq!(kinds(&state), [None, Some(Kind::Check), Some(Kind::TitleScan)]);
}

#[test]
fn scans_and_checks_keep_one_row_and_other_work_one_per_run() {
    let state = State::new(Settings::default());
    let jobs = |state: &State| -> Vec<Job> {
        state
            .finished()
            .iter()
            .filter_map(|x| if let Finished::Job(finished_job) = x { Some(finished_job.job.clone()) } else { None })
            .collect()
    };
    let (titles, copy) = (Job::from(Kind::TitleScan), Job::new(Kind::Copy, Subject::Items(3)));
    state.begin(titles.clone(), 0, Reach::Anywhere).end(JobEnd::Done);
    state.begin(copy.clone(), 0, Reach::Anywhere).end(JobEnd::Done);
    assert_eq!(jobs(&state), [titles.clone(), copy.clone()]);
    state.begin(titles.clone(), 0, Reach::Anywhere).end(JobEnd::Failed(Failure::Failed.into()));
    assert_eq!(jobs(&state), [copy.clone(), titles.clone()]);
    // Each check keeps its own row.
    let [app, list, games] = Check::ALL.map(|check| Job::new(Kind::Check, Subject::Check(check)));
    for job in [&app, &games, &list, &games, &app] {
        state.begin(job.clone(), 0, Reach::Anywhere).end(JobEnd::Done);
    }
    assert_eq!(jobs(&state), [copy.clone(), titles.clone(), list.clone(), games.clone(), app.clone()]);
    let two = Job::new(Kind::Delete, Subject::Items(2));
    (0..2).for_each(|_| state.begin(two.clone(), 0, Reach::Anywhere).end(JobEnd::Done));
    assert_eq!(jobs(&state), [copy, titles, list, games, app, two.clone(), two]);
    let install = |size| FinishedInstall::new("a.cia", size, Duration::ZERO, None);
    state.finish_install(install(1));
    state.finish_install(install(2));
    let sizes = |state: &State| state.finished_installs().iter().map(|x| x.size).collect::<Vec<_>>();
    assert_eq!(sizes(&state), [1, 2]);
}

#[test]
fn the_finished_list_is_lent_again_only_once_it_changed() {
    let state = State::new(Settings::default());
    let Snapshot { stamp: first, items, .. } = state.finished_since(None).unwrap();
    assert!(items.is_empty() && state.finished_since(Some(first)).is_none());
    state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere).end(JobEnd::Done);
    let Snapshot { stamp: second, items, .. } = state.finished_since(Some(first)).unwrap();
    assert_eq!(items.len(), 1);
    assert!(state.finished_since(Some(second)).is_none());
    state.finish_install(FinishedInstall::new("a.cia", 1, std::time::Duration::ZERO, None));
    let third = state.finished_since(Some(second)).unwrap().stamp;
    state.begin(Kind::Download.into(), 0, Reach::Anywhere).end(JobEnd::Done);
    assert!(state.finished_since(Some(third)).is_some());
}

#[test]
fn installs_are_named_by_what_they_do_to_the_title() {
    let version = Version::parse;
    let kind = |from: Option<&str>, to: Option<&str>| {
        Versions { from: from.and_then(Version::parse), to: to.and_then(Version::parse), ..Versions::default() }.kind()
    };
    assert_eq!(kind(None, Some("1.2.0")), InstallKind::Install);
    assert_eq!(kind(Some("1.2.0"), Some("1.2.0")), InstallKind::Install);
    assert_eq!(kind(Some("1.0.0"), Some("1.2.0")), InstallKind::Update);
    assert_eq!(kind(Some("3.0.0"), Some("1.0.0")), InstallKind::Downgrade);
    // A ticket carries no version.
    assert_eq!(kind(Some("1.0.0"), None), InstallKind::Install);
    let newer = Versions { from: version("1.0.0"), to: version("1.2.0"), ..Versions::default() };
    assert_eq!((newer.title("/cias/Game v1.2.cia"), Versions::default().title("key.tik")), ("Game v1.2", "key.tik"));
    assert_eq!(Versions { to: version("0.25.25"), ..newer }.title("KGB"), "KGB");
    let state = State::new(Settings::default());
    let update = Versions { from: version("1.0.0"), to: version("1.2.0"), ..Versions::default() };
    let job = state.begin_install(None, "game.cia", 9, update);
    assert!(
        *job.transfer.job() == named(Kind::Install, "game.cia")
            && job.transfer.versions() == update
            && state.is_installing()
    );
    assert_eq!(state.begin(at(Kind::Upload, "/a.bin"), 1, Reach::Anywhere).transfer.versions(), Versions::default());
}

#[test]
fn endings_read_as_success_warning_failure_or_neither() {
    let state = State::new(Settings::default());
    let outcome = |kind: Kind, end| {
        let job = state.begin(kind.into(), 1, Reach::Anywhere);
        FinishedJob::new(&job.transfer, end).outcome()
    };
    assert_eq!(outcome(Kind::TitleScan, JobEnd::Done), Outcome::Success);
    assert_eq!(outcome(Kind::Check, JobEnd::Newer("0.22.0".into())), Outcome::Success);
    let failed = || JobEnd::Failed(Failure::Failed.into());
    assert_eq!(outcome(Kind::Check, failed()), Outcome::Warning);
    assert_eq!(outcome(Kind::TitleScan, failed()), Outcome::Failure);
    assert_eq!(outcome(Kind::Uninstall, JobEnd::Cancelled), Outcome::Neutral);
    let install = |failure: Option<Failure>| FinishedInstall::new("a.cia", 1, Duration::ZERO, failure.map(Fault::from));
    assert_eq!(install(None).outcome(), Outcome::Success);
    assert_eq!(install(Some(Failure::SdFull)).outcome(), Outcome::Failure);
    assert_eq!(install(Some(Failure::Cancelled)).outcome(), Outcome::Neutral);
}

#[test]
fn finished_installs_are_lent_and_the_last_one_named() {
    let state = State::new(Settings::default());
    state.finish_install(FinishedInstall::new("a.cia", 1, Duration::ZERO, None));
    state.finish_install(FinishedInstall::new("b.cia", 2, Duration::ZERO, Some(Failure::SdFull.into())));
    state.finish_install(FinishedInstall::new("a.cia", 3, Duration::ZERO, None));
    let names: Vec<String> = state.finished_installs().into_iter().map(|install| install.name).collect();
    assert_eq!(names, ["a.cia", "b.cia", "a.cia"]);
    assert_eq!(state.finished_installs().pop().map(|install| install.size), Some(3));
    let failed = &state.finished_installs()[1];
    assert!(failed.failure == Some(Failure::SdFull.into()) && failed.peer.is_none());
    assert_eq!((state.installs_ok(), state.installs_failed()), (2, 1));
}

#[test]
fn an_update_note_reads_back_and_old_notes_still_load() {
    let peer: std::net::IpAddr = "192.168.1.20".parse().unwrap();
    let mut sent = FinishedInstall::new("kgb.cia", 3_341_984, Duration::from_millis(41_250), None);
    sent.peer = Some(peer);
    let note = UpdateNote::leaving("titles", Some(&sent));
    assert_eq!(note.text(), format!("titles\n{}\n3341984\n41250\n192.168.1.20\n", crate::VERSION));
    assert_eq!(UpdateNote::parse(&note.text()), note);
    let old = UpdateNote::parse("2\n0.25.2\n");
    assert_eq!(old, UpdateNote { tab: "2".into(), from: Some("0.25.2".into()), ..UpdateNote::default() });
    assert_eq!(UpdateNote::parse("1\n"), UpdateNote { tab: "1".into(), ..UpdateNote::default() });
    let from_card = UpdateNote::parse(&UpdateNote::leaving("home", None).text());
    assert!(from_card.peer.is_none() && from_card.size == 0);
}

#[test]
fn a_resumed_update_lists_one_install_and_counts_its_sender() {
    let state = State::new(Settings::default());
    let note = UpdateNote::parse("3\n0.25.2\n3341984\n41250\n192.168.1.20\n");
    state.resume_update(&note);
    let installs = state.finished_installs();
    assert_eq!(installs.len(), 1);
    let versions =
        Versions { from: Version::parse("0.25.2"), to: Version::parse(crate::VERSION), ..Versions::default() };
    assert!(installs[0].is_ok() && installs[0].name == crate::NAME && installs[0].size == 3_341_984);
    assert_eq!((installs[0].versions, installs[0].versions.kind()), (versions, InstallKind::Update));
    assert_eq!(installs[0].took, Duration::from_millis(41_250));
    assert_eq!(state.received.get(), 3_341_984);
    assert_eq!(state.with_devices(|devices| devices.iter().map(Device::received).collect::<Vec<_>>()), [3_341_984]);
    let old = State::new(Settings::default());
    old.resume_update(&UpdateNote::parse("3\n0.25.2\n"));
    assert_eq!(old.finished_installs().len(), 1);
    let oldest = UpdateNote::parse("3\n").install().versions;
    assert_eq!((oldest.from, oldest.kind()), (None, InstallKind::Install));
    assert!(old.received.get() == 0 && old.device_count() == 0);
}

/// Debug and NAND access on, on lit screens.
fn with_nand() -> Arc<State> {
    let state = State::new(Settings { is_debug: true, is_nand_on: true, ..Settings::default() });
    state.show_screens(true);
    state
}

/// Home shows `pin` as the NAND PIN, `windows` on.
fn show_nand(state: &State, windows: u32, pin: u32) {
    let shown = state.nand_pin(state.started() + PIN_TURN * windows, |bytes| {
        bytes.fill(0);
        bytes[..4].copy_from_slice(&pin.to_be_bytes());
        Ok(())
    });
    assert_eq!(shown.unwrap().map(|shown| shown.pin), Pin::parse(&format!("{pin:06}")));
}

#[test]
fn nand_access_moving_ends_nand_sessions_and_reads_and_a_turned_pin_nothing() {
    const PC: std::net::IpAddr = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
    let state = with_nand();
    assert!(!state.is_session(Realm::Nand, PC, ""));
    let token = state.open_session(Realm::Nand, PC, state.era(), filled(1)).unwrap();
    let card = state.open_session(Realm::Normal, PC, state.era(), filled(2)).unwrap();
    assert!(state.is_session(Realm::Nand, PC, &token) && !state.is_session(Realm::Nand, PC, &card));
    let read = state.begin(at(Kind::Download, "/!ctrnand/rw/sys/SecureInfo_A"), 9, Reach::Anywhere);
    let card_read = state.begin(at(Kind::Download, "/3ds/a.cia"), 9, Reach::Anywhere);
    state.edit_settings(|settings| settings.port = 8080);
    (0..20).for_each(|window| show_nand(&state, window, 200_000 + window));
    assert!(!read.transfer.is_cancelled() && state.is_session(Realm::Nand, PC, &token));
    state.edit_settings(|settings| settings.is_nand_on = false);
    assert!(read.transfer.is_cancelled() && !card_read.transfer.is_cancelled());
    state.edit_settings(|settings| settings.is_nand_on = true);
    assert!(!state.is_session(Realm::Nand, PC, &token) && state.is_session(Realm::Normal, PC, &card));
    let hash = state.begin(at(Kind::Hash, "/!twlnand/a"), 9, Reach::Anywhere);
    assert_eq!(state.sign_out_all(), 1);
    assert!(!state.is_session(Realm::Normal, PC, &card) && hash.transfer.is_cancelled());
    assert!(!card_read.transfer.is_cancelled());
}

#[test]
fn console_changes_stay_unlocked_until_nand_access_goes_off() {
    let state = with_nand();
    let now = Instant::now();
    assert!(!state.is_nand_unlocked(now));
    state.unlock_nand(now);
    state.edit_settings(|settings| settings.port = 8080);
    state.sign_out_all();
    assert!(state.is_nand_unlocked(now));
    state.lock_nand();
    assert!(!state.is_nand_unlocked(now), "a wake from sleep locks");
    state.unlock_nand(now);
    state.edit_settings(|settings| settings.is_nand_on = false);
    state.unlock_nand(now);
    assert!(!state.is_nand_unlocked(now), "refused while NAND access is off");
    state.edit_settings(|settings| settings.is_nand_on = true);
    assert!(!state.is_nand_unlocked(now), "on again, NAND asks again");
}

#[test]
fn a_job_ends_once_and_a_cancelled_one_is_not_done() {
    let state = State::new(Settings::default());
    let scan = state.begin(Kind::TitleScan.into(), 10, Reach::Anywhere);
    scan.transfer.add(3);
    scan.transfer.cancel();
    assert!(scan.transfer.is_cancelled() && scan.transfer.phase() == Phase::Stopping);
    assert_eq!(scan.transfer.progress(), (3, 10));
    scan.end(JobEnd::Cancelled);
    let finished = state.finished();
    assert!(state.transfers().is_empty() && finished.len() == 1);
    let Some(Finished::Job(ended)) = finished.first() else { panic!("a scan") };
    assert_eq!((ended.done, ended.total, ended.outcome()), (3, 10, Outcome::Neutral));
}

#[test]
fn transfer_counters_move_only_through_their_methods() {
    let state = State::new(Settings::default());
    let active = state.begin(named(Kind::Copy, "a"), 0, Reach::Anywhere);
    active.transfer.add_total(8);
    active.transfer.add_done(2);
    active.transfer.set_items(5, true);
    active.transfer.item_done();
    active.transfer.skipped_one();
    assert_eq!(
        (active.transfer.progress(), active.transfer.items_done(), active.transfer.items_total()),
        ((2, 8), 1, 5)
    );
    assert!(active.transfer.has_folders() && active.transfer.skipped() == 1 && !active.transfer.is_long());
    active.transfer.complete();
    assert_eq!(active.transfer.progress(), (8, 8));
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn settings_edits_do_not_lose_each_other() {
    let state = State::new(Settings::default());
    std::thread::scope(|scope| {
        scope.spawn(|| (0..200).for_each(|_| _ = state.edit_settings(|x| x.is_debug = !x.is_debug)));
        scope.spawn(|| (0..200).for_each(|_| _ = state.edit_settings(|x| x.has_web_page = !x.has_web_page)));
    });
    assert_eq!(
        (state.settings().is_debug, state.settings().has_web_page),
        (Settings::default().is_debug, Settings::default().has_web_page)
    );
    assert!(state.edit_settings(|_| {}).is_none());
    assert!(!state.take_unsaved());
    state.change_settings(|x| x.is_debug = !x.is_debug);
    assert!(state.take_unsaved() && !state.take_unsaved());
}

#[test]
fn each_stamp_moves_only_with_its_own_change() {
    let state = State::new(Settings::default());
    let stamps = |state: &State| {
        (state.settings_stamp(), state.finished_stamp(), state.with_log_since(u64::MAX, |fresh| fresh.seq))
    };
    let idle = stamps(&state);
    assert!(state.edit_settings(|_| {}).is_none());
    assert_eq!(stamps(&state), idle);
    state.change_settings(|x| x.has_web_page = !x.has_web_page);
    let edited = stamps(&state);
    assert!(edited.0 != idle.0 && (edited.1, edited.2) == (idle.1, idle.2));
    state.finish_install(FinishedInstall::new("a.cia", 1, Duration::from_secs(1), None));
    let finished = stamps(&state);
    assert!(finished.1 != edited.1 && (finished.0, finished.2) == (edited.0, edited.2));
    state.log(Note::listening(80));
    assert!(stamps(&state).2 != finished.2 && stamps(&state).0 == finished.0);
}

#[test]
fn closing_is_taken_once_and_given_back() {
    let state = State::new(Settings::default());
    assert!(!state.is_closing() && state.begin_closing() && state.is_closing());
    assert!(!state.begin_closing());
    state.reopen();
    assert!(!state.is_closing() && state.begin_closing());
}

#[test]
fn the_update_target_keeps_the_last_version_noted() {
    let state = State::new(Settings::default());
    assert_eq!(state.update_target(), None);
    state.aim_update(Some(0));
    state.aim_update(None);
    assert_eq!(state.update_target(), Some(0));
    state.aim_update(Some(7));
    assert_eq!(state.update_target(), Some(7));
}
