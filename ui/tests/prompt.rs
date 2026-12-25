//! Prompts size their buttons by label and wrap their lines.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failure here stops the run")]

mod support;
#[path = "../../tools/tsv.rs"]
#[expect(dead_code, clippy::panic, clippy::print_stdout, reason = "build table helper")]
mod tsv;

use server::loader::Flaw;
use server::retroarch::System;
use support::*;
use ui::canvas::record::{self, Clip, Drawn};
use ui::font::{BODY, BOLD};
use ui::lang::FaceName;
use ui::model::*;
use ui::screens::{BOTTOM, PROMPT_LINE_ROWS, SHEET_LINE_ROWS, address_lines};
use ui::{Label, Language};

/// The least a badge and gaps take.
const BADGE_AND_GAPS: i32 = 28;
/// Room of a line of text.
const LINE_ROOM: i32 = 260;
const ROW_Y: i32 = 163;
/// Where the tabs begin, below a prompt's card.
const TABS_TOP: i32 = 199;
/// A choice's height, and its mark.
const ROW_HEIGHT: usize = 20;
const MARK_LEFT: i32 = 32;
const MARK_SIDE: i32 = 12;
/// A plain card's top with two rows; a row's pitch.
const PLAIN_TOP: i32 = 46;
const ROW_PITCH: i32 = 16;

fn asking(cancel: &str, confirm: &str) -> BottomScreen {
    let mut bottom_screen = sample("nand-enable");
    let prompt = std::sync::Arc::make_mut(bottom_screen.prompt.as_mut().unwrap());
    prompt.cancel.label = cancel.to_string();
    prompt.confirm = Some(Command::new(Key::X, confirm.to_string()));
    bottom_screen
}

/// Where the button of `key` starts and ends.
fn span(bottom_screen: &BottomScreen, key: Key) -> (i32, i32) {
    let xs: Vec<i32> = (0..320).filter(|x| touch(bottom_screen, *x, ROW_Y) == Some(Touch::Key(key))).collect();
    (*xs.first().expect("a button"), *xs.last().unwrap() + 1)
}

#[test]
fn a_confirm_button_grows_to_its_label() {
    for label in
        ["nand_enable", "nand_continue"].map(|key| Label::ALL.iter().copied().find(|known| known.key() == key).unwrap())
    {
        let text = Language::DEFAULT.text(label);
        let bottom_screen = asking("Go back", text);
        let ((from, to), (cancel_from, cancel_to)) = (span(&bottom_screen, Key::X), span(&bottom_screen, Key::B));
        assert!(to - from >= BOLD.width(text) + BADGE_AND_GAPS, "{text} is cut");
        assert!(cancel_to - cancel_from >= BOLD.width("Go back") + BADGE_AND_GAPS);
        assert_eq!((cancel_from, to, from - cancel_to), (30, 290, 8));
    }
}

#[test]
fn no_bold_label_of_the_table_is_cut_as_a_confirm_button() {
    for label in Label::ALL.iter().copied().filter(|known| known.face_name() == FaceName::Bold && known.px() <= 150) {
        // A counted text has two forms, one and more.
        for form in Language::DEFAULT.text(label).split('|') {
            let text = form.replace("{}", "");
            let (from, to) = span(&asking("Go back", &text), Key::X);
            assert!(to - from >= BOLD.width(&text) + BADGE_AND_GAPS, "{text} is cut");
        }
    }
}

#[test]
fn labels_that_fit_keep_two_equal_buttons() {
    let bottom_screen = asking("Keep", "Uninstall");
    assert_eq!((span(&bottom_screen, Key::B), span(&bottom_screen, Key::X)), ((30, 156), (164, 290)));
}

#[test]
fn a_long_cancel_label_keeps_its_room() {
    let bottom_screen = asking("Leave everything as it was", "Go");
    let ((_, cancel_to), (from, to)) = (span(&bottom_screen, Key::B), span(&bottom_screen, Key::X));
    assert!(cancel_to > 156 && to == 290 && from == cancel_to + 8);
}

fn lines(bottom_screen: &mut BottomScreen, text: &[&str]) {
    std::sync::Arc::make_mut(bottom_screen.prompt.as_mut().unwrap()).lines =
        text.iter().map(|row| Line::new(*row, Tone::Plain)).collect();
}

#[test]
fn a_long_line_breaks_at_a_space_onto_a_second_row() {
    let mut bottom_screen = sample("nand-enable");
    lines(&mut bottom_screen, &["Short"]);
    assert_plain(&bottom(&bottom_screen), (30, 125, 260, 14), SHEET);
    lines(&mut bottom_screen, &["Changes to NAND can stop the console from starting"]);
    let canvas = bottom(&bottom_screen);
    assert!(pixels(&canvas, (30, 125, 260, 14)).iter().any(|pixel| *pixel != packed(SHEET)));
    assert_plain(&canvas, (291, 109, 12, 36), SHEET);
}

const WORDS: &str = "Words that go on and on and on past the end ";

#[test]
fn a_line_without_a_space_stays_clipped() {
    let mut bottom_screen = sample("nand-enable");
    lines(&mut bottom_screen, &[&"W".repeat(60)]);
    assert_plain(&bottom(&bottom_screen), (30, 125, 260, 14), SHEET);
}

/// Pen heights of the texts that join to `line`.
fn drawn_whole(texts: &[Drawn], line: &str) -> Option<Vec<i32>> {
    let texts: Vec<&Drawn> = texts.iter().filter(|text| !text.text.is_empty()).collect();
    (0..texts.len()).find_map(|first| {
        let (mut joined, mut heights) = (String::new(), Vec::new());
        for text in &texts[first..] {
            joined = if joined.is_empty() { text.text.clone() } else { format!("{joined} {}", text.text) };
            heights.push(text.y);
            if joined == line {
                return Some(heights);
            }
            if !line.starts_with(&joined) {
                break;
            }
        }
        None
    })
}

/// Letters of a link's name that its row always shows.
const LINK_END: usize = 4;

/// Pen heights of a line drawn whole; links may shorten.
fn line_rows(texts: &[Drawn], line: &Line) -> Option<Vec<i32>> {
    if line.host.is_none() && !line.is_path {
        return drawn_whole(texts, &line.text);
    }
    let end: Vec<char> = line.text.chars().rev().take(LINK_END).collect();
    let end: String = end.into_iter().rev().collect();
    // A link and a path keep their ends.
    let kept = |text: &&Drawn| text.text.ends_with(&end) && (line.is_path || text.text.contains('/'));
    texts.iter().find(kept).map(|text| vec![text.y])
}

fn drawn(bottom_screen: &BottomScreen) -> (Vec<Clip>, Vec<Drawn>) {
    record::start();
    let _ = bottom(bottom_screen);
    record::finish_with_texts()
}

#[test]
fn a_long_line_wraps_whole_over_up_to_the_most_rows() {
    let mut bottom_screen = sample("nand-enable");
    let (short, long) = (WORDS.repeat(2), WORDS.repeat(8));
    let (short, long) = (short.trim_end(), long.trim_end());
    lines(&mut bottom_screen, &[short]);
    let (clips, texts) = drawn(&bottom_screen);
    assert_eq!((drawn_whole(&texts, short).map(|rows| rows.len()), clips.len()), (Some(3), 0));
    lines(&mut bottom_screen, &[long]);
    let (clips, texts) = drawn(&bottom_screen);
    let rows = texts.iter().filter(|text| !text.text.is_empty() && long.contains(text.text.trim_end_matches('…')));
    let rows = rows.count();
    assert_eq!((rows, clips.len()), (SHEET_LINE_ROWS, 1), "the last row ends in an ellipsis");
}

#[test]
fn rows_past_the_most_stay_out() {
    let mut bottom_screen = sample("nand-enable");
    let words = WORDS.repeat(3);
    lines(&mut bottom_screen, &[&words, &words]);
    let two = bottom(&bottom_screen);
    lines(&mut bottom_screen, &[&words, &words, &words]);
    assert_same(&two, &bottom(&bottom_screen), (0, 0, 320, 240));
}

#[test]
fn each_row_past_two_lifts_the_plain_card_one_pitch() {
    let mut bottom_screen = sample("nand-enable");
    let mut edge = |rows: usize| {
        lines(&mut bottom_screen, &vec!["Words that go on and on"; rows]);
        let canvas = bottom(&bottom_screen);
        (0..=PLAIN_TOP).find(|y| pixels(&canvas, (20, *y, 6, 1)).iter().all(|pixel| *pixel == packed(SHEET)))
    };
    assert_eq!((edge(1), edge(2)), (None, None));
    let inside = |top: i32| Some(top + 2);
    assert_eq!((edge(3), edge(4)), (inside(PLAIN_TOP - ROW_PITCH), inside(PLAIN_TOP - 2 * ROW_PITCH)));
}

#[test]
fn a_prompt_past_the_plain_cards_rows_takes_the_sheet_and_shows_them_all() {
    for (name, rows) in [("nand-enable", SHEET_LINE_ROWS), ("browse-ask-rows-facts", PROMPT_LINE_ROWS)] {
        let mut bottom_screen = sample(name);
        let texts: Vec<String> = (1..=rows + 1).map(|n| format!("Row number {n} of the long list")).collect();
        let words: Vec<&str> = texts.iter().map(String::as_str).collect();
        lines(&mut bottom_screen, &words[..rows]);
        let (clips, seen) = drawn(&bottom_screen);
        let heights: Vec<usize> = words[..rows].iter().map(|line| drawn_whole(&seen, line).unwrap().len()).collect();
        assert_eq!((heights, clips.len()), (vec![1; rows], 0), "{name}: every row shows");
        lines(&mut bottom_screen, &words);
        let (_, seen) = drawn(&bottom_screen);
        assert!(drawn_whole(&seen, words[rows]).is_none(), "{name}: no row past the most");
    }
}

#[test]
fn facts_leave_a_sheet_four_rows_with_or_without_an_icon() {
    let long = WORDS.repeat(8);
    for name in ["browse-ask-rows-facts", "browse-ask-rows-icon-three"] {
        let mut bottom_screen = sample(name);
        lines(&mut bottom_screen, &[long.trim_end()]);
        let (clips, texts) = drawn(&bottom_screen);
        let shown = texts.iter().filter(|text| !text.text.is_empty() && long.contains(text.text.trim_end_matches('…')));
        assert_eq!((shown.count(), clips.len()), (PROMPT_LINE_ROWS, 1), "{name}");
    }
}

#[test]
fn a_card_with_an_icon_and_many_rows_stays_on_the_screen() {
    let names = [
        "browse-ask-rows-icon-three",
        "browse-ask-rows-icon-four-facts",
        "titles-panel-file-launch-busy",
        "titles-panel-file-launch-busy-no-icon",
    ];
    for name in names {
        let canvas = bottom(&sample(name));
        assert!(pixels(&canvas, (20, 0, 6, 4)).iter().all(|pixel| *pixel != packed(SHEET)), "{name}");
        assert!(pixels(&canvas, (20, TABS_TOP, 6, 4)).iter().all(|pixel| *pixel != packed(SHEET)), "{name}");
        assert!(pixels(&canvas, (20, TABS_TOP - 8, 6, 4)).iter().any(|pixel| *pixel == packed(SHEET)), "{name}");
    }
}

#[test]
fn a_3dsx_launch_question_takes_three_rows_and_the_jobs_warning_two_more() {
    let cases = [
        ("titles-panel-file-launch", vec![2, 1]),
        ("titles-panel-file-launch-busy", vec![2, 1, 1, 1]),
        ("titles-panel-file-launch-busy-no-icon", vec![2, 1, 1, 1]),
    ];
    for (name, expected) in cases {
        let screen = sample(name);
        let (_, texts) = drawn(&screen);
        let prompt = screen.prompt.unwrap();
        let rows: Vec<usize> = prompt.lines.iter().map(|line| drawn_whole(&texts, &line.text).unwrap().len()).collect();
        assert_eq!(rows, expected, "{name}");
    }
}

#[test]
fn every_core_name_fits_every_line_that_names_it() {
    let names: Vec<&str> = System::ALL.into_iter().flat_map(System::cores).map(|core| core.name).collect();
    let mut screen = sample("titles-panel-retro-launch");
    for label in [Label::PromptLaunchCore, Label::PromptLaunchCoreAlone, Label::PromptCoreMissingFix] {
        for name in &names {
            let line = Language::DEFAULT.fill(label, &[name]);
            lines(&mut screen, &[&line]);
            let rows = drawn_whole(&drawn(&screen).1, &line).unwrap_or_default().len() as i32;
            assert!((1..=label.px() / LINE_ROOM).contains(&rows), "{line}: {rows} rows ({} px)", BODY.width(&line));
        }
    }
    let longest = names.iter().max_by_key(|name| BODY.width(name)).unwrap();
    let shown = &sample("titles-panel-retro-launch-longest-core").prompt.unwrap().lines[0].text;
    assert!(shown.ends_with(longest), "the sample shows the longest: {longest}");
}

/// A broken file's error line, as the refusal writes it.
fn error_line(flaw: Flaw) -> String {
    let language = Language::DEFAULT;
    language.fill(Label::PromptBrokenLine, &[flaw.code(), language.text(flaw.words())])
}

#[test]
fn every_error_line_of_a_broken_file_fits_one_row() {
    let widths: Vec<i32> = Flaw::ALL.map(|flaw| BODY.width(&error_line(flaw))).to_vec();
    assert!(widths.iter().all(|width| *width <= LINE_ROOM), "{widths:?}");
    let (shortest, longest) = (widths.iter().min().unwrap(), widths.iter().max().unwrap());
    assert_eq!((widths[1], widths[3]), (*shortest, *longest), "the samples show the shortest and the longest");
}

#[test]
fn the_refusal_of_a_broken_file_shows_both_lines_whole_on_a_row_each() {
    let cases = [
        ("titles-panel-file-broken-2", "3DSX-2 · Not a 3DSX file"),
        ("titles-panel-file-broken-4", "3DSX-4 · Ends inside its relocation counts"),
    ];
    for (name, error) in cases {
        let screen = sample(name);
        let prompt = screen.prompt.clone().unwrap();
        let words: Vec<&str> = prompt.lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(words, ["This .3dsx homebrew is broken:", error], "{name}");
        assert!(prompt.confirm.is_none() && prompt.facts.is_empty(), "{name}: it only goes back");
        let (clips, texts) = drawn(&screen);
        let rows: Vec<usize> = words.iter().map(|line| drawn_whole(&texts, line).unwrap().len()).collect();
        let lost =
            clips.iter().filter(|clip| !clip.whole.is_empty() && words.iter().any(|line| line.contains(&clip.whole)));
        assert_eq!((rows, lost.count()), (vec![1, 1], 0), "{name}");
    }
}

/// Rows a longer language loses, as the clipping tests list.
fn listed_rows() -> Vec<String> {
    tsv::read("tests/longer_language.tsv").1.into_iter().map(|row| row.cells[0].clone()).collect()
}

#[test]
fn no_prompt_loses_the_end_of_a_line_or_passes_the_most_rows() {
    let listed = listed_rows();
    for language in Language::ALL.into_iter().chain([Language::PSEUDO]) {
        samples::texts::set_language(language);
        for (name, screen) in samples::bottoms() {
            let Some(prompt) = &screen.prompt else { continue };
            let (_, texts) = drawn(&screen);
            let is_listed = |line: &str| {
                language == Language::PSEUDO
                    && rows::of(line, language).is_some_and(|key| listed.iter().any(|row| row == key))
            };
            let lost: Vec<&str> = (prompt.lines.iter())
                .filter(|line| !line.text.is_empty() && !is_listed(&line.text) && line_rows(&texts, line).is_none())
                .map(|line| line.text.as_str())
                .collect();
            assert!(lost.is_empty(), "{language:?} {name}: {lost:?} lose their end");
            let mut rows: Vec<i32> = (prompt.lines.iter())
                .filter(|line| !line.text.is_empty())
                .flat_map(|line| line_rows(&texts, line).unwrap_or_default())
                .collect();
            rows.sort_unstable();
            rows.dedup();
            assert!(rows.len() <= SHEET_LINE_ROWS, "{language:?} {name}: {} rows pass the most", rows.len());
        }
    }
}

/// A host as long as names go: 253 letters.
fn longest_host() -> String {
    let labels = ["w".repeat(63), "m".repeat(63), "w".repeat(63), "m".repeat(49)];
    format!("{}.example.com", labels.join("."))
}

#[test]
fn a_link_shows_the_last_two_labels_of_its_host() {
    let longest = longest_host();
    assert_eq!(longest.len(), 253);
    let hosts = ["files.example.com", "a-rather-long-mirror-name.cdn.example.com", longest.as_str(), "192.168.1.77"];
    for language in [Language::DEFAULT, Language::PSEUDO] {
        samples::texts::set_language(language);
        for host in hosts {
            let mut bottom_screen = sample("home-link-question");
            std::sync::Arc::make_mut(bottom_screen.prompt.as_mut().unwrap()).lines =
                vec![Line::link(host, ""), Line::link(host, "lantern-quest.cia")];
            record::start();
            bottom(&bottom_screen);
            let (clips, drawn) = record::finish_with_texts();
            let is_shortened = clips.iter().all(|clip| clip.loss == record::Loss::Shortened);
            assert!(is_shortened, "{language:?} {host}: {clips:?}");
            let labels: Vec<&str> = host.rsplitn(3, '.').take(2).collect();
            let end = format!("{}.{}", labels[1], labels[0]);
            let rows: Vec<_> = drawn.iter().filter(|text| text.text.contains(&end)).collect();
            assert_eq!(
                rows.len(),
                2,
                "{language:?} {host}: {:?}",
                drawn.iter().map(|text| &text.text).collect::<Vec<_>>()
            );
            let is_inside = rows.iter().all(|row| row.x >= 0 && row.right <= BOTTOM.0);
            assert!(is_inside, "{language:?} {host}: off the screen");
        }
    }
    samples::texts::set_language(Language::DEFAULT);
}

#[test]
fn a_tall_sheet_covers_the_title_behind_it() {
    let canvas = bottom(&sample("browse-ask-extract-long"));
    assert_plain(&canvas, (20, 6, 260, 4), SHEET);
    let bottom_screen = sample("browse-ask-extract-long");
    assert_eq!(touch(&bottom_screen, 60, 180), Some(Touch::Key(Key::B)));
    assert_eq!(touch(&bottom_screen, 260, 180), Some(Touch::Key(Key::Y)));
}

#[test]
fn no_sample_question_is_answered_with_a() {
    // The app moves every answer from A to Y.
    for (name, bottom_screen) in samples::bottoms() {
        let confirm = bottom_screen.prompt.as_ref().and_then(|prompt| prompt.confirm.as_ref());
        assert!(confirm.is_none_or(|own| own.key != Key::A), "{name}");
    }
}

/// The row under a finger at each height, top down.
fn rows_under(bottom_screen: &BottomScreen) -> Vec<usize> {
    let row = |y| if let Some(Touch::Row(row)) = touch(bottom_screen, 160, y) { Some(row) } else { None };
    (0..BOTTOM.1).filter_map(row).collect()
}

/// The rows taps find in the sheet, top down.
fn tapped_rows(name: &str) -> Vec<usize> {
    let mut rows = rows_under(&sample(name));
    rows.dedup();
    rows
}

/// Sample `name` with `count` copies of its first choice, the pad on `cursor`.
fn listing(name: &str, count: usize, cursor: usize) -> BottomScreen {
    let mut screen = sample(name);
    let prompt = std::sync::Arc::make_mut(screen.prompt.as_mut().unwrap());
    let row = Choice { is_enabled: true, ..prompt.choices[0].clone() };
    (prompt.choices, prompt.cursor) = (vec![row; count], cursor);
    screen
}

#[test]
fn a_list_covers_the_tabs_before_it_scrolls_and_every_row_can_be_reached() {
    // The store's scripts, then the parts that an uninstall ticks.
    for name in ["store-run", "titles-panel-uninstall"] {
        let shown = |count, cursor| {
            let mut rows = rows_under(&listing(name, count, cursor));
            assert!(rows.chunk_by(|one, other| one == other).all(|row| row.len() >= ROW_HEIGHT), "{name} {count}");
            rows.dedup();
            rows
        };
        assert_eq!((shown(4, 0).len(), shown(5, 0).len()), (4, 5), "{name}");
        let (first, last) = (shown(12, 0), shown(12, 11));
        assert!(first.len() >= 5 && first[0] == 0 && last.last() == Some(&11), "{name}: {first:?} {last:?}");
        for cursor in 0..12 {
            let screen = listing(name, 12, cursor);
            assert!(rows_under(&screen).contains(&cursor), "{name} {cursor}");
            assert!((0..BOTTOM.1).any(|y| sweep(&screen, y).contains(&Touch::Key(Key::Y))), "{name} {cursor}");
        }
    }
}

#[test]
fn ticks_among_picks_keep_a_box_and_the_pad_chooses_nothing() {
    let screen = sample("store-run-add-ons");
    let prompt = screen.prompt.as_ref().unwrap();
    assert!(!prompt.is_picked_by_pad() && sample("store-run").prompt.unwrap().is_picked_by_pad());
    assert_eq!((prompt.picks().len(), prompt.ticks().len(), prompt.choice_buttons().len()), (7, 0, 0));
    // A box fills its corners, a dot leaves them.
    let canvas = bottom(&screen);
    let rows = rows_under(&screen);
    let tops: Vec<i32> = (0..BOTTOM.1).filter(|y| matches!(touch(&screen, 160, *y), Some(Touch::Row(_)))).collect();
    let mark = |row: usize| {
        let top = tops[rows.iter().position(|own| *own == row).unwrap()];
        pixels(&canvas, (MARK_LEFT, top + (ROW_HEIGHT as i32 - MARK_SIDE) / 2 + 1, 2, 2))
    };
    assert_ne!(mark(1), mark(2));
    assert_eq!(mark(2), mark(4), "both ticked");
}

#[test]
fn a_tap_picks_the_row_it_lands_on_counted_from_the_first_of_all() {
    assert_eq!(tapped_rows("store-run"), [0, 1]);
    assert_eq!(tapped_rows("store-run-one"), [0]);
    // Six scripts, the pad on the fourth; two warnings take a row's place.
    assert_eq!(tapped_rows("store-run-many"), [1, 2, 3, 4]);
}

#[test]
fn a_sheet_of_picks_shows_every_line_it_was_given() {
    for (name, screen) in samples::bottoms() {
        let Some(prompt) = screen.prompt.as_ref().filter(|prompt| !prompt.picks().is_empty()) else { continue };
        assert!(prompt.ticks().is_empty() && prompt.choice_buttons().is_empty(), "{name}");
        let drawn = drawn(&screen).1;
        for line in &prompt.lines {
            let start: String = line.text.chars().take(12).collect();
            assert!(drawn.iter().any(|text| text.text.starts_with(&start)), "{name} leaves out {}", line.text);
        }
    }
}

#[test]
fn the_card_keeps_its_place_whichever_script_the_pad_is_on() {
    let first = sample("store-run");
    let mut second = sample("store-run");
    let prompt = std::sync::Arc::make_mut(second.prompt.as_mut().unwrap());
    (prompt.cursor, prompt.lines) = (1, vec![Line::alone("one line", Tone::Plain)]);
    assert_eq!(span(&first, Key::Y), span(&second, Key::Y));
}

/// The rows `address_lines` gives, each within the card.
fn address_rows(address: &str) -> Vec<String> {
    let rows: Vec<String> = address_lines(address).into_iter().filter_map(|line| line.host).collect();
    assert!((1..=4).contains(&rows.len()) && rows.iter().all(|row| BODY.width(row) <= LINE_ROOM), "{rows:?}");
    rows
}

#[test]
fn an_address_that_fits_four_rows_is_whole() {
    assert_eq!(address_rows("apps.example.com/shelf.unistore"), ["apps.example.com/shelf.unistore"]);
    let raw = "raw.example.com/mira-alder/harbor-shelf/main/stores/harbor-shelf.unistore";
    let rows = ["raw.example.com/mira-alder/", "harbor-shelf/main/stores/", "harbor-shelf.unistore"];
    assert_eq!((address_rows(raw), rows.concat()), (rows.map(Into::into).into(), raw.to_string()));
}

#[test]
fn a_longer_address_loses_its_middle_and_keeps_both_ends() {
    let path = "some-part/".repeat(40);
    let rows = address_rows(&format!("raw.example.com/mira-alder/{path}harbor-shelf.unistore?…"));
    assert!(rows.len() == 4 && rows[0].starts_with("raw.example.com/mira-alder/"), "{rows:?}");
    assert!(rows[3].starts_with('…') && rows[3].ends_with("/harbor-shelf.unistore?…"), "{rows:?}");
    // One part alone is cut as well.
    let rows = address_rows(&format!("raw.example.com/{}.unistore", "a".repeat(400)));
    assert!(rows[0].starts_with("raw.example.com/") && rows[3].ends_with("a.unistore"), "{rows:?}");
}

#[test]
fn a_host_too_long_shows_its_end() {
    let rows = address_rows(&format!("apps.example.com.{}evil.example.org/mira/shelf.unistore", "a.".repeat(100)));
    assert!(rows[0].starts_with('…') && rows.concat().ends_with("evil.example.org/mira/shelf.unistore"), "{rows:?}");
}
