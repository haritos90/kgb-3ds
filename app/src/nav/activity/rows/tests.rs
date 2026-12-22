use std::time::Duration;

use server::config::Settings;
use server::failure::Failure;
use server::json::Object;
use server::state::{FinishedJob, Job, JobEnd, Kind as JobKind, Reach, State, Subject};
use server::time::{self, DateFormat, Formats, TimeFormat};
use ui::model::Counts;

use super::*;

/// `kind` ended with 5 of 9, counting items when `counts_items`.
fn ended(kind: JobKind, counts_items: bool) -> FinishedJob {
    FinishedJob {
        job: Job::new(kind, Subject::Path("/3ds/Lantern Bay.3dsx".into())),
        done: 5,
        total: 9,
        counts_items,
        found: 0,
        skipped: 0,
        end: JobEnd::Done,
        took: Duration::from_secs(3),
        undo: None,
        peer: None,
        ended_at: None,
        seq: 0,
        moved: Vec::new(),
        deleted: Vec::new(),
    }
}

#[test]
fn a_finished_job_counts_what_it_counted_while_it_ran() {
    let cases = [
        (JobKind::Copy, false, Counts::Bytes),
        (JobKind::Download, false, Counts::Bytes),
        (JobKind::Move, true, Counts::Items),
        (JobKind::Delete, true, Counts::Items),
        (JobKind::Uninstall, false, Counts::Bytes),
        (JobKind::Check, false, Counts::Items),
        (JobKind::TitleScan, true, Counts::Titles),
    ];
    for (kind, counts_items, wanted) in cases {
        assert_eq!(ended_detail(&ended(kind, counts_items)).counts, wanted, "{kind:?} items {counts_items}");
    }
}

#[test]
fn an_install_that_passed_forty_dsiware_titles_ends_as_a_warning_naming_the_count() {
    let clock = (Formats::default(), 0);
    let mut install = FinishedInstall::new("Puzzle Blocks.cia", 4096, Duration::from_secs(2), None);
    let plain = (recent_row(&install, clock).tone, recent_detail(&install).peer);
    install.dsiware = Some(41);
    let (row, card) = (recent_row(&install, clock), recent_detail(&install));
    assert_eq!((row.tone, row.note.as_str()), (Tone::Warn, "Warning"));
    assert_eq!((card.tone, card.peer.as_str()), (Tone::Warn, "DSiWare 41 of 40"));
    assert_eq!(plain, (Tone::Good, "OK".to_string()), "the same install without the count ends as it did");
}

#[test]
fn an_install_that_needs_a_seed_ends_as_a_warning_saying_so() {
    let clock = (Formats::default(), 0);
    let mut install = FinishedInstall::new("Crystal Harbor 3D.cia", 4096, Duration::from_secs(2), None);
    install.needs_seed = true;
    let (row, card) = (recent_row(&install, clock), recent_detail(&install));
    assert_eq!((row.tone, row.note.as_str()), (Tone::Warn, "Warning"));
    assert_eq!((card.tone, card.peer.as_str()), (Tone::Warn, "Needs a seed to start"));
}

#[test]
fn the_console_row_and_transfers_answer_carry_the_same_time_left() {
    let state = State::new(Settings::default());
    let active = state.begin(Job::new(JobKind::Copy, Subject::Path("/a.bin".into())), 1000, Reach::Anywhere);
    active.transfer.add_done(250);
    std::thread::sleep(Duration::from_millis(2));
    let left = active.transfer.time_left();
    let seconds = left.seconds.expect("progress and a total make the estimate known");
    let answer = left.json(Object::new()).end();
    let row = job_row(&active.transfer);
    assert!(answer.contains(&format!("\"eta\":{seconds}")), "{answer}");
    assert!(answer.contains("\"eta_stalled\":false"), "{answer}");
    assert_eq!(row.note, format!("25% · {}", screens::clock(seconds)));
}

#[test]
fn a_kept_download_shows_its_bytes_and_what_it_waits_for() {
    let link = "http://192.168.1.20/dl/app.cia".to_string();
    let full = Some(format!("{link}?key=1"));
    let kept = Unfinished { id: "A1".into(), link, name: "app.cia".into(), held: 5, total: 9, size: 6, full };
    let row = unfinished_row(&kept);
    assert_eq!((row.done, row.total, row.size), (5, 9, RowSize::Progress));
    assert_eq!(row.note, language::string(Label::JobUnfinished));
    let resend = Unfinished { full: None, ..kept };
    assert_eq!(unfinished_row(&resend).note, language::string(Label::JobSendAgain));
    assert_eq!(unfinished_detail(&resend).peer, language::string(Label::JobSendAgain));
}

#[test]
fn a_reconnecting_link_says_so_on_its_row_and_card() {
    let state = std::sync::Arc::new(State::new(Settings::default()));
    let active = state.begin_resumed("app.cia", 9, 5);
    active.transfer.set_reconnecting(true);
    let (row, card) = (job_row(&active.transfer), transfer_detail(&active.transfer, &Rates::default(), Vec::new()));
    let said = language::string(Label::JobReconnecting);
    assert_eq!((row.note, row.tone, card.peer, card.tone), (said.clone(), Tone::Warn, said, Tone::Warn));
    active.transfer.set_reconnecting(false);
    assert!(transfer_detail(&active.transfer, &Rates::default(), Vec::new()).peer.is_empty());
}

#[test]
fn a_link_install_says_download_until_its_file_is_on_the_card() {
    let state = std::sync::Arc::new(State::new(Settings::default()));
    let active = state.begin_resumed("app.cia", 9, 5);
    let kinds =
        |transfer: &Transfer| (job_row(transfer).kind, transfer_detail(transfer, &Rates::default(), Vec::new()).kind);
    assert_eq!(kinds(&active.transfer), (Kind::Download, Kind::Download));
    active.transfer.mark_part(false);
    assert_eq!(kinds(&active.transfer), (Kind::Install, Kind::Install));
}

#[test]
fn finished_rows_format_completion_time_and_omit_when_absent() {
    let today = time::parse_day("2026-11-25").unwrap();
    let now = today + 14 * 3600 + 5 * 60;
    let clock_24 = (Formats { date: DateFormat::DayMonthNameYear, time: TimeFormat::TwentyFourHour }, now);
    let clock_12 = (Formats { date: DateFormat::MonthNameDayYear, time: TimeFormat::TwelveHour }, now);
    let same_day = FinishedJob { ended_at: Some(today + 12 * 3600 + 59 * 60), ..ended(JobKind::Copy, false) };
    let earlier_at = today - 3600;
    let earlier = FinishedJob { ended_at: Some(earlier_at), ..ended(JobKind::Copy, false) };
    let timeless = ended(JobKind::Copy, false);
    assert_eq!(ended_row(&same_day, clock_24).when, "12:59");
    assert_eq!(ended_row(&same_day, clock_12).when, "12:59 PM");
    let expected_24 = time::format_moment_tight(earlier_at, clock_24.0.date, clock_24.0.time, language::current());
    let expected_12 = time::format_moment_tight(earlier_at, clock_12.0.date, clock_12.0.time, language::current());
    assert_eq!(ended_row(&earlier, clock_24).when, expected_24);
    assert_eq!(ended_row(&earlier, clock_12).when, expected_12);
    assert!(ended_row(&timeless, clock_24).when.is_empty());
    let mut install = FinishedInstall::new("Puzzle Blocks.cia", 4096, Duration::from_secs(2), None);
    install.ended_at = Some(today + 9 * 3600 + 30 * 60);
    assert_eq!(recent_row(&install, clock_12).when, "9:30 AM");
    install.ended_at = None;
    assert!(recent_row(&install, clock_12).when.is_empty());
    let kept = Unfinished {
        id: "A1".into(),
        link: String::new(),
        name: "a.cia".into(),
        held: 1,
        total: 2,
        size: 1,
        full: None,
    };
    assert!(unfinished_row(&kept).when.is_empty());
}

#[test]
fn finished_install_card_shows_how_save_data_was_handled() {
    use server::failure::{Failure, Fault};
    let mut kept = FinishedInstall::new("game.cia", 4096, Duration::from_secs(2), None);
    kept.save = SaveNote::Kept;
    assert_eq!(recent_detail(&kept).note, "Save data kept");
    let mut restored = FinishedInstall::new("blocks.cia", 4096, Duration::from_secs(2), None);
    restored.save = SaveNote::Restored;
    assert_eq!(recent_detail(&restored).note, "Save restored");
    let path = "/3ds/kgb/saves/dsiware/000480044B4A4F4A/2026-12-20_010203";
    let mut warned = FinishedInstall::new("blocks.cia", 4096, Duration::from_secs(2), None);
    warned.save = SaveNote::BackupKept;
    warned.save_backup = Some(path.into());
    warned.warning = Some(Fault { failure: Failure::SaveSizeChanged, detail: Some(path.into()) });
    let warned_card = recent_detail(&warned);
    assert!(warned_card.peer.contains("Save size changed, backup kept"), "{}", warned_card.peer);
    assert!(warned_card.note.is_empty(), "warning peer already names backup kept");
    let mut cancelled = FinishedInstall::new("blocks.cia", 4096, Duration::from_secs(2), Some(Fault::cancelled()));
    cancelled.save = SaveNote::BackupKept;
    cancelled.save_backup = Some(path.into());
    let cancelled_card = recent_detail(&cancelled);
    assert_eq!((cancelled_card.peer.as_str(), cancelled_card.note.as_str()), ("Cancelled", "Backup kept"));
}

#[test]
fn a_failed_install_shows_its_advice_and_what_its_packages_warned_of() {
    let mut install = FinishedInstall::new("Lantern Sync", 4096, Duration::from_secs(2), Some(Failure::SdFull.into()));
    let alone = recent_detail(&install);
    let advice: Vec<_> = alone.advice.iter().map(|line| (line.text.as_str(), line.tone)).collect();
    assert_eq!(advice, [(language::advice(Failure::SdFull).as_str(), Tone::Plain)]);
    install.warning = Some(Failure::ListStale.into());
    let warned = recent_detail(&install);
    assert_eq!(warned.advice.len(), 2);
    assert_eq!(warned.advice[1], Line::alone(language::cause(&Failure::ListStale.into()), Tone::Warn));
    install.warning = None;
    install.dsiware = Some(41);
    assert_eq!(recent_detail(&install).advice[1].text, "DSiWare 41 of 40");
    install.failure = Some(Fault::cancelled());
    assert!(recent_detail(&install).advice.is_empty(), "a cancel needs no advice");
}

#[test]
fn a_job_dropped_before_it_began_reads_cancelled_and_its_card_says_why() {
    let end = JobEnd::Dropped(Failure::NandOff.into());
    let dropped = FinishedJob { end, ..ended(JobKind::Copy, false) };
    let row = ended_row(&dropped, (Formats::default(), 0));
    let card = ended_detail(&dropped);
    assert_eq!((row.note.as_str(), card.peer.as_str()), ("Cancelled", "NAND access off"));
    assert_eq!((row.tone, card.tone), (Tone::Muted, Tone::Muted));
}
