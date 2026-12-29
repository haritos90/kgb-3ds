//! What a job's row says: kind, name, note, words, figures.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::canvas::record::{self, Drawn};
use ui::lang::{Label, Language, capitalized};
use ui::model::*;
use ui::palette::{Palette, Theme, ThemePalette};
use ui::screens::{BOTTOM, draw_bottom, job_words, size};

/// The list's rows on the screen.
const LIST_TOP: i32 = 34;
const LIST_HEIGHT: i32 = 131;
/// Its ends; a last digit may lean a pixel out.
const LIST_ENDS: (i32, i32) = (16, 301);
/// A label's face, past its corner, before its word.
const FACE_X: i32 = 18;
const CUT_MARK: &str = "…";

/// The jobs `screen` lists, and where each starts.
fn shown(screen: &BottomScreen) -> Vec<(i32, &JobLine)> {
    let Bottom::Home(tab) = &screen.body else { return Vec::new() };
    let mut y = LIST_TOP - tab.jobs.shift;
    let place = |line| {
        let top = y;
        y += JobLine::height(line);
        (top, line)
    };
    tab.jobs.lines.iter().map(place).collect()
}

/// What `screen` draws in `theme`, and its canvas.
fn drawn(screen: &BottomScreen, theme: Theme) -> (Canvas, Vec<Drawn>) {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_palette(theme.palette());
    canvas.set_language(samples::texts::language());
    record::start();
    draw_bottom(&mut canvas, screen);
    (canvas, record::finish_with_texts().1)
}

/// The colour that names `kind`.
fn color(colors: &Palette, kind: Kind) -> u32 {
    match kind {
        Kind::Upload | Kind::Replace => colors.upload_job,
        Kind::Download => colors.download_job,
        Kind::Install => colors.install_job,
        Kind::Update => colors.update_job,
        Kind::Check => colors.check_job,
        Kind::Scan => colors.scan_job,
        Kind::Files | Kind::Delete | Kind::Copy | Kind::Move | Kind::Rename | Kind::NewFolder => colors.files_job,
        Kind::Queued => colors.muted_text,
        Kind::Uninstall | Kind::Downgrade => colors.warning,
    }
}

#[test]
fn every_label_is_filled_with_its_kinds_colour_in_every_theme() {
    let mut screen = sample("home-kinds");
    let row = shown(&screen).iter().find_map(|(_, line)| line.job().cloned()).unwrap();
    for theme in Theme::ALL {
        for kinds in Kind::ALL.chunks(6) {
            let lines = kinds.iter().map(|kind| JobLine::Job(JobRow { kind: *kind, ..row.clone() })).collect();
            let Bottom::Home(tab) = &mut screen.body else { panic!("not the first tab") };
            tab.jobs = JobList { lines, shift: 0, offset: 0, ..tab.jobs.clone() };
            let (canvas, _) = drawn(&screen, theme);
            for ((top, _), kind) in shown(&screen).into_iter().zip(kinds) {
                let fill = packed(color(theme.palette(), *kind));
                assert_eq!(canvas.pixel(FACE_X, top + 6), fill, "{theme:?}: {kind:?}");
            }
        }
    }
}

#[test]
fn how_a_job_ended_fills_a_pill_with_its_colour_in_every_theme() {
    let screen = sample("home-ends");
    let rows = shown(&screen);
    let ends: Vec<_> = rows.iter().filter_map(|(top, line)| Some((*top, line.job()?))).collect();
    let tones = [Tone::Good, Tone::Warn, Tone::Bad, Tone::Muted];
    assert!(
        ends.iter().all(|(_, job)| job.is_over) && tones.iter().all(|tone| ends.iter().any(|end| end.1.tone == *tone))
    );
    for theme in Theme::ALL {
        let (canvas, texts) = drawn(&screen, theme);
        for (top, job) in &ends {
            let word = line_texts(&texts, *top, 18).into_iter().find(|text| text.text == job.note).unwrap();
            let face = packed(theme.palette().tone(job.tone));
            for x in [word.x - 2, word.right + 1] {
                assert_eq!(canvas.pixel(x, word.y - 4), face, "{theme:?}: {} at {x}", job.note);
            }
        }
    }
}

#[test]
fn a_running_step_fills_its_bar_as_far_as_its_share_says() {
    let mut screen = sample("home-downloading");
    let theme = Theme::Dark;
    let (_, job) = open(&screen);
    let (share, fill) = (job.share.unwrap(), packed(color(theme.palette(), job.row.kind)));
    assert!(job.row.note.ends_with(&format!(" {share}%")), "{}", job.row.note);
    let filled = |screen: &BottomScreen| {
        let (canvas, _) = drawn(screen, theme);
        let (top, job) = open(screen);
        let rows = (top + 18)..(top + job.height());
        rows.map(|y| (LIST_ENDS.0..LIST_ENDS.1).filter(|x| canvas.pixel(*x, y) == fill).count()).max().unwrap()
    };
    let before = filled(&screen);
    let whole = (LIST_ENDS.1 - LIST_ENDS.0) as usize;
    assert!(before.abs_diff(whole * usize::from(share) / 100) < 6, "{before} of {whole} for {share}%");
    let Bottom::Home(tab) = &mut screen.body else { panic!("not Home") };
    for line in &mut tab.jobs.lines {
        if let JobLine::Open(job) = line {
            (job.done, job.total) = (1, 1);
        }
    }
    assert_eq!(filled(&screen), before, "the share, not the bytes");
}

#[test]
fn a_job_that_waits_for_an_answer_tells_no_time_left() {
    let screen = sample("home-asking");
    let (_, job) = open(&screen);
    assert_eq!((job.stage, job.row.tone, job.left), (Stage::Asking, Tone::Warn, None));
    let (_, texts) = drawn(&screen, Theme::Dark);
    let left = Language::DEFAULT.fill(Label::JobLeft, &["--"]);
    let said: Vec<_> = texts.iter().map(|text| text.text.as_str()).collect();
    assert!(said.contains(&job.row.note.as_str()) && !said.contains(&left.as_str()), "{said:?}");
}

/// The texts drawn on the line that starts at `top`.
fn line_texts(texts: &[Drawn], top: i32, height: i32) -> Vec<&Drawn> {
    let list = LIST_TOP..LIST_TOP + LIST_HEIGHT;
    texts.iter().filter(|text| (top..top + height).contains(&(text.y - 1)) && list.contains(&text.y)).collect()
}

#[test]
fn a_name_keeps_clear_of_its_note_and_every_row_of_the_lists_ends() {
    for language in [Language::DEFAULT, Language::PSEUDO] {
        samples::texts::set_language(language);
        for (name, screen) in samples::bottoms() {
            if screen.prompt.is_some()
                || matches!(&screen.body, Bottom::Home(tab) if tab.picker.is_some() || tab.jobs.motion.is_active())
            {
                continue;
            }
            let (_, texts) = drawn(&screen, Theme::Dark);
            for (top, line) in shown(&screen) {
                let mut row = line_texts(&texts, top, line.height().min(18));
                row.sort_by_key(|text| text.x);
                for text in &row {
                    assert!(
                        text.x >= LIST_ENDS.0 && text.right <= LIST_ENDS.1,
                        "{name} {language:?}: {:?} from {} to {}",
                        text.text,
                        text.x,
                        text.right
                    );
                }
                let touching = row.windows(2).find(|pair| pair[0].right > pair[1].x + 1);
                let said = touching.map(|pair| (&pair[0].text, &pair[1].text));
                assert!(said.is_none(), "{name} {language:?}: {said:?}");
            }
        }
    }
    samples::texts::set_language(Language::DEFAULT);
}

#[test]
fn a_path_shows_its_end_and_a_long_name_leaves_its_version_room() {
    let screen = sample("home-long");
    let (_, texts) = drawn(&screen, Theme::Dark);
    let mut paths = 0;
    for (top, line) in shown(&screen) {
        let Some(job) = line.job() else { continue };
        let row: Vec<&str> = line_texts(&texts, top, 18).iter().map(|text| text.text.as_str()).collect();
        if !job.version.is_empty() {
            let old = job.version.split(' ').next().unwrap();
            assert!(row.iter().any(|text| text.contains(&format!("{CUT_MARK} {old} →"))), "{row:?}");
        }
        if !job.folder.is_empty() {
            let whole = format!("{}{}", job.folder, job.name);
            let tail = row.iter().find_map(|text| text.strip_prefix(CUT_MARK)).expect("a cut path");
            assert!(whole.contains(tail) && row.iter().any(|text| whole.ends_with(text)), "{row:?}");
            paths += 1;
        }
    }
    assert!(paths > 0, "no path in view");
}

#[test]
fn a_finished_install_names_its_title_and_its_versions_and_keeps_half_the_row_for_the_name() {
    let screen = sample("home-installs");
    let (_, texts) = drawn(&screen, Theme::Dark);
    let mut checked = 0;
    for (top, line) in shown(&screen) {
        let Some(job) = line.job() else { continue };
        let mut row = line_texts(&texts, top, 18);
        row.retain(|text| !text.text.is_empty());
        row.sort_by_key(|text| text.x);
        let [_, name, note] = row[..] else { continue };
        let whole = format!("{} {}", job.name, job.version);
        let room = note.x - name.x;
        let title = name.text.strip_suffix(&job.version).unwrap_or(&name.text).trim_end();
        let is_cut = name.text != whole.trim_end();
        assert!(name.text.ends_with(&job.version), "{}", name.text);
        assert!(!is_cut || name.face.width(title) >= room / 2 - 12, "{title} in {room}");
        checked += 1;
    }
    assert!(checked > 3, "{checked} rows in view");
}

/// The open job of `screen`.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn open(screen: &BottomScreen) -> (i32, &JobDetail) {
    let found = shown(screen).into_iter().find_map(|(top, line)| match line {
        JobLine::Open(detail) => Some((top, &**detail)),
        JobLine::Job(_) | JobLine::Section { .. } => None,
    });
    found.unwrap_or_else(|| panic!("no job is open"))
}

#[test]
fn a_job_that_failed_says_why_then_what_to_do_in_place_of_its_bar() {
    for theme in Theme::ALL {
        let (screen, colors) = (sample("home-failed"), theme.palette());
        let (canvas, texts) = drawn(&screen, theme);
        let (top, job) = open(&screen);
        assert!(job.words.len() >= 2 && job.words[0].tone == Tone::Bad);
        for word in &job.words {
            assert!(texts.iter().any(|text| text.text == word.text), "{:?} is not whole", word.text);
        }
        let area = (LIST_ENDS.0, top + 18, 284, 12);
        assert!(pixels(&canvas, area).contains(&packed(colors.error)), "{theme:?}");
        let tracked = pixels(&canvas, area).into_iter().filter(|pixel| *pixel == packed(colors.track)).count();
        let is_told_apart = colors.track != colors.selected_row;
        assert!(!is_told_apart || tracked < 100, "{theme:?}: a bar");
    }
}

/// No job ends on a sign-in.
fn is_of_a_job(label: Label) -> bool {
    label.key().starts_with("fix_") && label != Label::FixSignIn
}

#[test]
fn every_way_out_shows_whole_under_a_long_cause() {
    let shown = sample("home-long-failed");
    let (_, long) = open(&shown);
    let cause = long.words.iter().filter(|word| word.tone == Tone::Bad).cloned().collect::<Vec<_>>();
    assert!(cause.len() > 1, "the cause takes one row");
    for label in Label::ALL.iter().filter(|label| is_of_a_job(**label)) {
        let advice = capitalized(Language::DEFAULT.text(*label));
        let rows = job_words(&[Line::new(advice.as_str(), Tone::Plain)]);
        let detail = JobDetail { words: cause.iter().cloned().chain(rows.clone()).collect(), ..long.clone() };
        assert!(detail.height() <= LIST_HEIGHT, "{label:?} is taller than the list");
        let mut screen = shown.clone();
        let Bottom::Home(tab) = &mut screen.body else { panic!("not the first tab") };
        let height = detail.height();
        tab.jobs =
            JobList { lines: vec![JobLine::Open(Box::new(detail))], shift: 0, offset: 0, height, ..tab.jobs.clone() };
        record::start();
        bottom(&screen);
        let (clips, texts) = record::finish_with_texts();
        assert!(rows.iter().all(|row| texts.iter().any(|text| text.text == row.text)), "{label:?}");
        assert!(!clips.iter().any(|clip| rows.iter().any(|row| row.text == clip.whole)), "{label:?} is cut");
    }
}

#[test]
fn figures_stand_apart_and_both_amounts_keep_their_unit() {
    let mut whole = 0;
    for language in [Language::DEFAULT, Language::PSEUDO] {
        samples::texts::set_language(language);
        for (name, screen) in samples::bottoms() {
            let is_open = |(_, line): &(i32, &JobLine)| matches!(line, JobLine::Open(_));
            if screen.prompt.is_some() || !shown(&screen).iter().any(is_open) {
                continue;
            }
            if matches!(&screen.body, Bottom::Home(tab) if tab.picker.is_some() || tab.jobs.motion.is_active()) {
                continue;
            }
            let (canvas, texts) = drawn(&screen, Theme::Dark);
            let (top, job) = open(&screen);
            let mut line = line_texts(&texts, top + job.height() - 14, 14);
            line.sort_by_key(|text| text.x);
            let apart = line.windows(2).all(|pair| pair[1].x - pair[0].right >= 4);
            let said: Vec<&str> = line.iter().map(|text| text.text.as_str()).collect();
            assert!(apart && line.iter().all(|text| text.right <= LIST_ENDS.1), "{name} {language:?}: {said:?}");
            if job.counts == Counts::Bytes && job.total > 0 && language == Language::DEFAULT {
                let (done, total) = (size(job.done, canvas.locale()), size(job.total, canvas.locale()));
                let both = format!("{done}/{total}");
                let first = &line[0].text;
                assert!(*first == both || *first == done || *first == total, "{name}: {first}");
                whole += usize::from(*first == both);
            }
        }
    }
    samples::texts::set_language(Language::DEFAULT);
    assert!(whole > 2, "{whole} jobs with both amounts");
}

#[test]
fn a_running_scan_says_what_it_found_and_a_finished_job_when_it_ended() {
    let said = |name: &str| {
        let texts = drawn(&sample(name), Theme::Dark).1;
        texts.into_iter().map(|text| text.text).collect::<Vec<_>>()
    };
    let scan = said("home-scan");
    assert!(scan.iter().any(|text| text == "Found 13") && scan.iter().any(|text| text.contains("1,240")), "{scan:?}");
    let done = said("home-done");
    assert!(done.contains(&"14:02".into()) && done.iter().any(|text| text.starts_with("Took ")), "{done:?}");
}
