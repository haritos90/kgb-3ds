//! A card's description under its name.
#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

mod support;

use support::{BG, assert_plain, sample, samples};
use ui::Canvas;
use ui::canvas::record::{self, Clip, Drawn, Loss};
use ui::font::TITLE;
use ui::model::{Bottom, BottomScreen};
use ui::screens::{BOTTOM, draw_bottom};

/// Where the header's lines end, before the search button.
const HEADER_END: i32 = 274;
/// A glyph's last column may pass its advance by this.
const OVERHANG: i32 = 1;
/// The header's height, and the gap under it.
const HEADER: i32 = 28;
const GAP: i32 = 4;
/// What the icon file allows: 128 letters.
const MOST: usize = 128;
const SHORT: &str = "A notebook for jotting ideas on the touch screen";

/// What `screen` loses in its header, and every text.
fn drawn(screen: &BottomScreen) -> (Vec<Clip>, Vec<Drawn>) {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_language(samples::texts::language());
    record::start();
    draw_bottom(&mut canvas, screen);
    let (clips, texts) = record::finish_with_texts();
    (clips.into_iter().filter(|clip| clip.top < HEADER).collect(), texts)
}

/// The sample with `edit` applied to its card's title.
fn edited(name: &str, edit: impl FnOnce(&mut ui::model::TitleDetail, &mut String)) -> BottomScreen {
    let mut screen = sample(name);
    if let Bottom::TitlePanel(panel) = &mut screen.body {
        edit(panel.item.as_mut().unwrap(), &mut panel.position);
    }
    screen
}

/// The sample's card with `text` as its description.
fn with(text: &str) -> BottomScreen {
    edited("titles-panel-described", |item, _| item.description = text.to_string())
}

/// The drawn text starting like `text`, under the name.
fn line<'a>(texts: &'a [Drawn], text: &str) -> Option<&'a Drawn> {
    let start: String = text.chars().take(4).collect();
    texts.iter().find(|drawn| drawn.text.starts_with(&start) && drawn.y > 12 && drawn.y < HEADER)
}

/// No cut-off text; at most one ends in an ellipsis.
#[track_caller]
fn assert_whole_or_ellipsis(clips: &[Clip], what: &str) {
    assert!(clips.iter().all(|clip| clip.loss == Loss::Shortened), "{what}: {clips:?}");
    assert!(clips.len() <= 1, "{what}: {clips:?}");
    assert!(clips.iter().all(|clip| clip.shown.ends_with('…')), "{what}: {clips:?}");
}

#[test]
fn a_description_that_fits_shows_whole_under_its_name() {
    let (clips, texts) = drawn(&sample("titles-panel-described"));
    assert!(clips.is_empty(), "{clips:?}");
    let under = line(&texts, SHORT).expect("the description is drawn");
    assert_eq!(under.text, SHORT);
    assert!(under.right <= HEADER_END + OVERHANG, "{}", under.right);
    let name = texts.iter().find(|drawn| drawn.text == "Orbit Notes").unwrap();
    assert!(name.y < under.y && name.x == under.x, "{} {}", name.y, under.y);
}

#[test]
fn a_description_too_long_ends_in_an_ellipsis_at_a_word() {
    let (clips, texts) = drawn(&sample("titles-panel-described-long"));
    let [clip] = clips.as_slice() else { panic!("{clips:?}") };
    assert_eq!(clip.loss, Loss::Shortened);
    let kept = clip.shown.trim_end_matches('…');
    assert!(clip.whole.starts_with(kept) && clip.whole[kept.len()..].starts_with(' '), "{clip:?}");
    let under = line(&texts, kept).expect("the description is drawn");
    assert_eq!(under.text, clip.shown);
    assert!(under.right <= HEADER_END + OVERHANG, "{}", under.right);
    // The line is nearly full.
    assert!(under.right > HEADER_END - 40, "{}", under.right);
}

#[test]
fn a_description_equal_to_the_name_draws_the_name_alone_in_the_large_face() {
    let (clips, texts) = drawn(&sample("titles-panel-described-repeat"));
    assert!(clips.is_empty(), "{clips:?}");
    let name = texts.iter().find(|drawn| drawn.text == "Orbit Notes").unwrap();
    assert!(std::ptr::eq(name.face, TITLE));
    // Only the name stands at the left of the header.
    let at_left = texts.iter().filter(|drawn| drawn.x < 100 && drawn.y < HEADER);
    assert_eq!(at_left.map(|drawn| drawn.text.as_str()).collect::<Vec<_>>(), ["Orbit Notes"]);
}

#[test]
fn latin_descriptions_of_every_length_stay_inside_the_header() {
    let letters: String = ["Wide words and MMM WWW — ", "jotting ideas on the touch screen, "].concat().repeat(4);
    for length in 1..=MOST {
        let text: String = letters.chars().take(length).collect();
        let (clips, texts) = drawn(&with(&text));
        assert_whole_or_ellipsis(&clips, &text);
        let under = line(&texts, &text).unwrap_or_else(|| panic!("{text} is not drawn"));
        assert!(under.right <= HEADER_END + OVERHANG, "{text}: {}", under.right);
    }
}

#[test]
fn wide_text_without_spaces_is_cut_inside_the_header() {
    // The font draws these as its missing-letter mark.
    let runs = [
        "セーブデータを管理するための小さなアプリです。",
        "管理存档的小应用",
        "게임 저장 파일 관리 앱",
        "WWWWWWWWWWWWWWWWWWWWWWWW",
    ];
    for run in runs {
        for length in 1..=MOST {
            let text: String = run.chars().cycle().take(length).collect();
            let (clips, texts) = drawn(&with(&text));
            assert_whole_or_ellipsis(&clips, &text);
            let under = texts.iter().filter(|drawn| drawn.y > 12 && drawn.y < HEADER).map(|drawn| drawn.right).max();
            assert!(under.is_none_or(|right| right <= HEADER_END + OVERHANG), "{text}: {under:?}");
        }
    }
}

#[test]
fn a_wide_note_moves_the_name_but_not_the_description() {
    let screen = edited("titles-panel-described", |_, position| *position = "999 of 999".to_string());
    let (clips, texts) = drawn(&screen);
    assert!(clips.is_empty(), "{clips:?}");
    let name = texts.iter().find(|drawn| drawn.text == "Orbit Notes").unwrap();
    let note = texts.iter().find(|drawn| drawn.text == "999 of 999").unwrap();
    assert!(name.right < note.x, "{} {}", name.right, note.x);
    let under = line(&texts, SHORT).unwrap();
    assert!(under.right <= HEADER_END + OVERHANG && under.y > note.y, "{}", under.right);
}

#[test]
fn a_name_that_takes_two_lines_leaves_the_description_out() {
    let long = "Orbit Notes: the Complete Notebook with every template and all the sticker packs ever made";
    let screen = edited("titles-panel-described", |item, _| item.name = long.to_string());
    let (_, texts) = drawn(&screen);
    assert!(line(&texts, SHORT).is_none());
    assert!(texts.iter().filter(|drawn| drawn.y < HEADER).any(|drawn| drawn.text.starts_with("Orbit Notes: the")));
}

#[test]
fn the_header_keeps_clear_of_the_card_and_the_screen_edge() {
    let names = ["titles-panel-described", "titles-panel-described-long", "titles-panel-described-file"];
    for name in names {
        let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
        canvas.set_language(samples::texts::language());
        draw_bottom(&mut canvas, &sample(name));
        assert_plain(&canvas, (0, HEADER + 1, BOTTOM.0, GAP - 1), BG);
        assert_plain(&canvas, (BOTTOM.0 - 10, 0, 10, HEADER), BG);
    }
}
