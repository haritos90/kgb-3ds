use std::sync::Arc;
use std::time::Duration;

use server::config::{Check, Settings};
use server::failure::Failure;
use server::json::Object;
use server::state::{Reach, State, Subject};
use server::time::{self, DateFormat, TimeFormat};
use server::version::Version;

use super::*;
use crate::tests::wait_until;

const CLOCK: (Formats, u64) = (Formats { date: DateFormat::DayMonthNameYear, time: TimeFormat::TwentyFourHour }, 0);

/// The selected install's line and all there is to tell.
fn install(install: &FinishedInstall) -> JobDetail {
    installed_detail(install, 0, CLOCK)
}

/// An open job's words as one text, wrapped lines joined.
fn told(detail: &JobDetail) -> String {
    detail.words.iter().map(|line| line.text.trim_end()).collect::<Vec<_>>().join(" ")
}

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
        assert_eq!(ended_detail(&ended(kind, counts_items), 0, CLOCK).counts, wanted, "{kind:?} items {counts_items}");
    }
}

#[test]
fn a_finished_row_never_says_again_what_its_label_says() {
    let cases = [
        (Some("8.0.1"), Some("12.0.0"), Kind::Update, "Harbor San Luca", "8.0.1 → 12.0.0"),
        (Some("2.1.0"), Some("1.0.0"), Kind::Downgrade, "Harbor San Luca", "2.1.0 → 1.0.0"),
        (None, Some("1.0.0"), Kind::Install, "Harbor San Luca", "1.0.0"),
        (None, None, Kind::Install, "Harbor San Luca.cia", ""),
    ];
    for (from, to, kind, name, version) in cases {
        let versions =
            Versions { from: from.and_then(Version::parse), to: to.and_then(Version::parse), ..Versions::default() };
        let new = FinishedInstall::new("Harbor San Luca.cia", 4096, Duration::from_secs(2), None);
        let done = FinishedInstall { versions, ..new };
        let row = install(&done).row;
        assert_eq!((row.kind, row.name.as_str(), row.version.as_str()), (kind, name, version));
        assert_eq!(super::name(Row::Finished(&Finished::Install(done))), name, "as its Options head it");
    }
    for kind in JobKind::ALL {
        let row = ended_row(&ended(kind, false), 0);
        // One label holds several works; a scan names its list.
        if row.kind != Kind::Files && kind != JobKind::TitleScan {
            assert_eq!(row.name, "Lantern Bay.3dsx", "{kind:?}");
        }
    }
}

#[test]
fn an_install_that_passed_forty_dsiware_titles_ends_as_a_warning_naming_the_count() {
    let mut done = FinishedInstall::new("Puzzle Blocks.cia", 4096, Duration::from_secs(2), None);
    let plain = install(&done);
    assert_eq!((plain.row.note.as_str(), plain.row.tone, plain.words.len()), ("OK", Tone::Good, 0));
    done.dsiware = Some(41);
    let warned = install(&done);
    assert_eq!((warned.row.note.as_str(), warned.row.tone), ("Warning", Tone::Warn));
    assert_eq!((told(&warned).as_str(), warned.words[0].tone), ("DSiWare 41 of 40", Tone::Warn));
}

#[test]
fn an_install_that_needs_a_seed_ends_as_a_warning_saying_so() {
    let mut done = FinishedInstall::new("Crystal Harbor 3D.cia", 4096, Duration::from_secs(2), None);
    done.needs_seed = true;
    let warned = install(&done);
    assert_eq!((warned.row.note.as_str(), warned.row.tone), ("Warning", Tone::Warn));
    assert_eq!((told(&warned).as_str(), warned.words[0].tone), ("Needs a seed to start", Tone::Warn));
}

#[test]
fn the_open_job_and_the_transfers_answer_carry_the_same_time_left() {
    let state = Arc::new(State::new(Settings::default()));
    let active = state.begin(Job::new(JobKind::Copy, Subject::Path("/a.bin".into())), 1000, Reach::Anywhere);
    active.transfer.add_done(250);
    wait_until(|| active.transfer.started().elapsed() > Duration::ZERO, "the clock");
    let left = active.transfer.time_left();
    let seconds = left.seconds.expect("progress and a total make the estimate known");
    let answer = left.json(Object::new()).end();
    let open = transfer_detail(&active.transfer, 0);
    assert!(answer.contains(&format!("\"eta\":{seconds}")), "{answer}");
    assert!(answer.contains("\"eta_stalled\":false"), "{answer}");
    assert_eq!((open.left, open.row.note.as_str()), (Some(seconds), "25%"));
}

#[test]
fn a_kept_download_shows_its_bytes_and_what_it_waits_for() {
    let link = "http://192.168.1.20/dl/app.cia".to_string();
    let full = Some(format!("{link}?key=1"));
    let kept = Unfinished { id: "A1".into(), link, name: "app.cia".into(), held: 5, total: 9, size: 6, full };
    let open = |kept: &Unfinished| detail(Row::Unfinished(kept), 0, CLOCK);
    let resumable = open(&kept);
    assert_eq!((resumable.done, resumable.total, resumable.stage), (5, 9, Stage::Waiting));
    assert_eq!(resumable.row.note, language::string(Label::JobUnfinished));
    assert_eq!(open(&Unfinished { full: None, ..kept }).row.note, language::string(Label::JobSendAgain));
}

#[test]
fn a_reconnecting_link_says_so_in_place_of_its_percent() {
    let state = Arc::new(State::new(Settings::default()));
    let active = state.begin_resumed("app.cia", 10, 5);
    let said = || standing(&active.transfer);
    assert_eq!(said(), ("50%".into(), Tone::Plain));
    active.transfer.set_reconnecting(true);
    assert_eq!(said(), (language::string(Label::JobReconnecting), Tone::Warn));
}

#[test]
fn a_link_install_says_download_until_its_file_is_on_the_card() {
    let state = Arc::new(State::new(Settings::default()));
    let active = state.begin_resumed("app.cia", 9, 5);
    assert_eq!(transfer_row(&active.transfer, 0).kind, Kind::Download);
    active.transfer.mark_part(false);
    assert_eq!(transfer_row(&active.transfer, 0).kind, Kind::Install);
}

#[test]
fn a_finished_job_shows_when_it_ended_and_omits_an_unknown_time() {
    let today = time::parse_day("2026-11-25").unwrap();
    let now = today + 14 * 3600 + 5 * 60;
    let clock_24 = (Formats { date: DateFormat::DayMonthNameYear, time: TimeFormat::TwentyFourHour }, now);
    let clock_12 = (Formats { date: DateFormat::MonthNameDayYear, time: TimeFormat::TwelveHour }, now);
    let when = |ended_at, clock| ended_detail(&FinishedJob { ended_at, ..ended(JobKind::Copy, false) }, 0, clock).when;
    let same_day = Some(today + 12 * 3600 + 59 * 60);
    assert_eq!((when(same_day, clock_24).as_str(), when(same_day, clock_12).as_str()), ("12:59", "12:59 PM"));
    let earlier = today - 3600;
    for clock in [clock_24, clock_12] {
        let expected = time::format_moment_tight(earlier, clock.0.date, clock.0.time, language::current());
        assert_eq!(when(Some(earlier), clock), expected);
    }
    assert!(when(None, clock_24).is_empty());
    let mut done = FinishedInstall::new("Puzzle Blocks.cia", 4096, Duration::from_secs(2), None);
    done.ended_at = Some(today + 9 * 3600 + 30 * 60);
    assert_eq!(installed_detail(&done, 0, clock_12).when, "9:30 AM");
    done.ended_at = None;
    assert!(installed_detail(&done, 0, clock_12).when.is_empty());
}

#[test]
fn a_finished_install_says_how_save_data_was_handled() {
    let path = "/3ds/kgb/saves/dsiware/000480044B4A4F4A/2026-12-20_010203";
    let ended = |save, warning, failure| {
        let new = FinishedInstall::new("blocks.cia", 4096, Duration::from_secs(2), failure);
        told(&install(&FinishedInstall { save, warning, save_backup: Some(path.into()), ..new }))
    };
    assert_eq!(ended(SaveNote::Kept, None, None), "Save data kept");
    assert_eq!(ended(SaveNote::Restored, None, None), "Save restored");
    let changed = Fault { failure: Failure::SaveSizeChanged, detail: Some(path.into()) };
    let warned = ended(SaveNote::BackupKept, Some(changed), None);
    assert!(warned.contains("Save size changed, backup kept"), "{warned}");
    assert_eq!(warned.matches("ackup kept").count(), 1, "said once: {warned}");
    assert_eq!(ended(SaveNote::BackupKept, None, Some(Fault::cancelled())), "Backup kept");
}

#[test]
fn an_install_that_lost_the_old_version_says_so_between_its_cause_and_its_save() {
    let ended = |failure| {
        let new = FinishedInstall::new("blocks.cia", 4096, Duration::from_secs(2), Some(failure));
        install(&FinishedInstall { save: SaveNote::BackupKept, is_old_gone: true, ..new })
    };
    let cancelled = ended(Fault::cancelled());
    assert_eq!(told(&cancelled), "Old version no longer installed Backup kept");
    assert_eq!((cancelled.words[0].tone, cancelled.words[1].tone), (Tone::Warn, Tone::Muted));
    let full = format!("{} {}", language::cause(&Failure::SdFull.into()), language::advice(Failure::SdFull));
    let failed = ended(Failure::SdFull.into());
    assert_eq!(told(&failed), format!("{full} Old version no longer installed Backup kept"));
}

#[test]
fn a_failed_install_shows_its_cause_its_advice_and_what_its_packages_warned_of() {
    let mut done = FinishedInstall::new("Lantern Sync", 4096, Duration::from_secs(2), Some(Failure::SdFull.into()));
    let full = format!("{} {}", language::cause(&Failure::SdFull.into()), language::advice(Failure::SdFull));
    let alone = install(&done);
    assert_eq!(told(&alone), full);
    assert_eq!((alone.words[0].tone, alone.words[1].tone), (Tone::Bad, Tone::Plain));
    done.warning = Some(Failure::ListStale.into());
    let warned = install(&done);
    assert!(told(&warned).starts_with(&format!("{full} {}", language::cause(&Failure::ListStale.into()))));
    assert_eq!(warned.words[2].tone, Tone::Warn);
    done.warning = None;
    done.dsiware = Some(41);
    assert_eq!(told(&install(&done)), format!("{full} DSiWare 41 of 40"));
    done.dsiware = None;
    done.failure = Some(Fault::cancelled());
    let cancelled = install(&done);
    assert_eq!((cancelled.row.note.as_str(), cancelled.words.len()), ("Cancelled", 0), "a cancel needs no advice");
}

#[test]
fn a_job_dropped_before_it_began_reads_cancelled_and_says_why_once_open() {
    let end = JobEnd::Dropped(Failure::NandOff.into());
    let dropped = ended_detail(&FinishedJob { end, ..ended(JobKind::Copy, false) }, 0, CLOCK);
    assert_eq!((dropped.row.note.as_str(), dropped.row.tone), ("Cancelled", Tone::Muted));
    assert_eq!((told(&dropped).as_str(), dropped.words[0].tone), ("NAND access off", Tone::Muted));
}

#[test]
fn a_running_job_shows_its_percent_and_a_waiting_one_its_size() {
    let state = Arc::new(State::new(Settings::default()));
    let copy = state.begin(Job::new(JobKind::Copy, Subject::Path("/music/Albums.zip".into())), 4096, Reach::Anywhere);
    copy.transfer.add_done(1024);
    let note = |transfer: &Transfer| transfer_row(transfer, 0).note;
    assert_eq!(note(&copy.transfer), "25%");
    let unknown = state.begin(Job::new(JobKind::Download, Subject::Path("/video.mp4".into())), 0, Reach::Anywhere);
    unknown.transfer.add_done(2048);
    assert_eq!(note(&unknown.transfer), "", "a whole that is unknown has no percent");
    let waiting = state.begin_queued("Pocket Garden.cia", 8192);
    assert_eq!(note(&waiting.transfer), language::size(8192));
    assert_eq!(transfer_detail(&waiting.transfer, 0).stage, Stage::Waiting);
    copy.transfer.add_done(3072);
    assert_eq!(note(&copy.transfer), "99%", "whole only once it ended");
    assert_eq!(transfer_detail(&copy.transfer, 0).share, Some(99));
    let scan = state.scan_pass();
    scan.transfer.add_total(1240);
    scan.transfer.add_done(1240);
    assert_eq!((note(&scan.transfer), transfer_detail(&scan.transfer, 0).share), ("1,240 of 1,240".into(), None));
    let check = state.begin(Job::new(JobKind::Check, Subject::Check(Check::App)), 2, Reach::Anywhere);
    assert_eq!(note(&check.transfer), "0 of 2");
    copy.transfer.cancel();
    assert_eq!(note(&copy.transfer), language::string(Label::JobCancelling));
}

#[test]
fn work_of_every_kind_ends_with_one_word_and_its_size_once_open() {
    for kind in JobKind::ALL {
        let row = ended_row(&ended(kind, false), 0);
        assert_eq!((row.note.as_str(), row.tone, row.is_over), ("OK", Tone::Good, true), "{kind:?}");
        assert_eq!(ended_detail(&ended(kind, false), 0, CLOCK).total, 9, "{kind:?}");
    }
    let ends = [
        (JobEnd::Failed(Failure::SdFull.into()), "Fail", Tone::Bad, ""),
        (JobEnd::Warned(Failure::SdFull.into()), "Warning", Tone::Warn, ""),
        (JobEnd::Cancelled, "Cancelled", Tone::Muted, ""),
        (JobEnd::Newer("1.4.0".into()), "OK", Tone::Good, "1.4.0 available"),
        (JobEnd::Ready, "OK", Tone::Good, "Ready to install"),
    ];
    for (end, note, tone, news) in ends {
        let row = ended_row(&FinishedJob { end, ..ended(JobKind::Upload, false) }, 0);
        assert_eq!((row.note.as_str(), row.tone, row.version.as_str(), row.is_over), (note, tone, news, true));
    }
}

#[test]
fn an_undoable_finished_job_omits_undo_note_and_keeps_skipped_note() {
    let undoable = FinishedJob { undo: Some(7), ..ended(JobKind::Delete, true) };
    assert!(ended_detail(&undoable, 0, CLOCK).words.is_empty());
    let skipped = FinishedJob { undo: Some(7), skipped: 3, ..ended(JobKind::TitleScan, true) };
    let detail = ended_detail(&skipped, 0, CLOCK);
    assert_eq!(told(&detail), left_out(3).unwrap());
    assert_eq!(detail.words[0].tone, Tone::Muted);
}
