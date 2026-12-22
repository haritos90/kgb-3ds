//! Activity's scan and check: their rows, cards and controls.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::canvas::{Canvas, record};
use ui::lang::{Label, Language, capitalized};
use ui::model::*;
use ui::palette::DARK;
use ui::screens::{JOB_LIST_ROWS, size};

const CONTROLS_Y: i32 = 186;
const CHIPS_Y: i32 = 152;
/// The graph's plot on the card.
const CHART: Area = (18, 126, 284, 13);
/// The list's second row and its bar, while running.
const SECOND_BAR: Area = (88, ROW_TOP + ROW_HEIGHT + BAR_Y, 206, 4);
/// The first row, below its section's heading.
const ROW_TOP: i32 = 66;
const ROW_HEIGHT: i32 = 27;
/// A row's bar, below its name.
const BAR_Y: i32 = 23;
/// Where names and bars may lie.
const NAMES: (i32, i32) = (80, 340);
/// The status column above the bars: left, row top, size.
const STATUS: (i32, i32, i32, i32) = (310, 4, 80, 16);

fn has(canvas: &Canvas, area: Area, color: u32) -> bool {
    pixels(canvas, area).contains(&packed(color))
}

#[test]
fn scan_and_check_answer_like_any_job() {
    for name in ["jobs-panel-scan", "jobs-panel-check", "jobs-panel-titles-listing", "jobs-panel-update-long"] {
        let bottom_screen = sample(name);
        assert_eq!(
            sweep(&bottom_screen, CONTROLS_Y),
            [Key::Up, Key::Down, Key::X, Key::Select].map(Touch::Key),
            "{name}"
        );
        // The list chips are gone; their row answers nothing.
        assert_eq!(sweep(&bottom_screen, CHIPS_Y), [], "{name}");
    }
    for name in ["jobs-panel-check-done", "jobs-panel-kgb-updated", "jobs-panel-install-failed"] {
        assert_eq!(sweep(&sample(name), CONTROLS_Y), [Key::Up, Key::Down, Key::X].map(Touch::Key), "{name}");
    }
}

#[test]
fn a_scan_shows_done_found_elapsed_and_eta() {
    let bottom_screen = sample("jobs-panel-scan");
    let Bottom::JobPanel(JobPanel { item: Some(scan), .. }) = &bottom_screen.body else { panic!("a scan card") };
    assert!(scan.kind == Kind::Scan && scan.counts == Counts::Titles && scan.found == 18);
    let canvas = bottom(&bottom_screen);
    // Four facts, the last inside the card.
    let columns: Vec<i32> =
        (18..303).filter(|x| pixels(&canvas, (*x, 69, 1, 28)).iter().any(|pixel| *pixel != packed(PANEL))).collect();
    let starts = columns.windows(2).filter(|pair| pair[1] - pair[0] > 10).count() + 1;
    assert_eq!(starts, 4, "{columns:?}");
    assert!(columns.last().is_some_and(|x| *x <= 302));
}

#[test]
fn the_files_graph_holds_only_the_seconds_sampled() {
    let canvas = bottom(&sample("jobs-panel-scan"));
    let (x, y, w, h) = CHART;
    // Four samples sit at the right edge, in its colour.
    assert!(has(&canvas, (x + w - 20, y, 20, h), DARK.check_job));
    assert!(!has(&canvas, (x, y, w - 30, h), DARK.check_job));
    // A check counts steps and draws no line.
    assert!(!has(&bottom(&sample("jobs-panel-check")), CHART, DARK.check_job));
}

#[test]
fn rows_take_the_colour_of_their_kind() {
    let canvas = top(&sample_top("jobs-list-checks"));
    // A running check has one step left: only the track.
    let (x, y, w, h) = SECOND_BAR;
    assert!(!has(&canvas, (x, y, w, h), DARK.check_job));
    let done = top(&sample_top("jobs-list-checks-done"));
    assert!(has(&done, (x, y, w, h), DARK.check_job));
}

#[test]
fn a_failed_check_warns_and_a_failed_install_errs() {
    let card_bar = (16, 50, 288, 12);
    let check = bottom(&sample("jobs-panel-check-failed"));
    assert!(has(&check, card_bar, DARK.warning) && !has(&check, card_bar, DARK.error));
    assert!(!has(&bottom(&sample("jobs-panel-check-done")), card_bar, DARK.error));
    assert!(has(&bottom(&sample("jobs-panel-install-failed")), card_bar, DARK.error));
    let list = top(&sample_top("jobs-list-check-failed"));
    let first_bar = (50, ROW_TOP + BAR_Y - 3, 300, 10);
    assert!(has(&list, first_bar, DARK.warning) && !has(&list, first_bar, DARK.error));
    assert!(has(&list, (50, ROW_TOP + 3 * ROW_HEIGHT + BAR_Y, 300, 2), DARK.error));
}

/// Where row `i`'s bar starts, by its pixels.
fn bar_start(canvas: &Canvas, i: i32) -> i32 {
    let y = ROW_TOP + i * ROW_HEIGHT + BAR_Y;
    let background = canvas.pixel(NAMES.0, y);
    (NAMES.0..NAMES.1).find(|x| canvas.pixel(*x, y) != background).expect("a bar")
}

#[test]
fn bars_start_in_line_whatever_the_tag() {
    for name in ["jobs-list-mixed-done", "jobs-list-installs-done", "jobs-list-checks-done"] {
        let canvas = top(&sample_top(name));
        let Top::Jobs(list) = &sample_top(name).body else { panic!("a list") };
        let shown = list.rows.rows.iter().take(JOB_LIST_ROWS).filter_map(JobLine::job).count();
        let starts: Vec<i32> = (1..shown as i32).map(|i| bar_start(&canvas, i)).collect();
        assert!(starts.windows(2).all(|pair| pair[0] == pair[1]), "{name}: {starts:?}");
    }
}

#[test]
fn statuses_take_the_colour_of_their_outcome() {
    let canvas = top(&sample_top("jobs-list-mixed-done"));
    let status = |i: i32| (STATUS.0, ROW_TOP + i * ROW_HEIGHT + STATUS.1, STATUS.2, STATUS.3);
    let outcomes = [DARK.success, DARK.warning, DARK.error];
    // Five rows show below the heading.
    let tones = [Some(DARK.warning), Some(DARK.success), None, None, Some(DARK.error)];
    for (i, tone) in tones.into_iter().enumerate() {
        let shown: Vec<u32> = outcomes.into_iter().filter(|color| has(&canvas, status(i as i32), *color)).collect();
        // Cancelled is muted: no outcome colour at all.
        assert_eq!(shown, tone.into_iter().collect::<Vec<_>>(), "row {i}");
    }
}

#[test]
fn install_kinds_take_their_own_tags() {
    let tag = |i: i32| (8, ROW_TOP + i * ROW_HEIGHT + 5, 72, 16);
    let canvas = top(&sample_top("jobs-list-installs-done"));
    assert!(
        has(&canvas, tag(1), DARK.install_job)
            && has(&canvas, tag(2), DARK.update_job)
            && has(&canvas, tag(3), DARK.warning)
    );
    let Top::Jobs(list) = &sample_top("jobs-list-installs-done").body else { panic!("a list") };
    let kinds: Vec<Kind> = list.rows.rows.iter().filter_map(JobLine::job).take(4).map(|row| row.kind).collect();
    assert_eq!(kinds, [Kind::Update, Kind::Install, Kind::Update, Kind::Downgrade]);
}

#[test]
fn the_titles_card_says_which_titles_lack_a_date() {
    let bottom_screen = sample("jobs-panel-titles");
    let Bottom::JobPanel(JobPanel { item: Some(titles), .. }) = &bottom_screen.body else { panic!("a titles card") };
    assert_eq!((titles.counts, titles.found, titles.note.as_str()), (Counts::Titles, 67, "2 on NAND"));
    // The note sits beside the tag in muted ink.
    assert!(has(&bottom(&bottom_screen), (90, 38, 120, 16), DARK.muted_text));
}

#[test]
fn an_uninstall_warns_and_shows_an_error_once_failed() {
    let bottom_screen = sample("jobs-panel-uninstall");
    assert_eq!(sweep(&bottom_screen, CONTROLS_Y), [Key::Up, Key::Down, Key::X, Key::Select].map(Touch::Key));
    for name in ["jobs-panel-uninstall-done", "jobs-panel-uninstall-failed"] {
        assert_eq!(sweep(&sample(name), CONTROLS_Y), [Key::Up, Key::Down, Key::X].map(Touch::Key), "{name}");
    }
    let bar = (16, 50, 288, 12);
    assert!(has(&bottom(&bottom_screen), bar, DARK.warning));
    assert!(has(&bottom(&sample("jobs-panel-uninstall-done")), bar, DARK.warning));
    assert!(has(&bottom(&sample("jobs-panel-uninstall-failed")), (16, 50, 288, 12), DARK.error));
    let list = top(&sample_top("jobs-list-uninstall-done"));
    let (x, y, w, h) = SECOND_BAR;
    assert!(has(&list, (x, y, w, h), DARK.error));
}

/// The texts a card draws.
fn drawn_on(bottom_screen: &BottomScreen) -> (Vec<String>, ui::lang::Locale) {
    let mut canvas = Canvas::new(ui::screens::BOTTOM.0, ui::screens::BOTTOM.1);
    canvas.set_language(samples::texts::language());
    record::start();
    ui::screens::draw_bottom(&mut canvas, bottom_screen);
    let texts = record::finish_with_texts().1;
    (texts.into_iter().map(|text| text.text).collect(), canvas.locale())
}

#[test]
fn a_byte_job_card_writes_both_its_amounts_with_their_unit() {
    let mut whole = 0;
    for (name, bottom_screen) in samples::bottoms() {
        let Bottom::JobPanel(JobPanel { item: Some(job), position, .. }) = &bottom_screen.body else { continue };
        if job.counts != Counts::Bytes || job.total == 0 {
            continue;
        }
        let (shown, locale) = drawn_on(&bottom_screen);
        let (done, total) = (size(job.done, locale), size(job.total, locale));
        let both = format!("{done} of {total}");
        assert!(shown.contains(&both) || shown.contains(&done), "{name}: {both} or {done} not among {shown:?}");
        whole += usize::from(shown.contains(&both));
        for text in
            shown.iter().filter(|text| text.starts_with(|first: char| first.is_ascii_digit()) && text != &position)
        {
            let Some((before, after)) = text.split_once(" of ") else { continue };
            assert!(!before.ends_with(|last: char| last.is_ascii_digit()), "{name}: {text} lacks the first unit");
            assert!(!after.ends_with(|last: char| last.is_ascii_digit()), "{name}: {text} lacks the last unit");
        }
    }
    assert!(whole > 0, "no card has room for both amounts");
}

#[test]
fn a_cause_that_answers_with_a_status_keeps_the_status_however_long_the_name() {
    let cases = [
        ("jobs-panel-check-answered", "GitHub answered an error (404)"),
        ("jobs-panel-check-answered-app", "GitHub answered an error (404)"),
        ("jobs-panel-check-answered-host", "(503)"),
        ("jobs-panel-check-answered-long", "(503)"),
    ];
    for (name, ending) in cases {
        let (shown, _) = drawn_on(&sample(name));
        assert!(shown.iter().any(|text| text.ends_with(ending)), "{name}: {ending} not among {shown:?}");
    }
    let (shown, _) = drawn_on(&sample("jobs-panel-check-answered-long"));
    assert!(shown.iter().any(|text| text.starts_with("releases") && text.contains('…')), "{shown:?}");
}

/// No job ends on a sign-in; its advice is long.
fn is_of_a_job(label: Label) -> bool {
    label.key().starts_with("fix_") && label != Label::FixSignIn
}

#[test]
fn every_way_out_fits_its_line_under_an_ended_job() {
    let mut screen = sample("activity-run-failed");
    let mut lost = Vec::new();
    for label in Label::ALL.iter().filter(|label| is_of_a_job(**label)) {
        let advice = capitalized(Language::DEFAULT.text(*label));
        let Bottom::JobPanel(JobPanel { item: Some(job), .. }) = &mut screen.body else { panic!("a job card") };
        job.advice = vec![Line::alone(advice.as_str(), Tone::Plain)];
        record::start();
        bottom(&screen);
        lost.extend(record::finish().into_iter().map(|clip| clip.whole).filter(|whole| *whole == advice));
    }
    assert!(lost.is_empty(), "{lost:?}");
}
