//! The install question counts every package it installs.

use server::ncch;
use server::platform::Media;
use ui::model::{Key, Prompt, Tab, Touch};

use super::MOST_READ;
use crate::nav::Ask;
use crate::nav::files::actions::Action;
use crate::nav::tests::{choose, confirm, on, prompt, select};
use crate::tests::Bench;
use crate::whole::FsExt;

const DSIWARE: u64 = 0x0004_8004_0000_1000;
const GAME: u64 = 0x0004_0000_0000_2000;
const WARNING: &str = "The HOME Menu shows at most 40 DSiWare titles";
/// The minimal package's content, which opens with its header.
const CONTENT_BYTES: usize = 640;
const SEED_FLAG: u8 = 0x20;

/// A package of `title`, sized as the minimal one is.
fn package(title: u64) -> Vec<u8> {
    let mut bytes = crate::tests::package();
    bytes[0x21CC..0x21D4].copy_from_slice(&title.to_be_bytes());
    bytes
}

/// A game package whose first content needs a seed.
fn seeded(title: u64) -> Vec<u8> {
    let mut bytes = package(title);
    let head = bytes.len() - CONTENT_BYTES + ncch::MAGIC_AT;
    bytes[head..head + 4].copy_from_slice(b"NCCH");
    bytes[head + ncch::FLAGS_BYTES - 1] = SEED_FLAG;
    bytes
}

/// The Files tab on a card holding `files`.
fn holding(test: &str, files: &[(String, Vec<u8>)]) -> Bench {
    let mut bench = on(test, Tab::Home);
    files.iter().for_each(|(name, bytes)| bench.app.sd.write_all(&format!("/{name}"), bytes).unwrap());
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    bench
}

fn installed(count: u64) -> Vec<u64> {
    (0..count).map(|n| DSIWARE + n).collect()
}

fn named(titles: &[u64]) -> Vec<(String, Vec<u8>)> {
    titles.iter().enumerate().map(|(n, title)| (format!("p{n:03}.cia"), package(*title))).collect()
}

/// Marks every file of `files` and opens the install question.
fn asked(bench: &mut Bench, files: &[(String, Vec<u8>)]) -> Prompt {
    for (name, _) in files {
        select(bench, name);
        bench.press(Key::Select);
    }
    choose(bench, &files[0].0, Action::Install);
    prompt(bench)
}

/// The DSiWare fact's value, and whether the limit is warned.
fn counted(prompt: &Prompt) -> (Option<&str>, bool) {
    let fact = prompt.facts.iter().find(|fact| fact.label == "DSiWare").map(|fact| fact.value.as_str());
    (fact, prompt.lines.iter().any(|line| line.text == WARNING))
}

/// The question's line about seeds, if it has one.
fn seed_line(prompt: &Prompt) -> Option<&str> {
    prompt.lines.iter().map(|line| line.text.as_str()).find(|text| text.ends_with("a seed to start"))
}

/// The question over `new` titles, `held` of them installed already.
fn question(test: &str, held: u64, new: &[u64]) -> (Option<String>, bool) {
    let files = named(new);
    let mut bench = holding(test, &files);
    bench.list_titles(installed(held), Media::Nand);
    let question = asked(&mut bench, &files);
    let (fact, is_warned) = counted(&question);
    (fact.map(String::from), is_warned)
}

#[test]
fn every_marked_package_counts_though_the_cursor_rested_on_none() {
    let new = [DSIWARE + 100, DSIWARE + 101, DSIWARE + 102];
    assert_eq!(question("count-marked", 39, &new), (Some("39 of 40".into()), true));
    assert_eq!(question("count-marked-room", 30, &new), (Some("30 of 40".into()), false));
}

#[test]
fn a_title_marked_twice_takes_one_place() {
    let twice = [DSIWARE + 100, DSIWARE + 100];
    assert_eq!(question("count-twice", 39, &twice), (Some("39 of 40".into()), false));
    assert_eq!(question("count-twice-over", 40, &twice), (Some("40 of 40".into()), true));
}

#[test]
fn a_package_that_updates_an_installed_title_takes_no_place() {
    let update = [DSIWARE + 5, DSIWARE + 6];
    assert_eq!(question("count-update", 40, &update), (Some("40 of 40".into()), false));
}

#[test]
fn a_file_that_cannot_be_read_counts_as_no_dsiware() {
    let mut files = named(&[DSIWARE + 100, DSIWARE + 101]);
    files.push(("bad.cia".into(), b"not a package".to_vec()));
    let mut bench = holding("count-unreadable", &files);
    bench.list_titles(installed(39), Media::Nand);
    assert_eq!(counted(&asked(&mut bench, &files)), (Some("39 of 40"), true));
    let alone = [("bad.cia".to_string(), b"not a package".to_vec())];
    let mut bench = holding("count-unreadable-alone", &alone);
    bench.list_titles(installed(39), Media::Nand);
    let question = asked(&mut bench, &alone);
    assert_eq!(counted(&question), (None, false));
    assert!(question.confirm.is_some(), "the install still asks, and reports the file itself");
}

#[test]
fn a_ticket_takes_no_place() {
    let mut ticket = vec![0; 0x350];
    ticket[..4].copy_from_slice(&0x0001_0004u32.to_be_bytes());
    ticket[0x1DC..0x1E4].copy_from_slice(&(DSIWARE + 101).to_be_bytes());
    let mut files = named(&[DSIWARE + 100]);
    files.push(("key.tik".into(), ticket));
    let mut bench = holding("count-ticket", &files);
    bench.list_titles(installed(39), Media::Nand);
    assert_eq!(counted(&asked(&mut bench, &files)), (Some("39 of 40"), false));
}

#[test]
fn a_package_that_is_no_dsiware_leaves_the_question_as_it_was() {
    assert_eq!(question("count-games", 39, &[GAME, GAME + 1]), (None, false));
}

#[test]
fn packages_past_the_bound_warn_only_when_those_read_already_pass() {
    let beyond = MOST_READ as u64 + 5;
    let many: Vec<u64> = (0..beyond).map(|n| DSIWARE + 100 + n).collect();
    assert_eq!(question("count-bound-over", 0, &many), (Some("0 of 40".into()), true));
    let mut few: Vec<u64> = (0..3).map(|n| DSIWARE + 100 + n).collect();
    few.extend((0..beyond - 3).map(|n| GAME + n));
    assert_eq!(question("count-bound-part", 10, &few), (None, false), "the unread ones could still pass 40");
    let mut late: Vec<u64> = (0..MOST_READ as u64).map(|n| GAME + n).collect();
    late.extend((0..5).map(|n| DSIWARE + 100 + n));
    assert_eq!(question("count-bound-late", 39, &late), (None, false), "none read, none counted");
}

#[test]
fn the_count_waits_for_the_title_list_and_shows_no_wrong_number() {
    let files = named(&[DSIWARE + 100, DSIWARE + 101]);
    let mut bench = holding("count-unlisted", &files);
    let question = asked(&mut bench, &files);
    assert_eq!(counted(&question), (None, false), "no list, no number");
    assert!(question.confirm.is_some());
    bench.list_titles(installed(39), Media::Nand);
    assert_eq!(counted(&prompt(&mut bench)), (Some("39 of 40"), true), "the count arrives while the question shows");
}

#[test]
fn a_question_whose_reading_found_no_thread_shows_no_count_and_still_answers() {
    let files = named(&[DSIWARE + 100]);
    let mut bench = holding("count-no-thread", &files);
    bench.list_titles(installed(40), Media::Nand);
    bench.fake.is_full.store(true, std::sync::atomic::Ordering::Relaxed);
    let question = asked(&mut bench, &files);
    assert_eq!(counted(&question), (None, false));
    confirm(&mut bench);
    assert!(!matches!(bench.nav.ask, Some(Ask::Install { .. })), "Y answered the question");
}

#[test]
fn the_reading_runs_apart_and_the_count_arrives_in_a_later_frame() {
    let files = named(&[DSIWARE + 100, DSIWARE + 101]);
    let mut bench = holding("count-apart", &files);
    bench.list_titles(installed(39), Media::Nand);
    bench.fake.lanes_apart.store(true, std::sync::atomic::Ordering::Relaxed);
    let question = asked(&mut bench, &files);
    assert!(question.confirm.is_some(), "the question is open whatever the reading has done");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while counted(&prompt(&mut bench)).0.is_none() {
        assert!(std::time::Instant::now() < deadline, "the count never came");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(counted(&prompt(&mut bench)), (Some("39 of 40"), true));
}

#[test]
fn every_marked_package_that_needs_a_seed_counts_though_the_cursor_rested_on_none() {
    let mut files = named(&[GAME, GAME + 1, GAME + 2]);
    files[1].1 = seeded(GAME + 1);
    let mut bench = holding("seed-marked", &files);
    assert_eq!(seed_line(&asked(&mut bench, &files)), Some("1 needs a seed to start"));
    files[2].1 = seeded(GAME + 2);
    let mut bench = holding("seed-marked-two", &files);
    assert_eq!(seed_line(&asked(&mut bench, &files)), Some("2 need a seed to start"));
    let plain = named(&[GAME, GAME + 1]);
    let mut bench = holding("seed-none", &plain);
    assert_eq!(seed_line(&asked(&mut bench, &plain)), None);
}

#[test]
fn a_lone_seeded_package_says_so_on_a_before_any_look_and_without_the_title_list() {
    let files = [("lone.cia".to_string(), seeded(GAME))];
    let mut bench = holding("seed-lone", &files);
    select(&mut bench, "lone.cia");
    bench.press(Key::A);
    assert_eq!(seed_line(&prompt(&mut bench)), Some("Needs a seed to start"));
}

#[test]
fn a_seeded_game_beside_dsiware_past_the_limit_shows_both_lines() {
    let mut files = named(&[DSIWARE + 100, GAME]);
    files[1].1 = seeded(GAME);
    let mut bench = holding("seed-dsiware", &files);
    bench.list_titles(installed(40), Media::Nand);
    let question = asked(&mut bench, &files);
    assert_eq!(counted(&question), (Some("40 of 40"), true));
    assert_eq!(seed_line(&question), Some("1 needs a seed to start"));
}

#[test]
fn seeded_packages_past_the_bound_are_not_read() {
    let mut files = named(&(0..MOST_READ as u64 + 2).map(|n| GAME + n).collect::<Vec<u64>>());
    files[MOST_READ].1 = seeded(GAME + MOST_READ as u64);
    let mut bench = holding("seed-bound-late", &files);
    assert_eq!(seed_line(&asked(&mut bench, &files)), None, "none read, none counted");
    files[3].1 = seeded(GAME + 3);
    let mut bench = holding("seed-bound-part", &files);
    assert_eq!(seed_line(&asked(&mut bench, &files)), Some("1 needs a seed to start"), "those read already warn");
}

#[test]
fn the_seed_line_arrives_in_a_later_frame_when_the_reading_runs_apart() {
    let mut files = named(&[GAME, GAME + 1]);
    files[1].1 = seeded(GAME + 1);
    let mut bench = holding("seed-apart", &files);
    bench.fake.lanes_apart.store(true, std::sync::atomic::Ordering::Relaxed);
    let question = asked(&mut bench, &files);
    assert!(question.confirm.is_some(), "the question is open whatever the reading has done");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while seed_line(&prompt(&mut bench)).is_none() {
        assert!(std::time::Instant::now() < deadline, "the seed line never came");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(seed_line(&prompt(&mut bench)), Some("1 needs a seed to start"));
}

#[test]
fn confirming_fast_before_the_reading_finishes_waits_for_the_seed_warning() {
    use server::lock::LockExt;
    let files = [("lone.cia".to_string(), seeded(GAME))];
    let mut bench = holding("fast-confirm-seed", &files);
    bench.fake.lanes_apart.store(true, std::sync::atomic::Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let hold = pause.locked();
    select(&mut bench, "lone.cia");
    bench.press(Key::A);
    assert!(matches!(bench.nav.ask, Some(Ask::Install { .. })));
    confirm(&mut bench);
    assert!(matches!(bench.nav.ask, Some(Ask::Install { .. })), "Y waits while package reading runs");
    assert!(bench.app.state.transfers().is_empty());
    drop(hold);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while seed_line(&prompt(&mut bench)).is_none() {
        assert!(std::time::Instant::now() < deadline, "the seed line never came");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(seed_line(&prompt(&mut bench)), Some("Needs a seed to start"));
    // A freshly shown warning resets the confirm guard.
    bench.press(Key::Y);
    assert!(matches!(bench.nav.ask, Some(Ask::Install { .. })));
    confirm(&mut bench);
    assert!(!matches!(bench.nav.ask, Some(Ask::Install { .. })), "Y confirms once the guard passes");
}

#[test]
fn confirming_fast_before_the_reading_finishes_waits_for_the_dsiware_warning() {
    use server::lock::LockExt;
    let files = [("over.cia".to_string(), package(DSIWARE + 100))];
    let mut bench = holding("fast-confirm-dsiware", &files);
    bench.list_titles(installed(40), Media::Nand);
    bench.fake.lanes_apart.store(true, std::sync::atomic::Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let hold = pause.locked();
    select(&mut bench, "over.cia");
    bench.press(Key::A);
    confirm(&mut bench);
    assert!(matches!(bench.nav.ask, Some(Ask::Install { .. })), "Y waits while package reading runs");
    drop(hold);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while counted(&prompt(&mut bench)).0.is_none() {
        assert!(std::time::Instant::now() < deadline, "the count never came");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(counted(&prompt(&mut bench)), (Some("40 of 40"), true));
    bench.press(Key::Y);
    assert!(matches!(bench.nav.ask, Some(Ask::Install { .. })));
    confirm(&mut bench);
    assert!(!matches!(bench.nav.ask, Some(Ask::Install { .. })));
}

#[test]
fn a_lone_older_package_warns_of_downgrade_before_any_look() {
    let mut older = package(GAME);
    older[0x221C..0x221E].copy_from_slice(&0x0400u16.to_be_bytes());
    let files = [("old.cia".to_string(), older)];
    let mut bench = holding("fast-older", &files);
    bench.list_versioned([(GAME, 0x0800)], Media::Sd);
    select(&mut bench, "old.cia");
    bench.press(Key::A);
    let question = prompt(&mut bench);
    assert_eq!(question.title, crate::language::text(ui::Label::PromptInstallOneOlder));
    assert!(question.title_warning.is_some());
    assert!(question.lines.iter().any(|line| line.text.contains("2.0.0") && line.text.contains("1.0.0")));
}

#[test]
fn a_warning_that_finished_between_frames_still_blocks_an_immediate_confirm() {
    let files = [("lone.cia".to_string(), seeded(GAME))];
    let mut bench = holding("fast-between-frames", &files);
    select(&mut bench, "lone.cia");
    bench.press(Key::A);
    // Confirm before any frame has rendered the finished reading.
    confirm(&mut bench);
    assert!(matches!(bench.nav.ask, Some(Ask::Install { .. })), "the freshly arrived warning guards Y");
    assert_eq!(seed_line(&prompt(&mut bench)), Some("Needs a seed to start"));
    confirm(&mut bench);
    assert!(!matches!(bench.nav.ask, Some(Ask::Install { .. })));
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_busy_title_list_keeps_counting_pending_and_redrawing() {
    use crate::platform::Platform;
    use std::sync::mpsc;
    use ui::pace::Pace;
    let files = [("over.cia".to_string(), package(DSIWARE + 100))];
    let mut bench = holding("busy-titles", &files);
    bench.list_titles(installed(40), Media::Nand);
    select(&mut bench, "over.cia");
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let fake = bench.fake.clone();
    let holder = std::thread::spawn(move || {
        fake.listing().with(|_| {
            let _ = entered_tx.send(());
            let _ = release_rx.recv();
        });
    });
    entered_rx.recv().unwrap();
    bench.press(Key::A);
    assert!(counted(&prompt(&mut bench)).0.is_none());
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Moving), "busy titles must keep redrawing");
    confirm(&mut bench);
    assert!(matches!(bench.nav.ask, Some(Ask::Install { .. })), "Y waits while title list is busy");
    release_tx.send(()).unwrap();
    holder.join().unwrap();
    assert_eq!(counted(&prompt(&mut bench)), (Some("40 of 40"), true));
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { .. }));
    let _ = bench.screens_at(std::time::Instant::now() + crate::period::CURSOR_REST);
    let _ = bench.screens();
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { until: None, .. }));
    bench.press(Key::Y);
    assert!(matches!(bench.nav.ask, Some(Ask::Install { .. })));
    confirm(&mut bench);
    assert!(!matches!(bench.nav.ask, Some(Ask::Install { .. })));
}

#[test]
fn a_dsiware_package_never_warns_of_a_seed() {
    let files = [("dsi.cia".to_string(), seeded(DSIWARE + 5))];
    let mut bench = holding("dsi-no-seed", &files);
    assert_eq!(seed_line(&asked(&mut bench, &files)), None);
}

fn package_version(title: u64, version: u16) -> Vec<u8> {
    let mut bytes = package(title);
    bytes[0x221C..0x221E].copy_from_slice(&version.to_be_bytes());
    bytes
}

fn plain_lines(prompt: &Prompt) -> Vec<&str> {
    prompt.lines.iter().filter(|line| line.tone == ui::model::Tone::Plain).map(|line| line.text.as_str()).collect()
}

#[test]
fn reinstall_prompts_inform_how_save_data_is_kept_or_restored_and_never_block() {
    const UPDATE: u64 = 0x0004_000E_0000_2000;
    let cases = [
        ("save-sd-same", GAME, Media::Sd, 0x0410, 0x0410, Some("Reinstalling: save data is kept")),
        ("save-sd-up", GAME, Media::Sd, 0x0410, 0x0420, Some("Save data is kept")),
        ("save-sd-down", GAME, Media::Sd, 0x0420, 0x0410, Some("Save data is backed up and restored")),
        ("save-sd-update", UPDATE, Media::Sd, 0x0410, 0x0410, None),
        ("save-dsi-same", DSIWARE, Media::Nand, 0x0410, 0x0410, Some("Reinstalling: save backed up and restored")),
        ("save-dsi-down", DSIWARE, Media::Nand, 0x0420, 0x0410, Some("Save data is backed up and restored")),
    ];
    for (name, id, media, installed_ver, incoming_ver, wanted) in cases {
        let files = [("pkg.cia".to_string(), package_version(id, incoming_ver))];
        let mut bench = holding(name, &files);
        bench.list_versions([(id, installed_ver)], media);
        let question = asked(&mut bench, &files);
        assert!(question.confirm.is_some(), "{name} must never block reinstalls");
        assert_eq!(plain_lines(&question).last().copied(), wanted, "{name}");
    }
}

#[test]
fn game_card_title_is_not_treated_as_sd_reinstall() {
    let files = [("pkg.cia".to_string(), package_version(GAME, 0x0410))];
    let mut bench = holding("save-game-card", &files);
    bench.list_versions([(GAME, 0x0410)], Media::GameCard);
    let question = asked(&mut bench, &files);
    assert!(plain_lines(&question).is_empty(), "{:?}", plain_lines(&question));
}

#[test]
fn packages_the_queue_has_no_room_for_stay_marked_and_are_told_once() {
    let files = named(&(0..130).map(|n| GAME + n * 0x100).collect::<Vec<_>>());
    let mut bench = holding("beyond-queue", &files);
    let installer = bench.app.installer().unwrap();
    let held = installer.hold().unwrap();
    asked(&mut bench, &files);
    confirm(&mut bench);
    let refused = prompt(&mut bench);
    assert_eq!((refused.title.as_str(), refused.name.as_str()), ("Cannot install", "2 items"));
    let marked: Vec<&String> = bench.nav.files.manager.marked.iter().collect();
    assert_eq!(marked, ["p128.cia", "p129.cia"]);
    assert_eq!(bench.app.state.transfers().len(), 128);
    bench.app.state.cancel_installs(true);
    drop(held);
}

#[test]
fn one_press_starts_one_lane_for_all_its_packages() {
    use server::state::{Job, Kind, Reach, Subject};
    let files = named(&(0..40).map(|n| GAME + n * 0x100).collect::<Vec<_>>());
    let lanes = |bench: &Bench| bench.fake.lane_spawns.load(std::sync::atomic::Ordering::Relaxed);
    let names = |bench: &Bench| {
        let listed = bench.app.state.transfers();
        listed.iter().map(|row| row.job().subject.text(ui::Language::DEFAULT.locale())).collect::<Vec<_>>()
    };
    let wanted: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    for (test, is_waiting) in [("one-lane", false), ("one-lane-waiting", true)] {
        let mut bench = holding(test, &files);
        let installer = bench.app.installer().unwrap();
        let held = installer.hold().unwrap();
        asked(&mut bench, &files);
        let long = is_waiting.then(|| {
            let job = Job::new(Kind::Delete, Subject::Path("/big".into()));
            let long = bench.app.state.begin(job, 0, Reach::Anywhere);
            long.transfer.set_long(true);
            long
        });
        let before = lanes(&bench);
        confirm(&mut bench);
        assert_eq!(lanes(&bench) - before, 1, "{test}");
        assert!(bench.nav.files.manager.marked.is_empty(), "{test}");
        if long.is_some() {
            drop(long);
            // No thread is free: they wait on.
            bench.fake.is_full.store(true, std::sync::atomic::Ordering::Relaxed);
            bench.nav.files.pump(&bench.app);
            assert_eq!(names(&bench), wanted);
            assert!(bench.app.refusals.take_toast().is_none());
            bench.fake.is_full.store(false, std::sync::atomic::Ordering::Relaxed);
            let before = lanes(&bench);
            bench.nav.files.pump(&bench.app);
            assert_eq!(lanes(&bench) - before, 1, "{test}: once they start");
        }
        assert_eq!(names(&bench), wanted, "{test}");
        assert!(bench.app.state.transfers().iter().all(|row| row.job().kind == Kind::Queued), "{test}");
        bench.app.state.cancel_installs(true);
        drop(held);
    }
}

#[test]
fn packages_that_find_no_thread_stay_marked_and_are_told_once() {
    let files = named(&[GAME, GAME + 0x100, GAME + 0x200]);
    let mut bench = holding("no-lane", &files);
    asked(&mut bench, &files);
    let logged = |bench: &Bench| bench.app.state.with_log_since(0, |since| since.lines.count());
    let before = logged(&bench);
    bench.fake.is_full.store(true, std::sync::atomic::Ordering::Relaxed);
    confirm(&mut bench);
    assert_eq!(bench.nav.files.manager.marked.len(), 3);
    assert!(bench.app.refusals.take_toast().is_some() && bench.app.state.transfers().is_empty());
    assert_eq!(logged(&bench) - before, 1);
}
