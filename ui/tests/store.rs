//! The tab bar's slots, and the Store's sections.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::canvas::record;
use ui::font::SMALL;
use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Focus, Held, Key, Standing, StoreFilter, StoreItem, StoreSection, Tab, Top, TopScreen, Touch,
};
use ui::palette::{DARK, Theme, ThemePalette};
use ui::screens::{BOTTOM, draw_bottom, draw_top, redraw_bottom, store_chips_rest, store_pills_rest};
use ui::{Canvas, Language};

/// A row of the bar clear of icons and names.
const BAR_ROW: i32 = 224;
/// A row's mark, and the region at its right.
const MARK_LEFT: i32 = 8;
const MARK_SIDE: i32 = 12;
const REGION: (i32, i32) = (362, 26);
/// The list's first row, and each row's height.
const LIST_TOP: i32 = 51;
const ROW_HEIGHT: i32 = 20;
/// The check's left edge in a menu row.
const CHECK_LEFT: i32 = 272;
/// The first menu row, and the rows' pitch.
const MENU_TOP: i32 = 32;
const MENU_PITCH: i32 = 28;

fn store_bottoms() -> Vec<(&'static str, BottomScreen)> {
    samples::bottoms().into_iter().filter(|(_, screen)| screen.tab == Tab::Store).collect()
}

fn store_tops() -> Vec<(&'static str, TopScreen)> {
    samples::tops().into_iter().filter(|(_, screen)| matches!(screen.body, Top::Store(_))).collect()
}

#[test]
fn seven_tabs_take_slots_of_46_and_45_px() {
    let screen = sample("store-panel");
    let found: Vec<Touch> = (0..BOTTOM.0).map(|x| touch(&screen, x, BAR_ROW).unwrap()).collect();
    let widths = Tab::ALL.map(|tab| found.iter().filter(|each| **each == Touch::Tab(tab)).count());
    assert_eq!(widths, [46, 46, 46, 46, 46, 45, 45]);
    assert_eq!(widths.iter().sum::<usize>(), found.len());
    assert_ne!(touch(&screen, 10, 201), Some(Touch::Tab(Tab::Home)));
    assert_eq!(touch(&screen, 10, 202), Some(Touch::Tab(Tab::Home)));
}

#[test]
fn every_store_page_answers_the_tabs_in_the_bars_order_and_no_sheet_does() {
    for (name, screen) in store_bottoms() {
        let found: Vec<Option<Touch>> = TAB_MIDDLES.iter().map(|x| touch(&screen, *x, BAR_ROW)).collect();
        let is_asked = screen.prompt.is_some();
        assert_eq!(found, Tab::ALL.map(|tab| (!is_asked).then_some(Touch::Tab(tab))), "{name}");
    }
}

#[test]
fn no_tab_name_is_cut_or_shrunk_in_any_theme() {
    for language in Language::ALL {
        samples::texts::set_language(language);
        for theme in Theme::ALL {
            for tab in Tab::ALL {
                let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
                canvas.set_palette(theme.palette());
                canvas.set_language(language);
                record::start();
                draw_bottom(&mut canvas, &BottomScreen { tab, ..sample("store-panel-empty") });
                let lost = record::finish();
                assert!(lost.is_empty(), "{language:?} {theme:?} {tab:?}: {:?}", lost.first().map(|clip| &clip.whole));
            }
        }
    }
    samples::texts::set_language(Language::DEFAULT);
    // At full size: a longer name takes a smaller face.
    let names = [
        Label::TabHome,
        Label::TabActivity,
        Label::TabTitles,
        Label::TabFiles,
        Label::TabMusic,
        Label::TabStore,
        Label::TabSystem,
    ];
    for name in names {
        assert!(SMALL.width(Language::DEFAULT.text(name)) <= 45 - 2, "{name:?}");
    }
}

#[test]
fn the_chips_answer_in_each_sections_order_between_the_arrows() {
    for name in ["store-panel", "store-games-card", "store-games-later-card"] {
        let Bottom::StorePanel(panel) = sample(name).body else { panic!("{name} is no Store panel") };
        let mut order = vec![Touch::Key(Key::Left)];
        order.extend((0..StoreFilter::of(panel.section).len()).map(Touch::Filter));
        order.push(Touch::Key(Key::Right));
        assert_eq!(sweep(&sample(name), 150), order, "{name}");
    }
}

/// Every text `screen` draws.
fn words(screen: &TopScreen) -> Vec<String> {
    record::start();
    top(screen);
    record::finish_with_texts().1.into_iter().map(|drawn| drawn.text).collect()
}

#[test]
fn an_empty_play_later_says_why() {
    let language = samples::texts::language();
    let (none, no_match) = (Label::EmptyPlayLater, Label::EmptyNoMatch);
    for (name, said) in [
        ("store-games-later-empty", none),
        ("store-games-later-empty-checking", none),
        ("store-games-later-none", no_match),
        ("store-games-later-narrowed", no_match),
        ("store-games-none", no_match),
        ("store-games-checking", Label::EmptyStoreChecking),
    ] {
        let words = words(&sample_top(name));
        let is_said = |label: Label| words.iter().any(|word| word == language.text(label));
        for label in [none, no_match, Label::EmptyStoreChecking] {
            assert_eq!(is_said(label), label == said, "{name}: {label:?}");
        }
    }
}

#[test]
fn a_filter_shows_its_name_alone_until_it_is_counted() {
    for (name, unread, counted) in [
        ("store-list-reading", ["All", "Installed", "Updates"], "All 0"),
        ("store-games-reading", ["All", "Installed", "Not installed"], "All 0"),
        ("store-list-never", ["All 0", "Installed 0", "Updates 0"], "All"),
    ] {
        let words = words(&sample_top(name));
        assert!(unread.iter().all(|pill| words.iter().any(|word| word == pill)), "{name}: {words:?}");
        assert!(!words.iter().any(|word| word == counted), "{name}: {words:?}");
    }
}

#[test]
fn four_chips_fit_and_the_pills_slide_to_the_chosen_one() {
    let locale = samples::texts::language().locale();
    let sections: [(StoreSection, &[usize]); 2] =
        [(StoreSection::Homebrew, &[410, 12, 3, 7]), (StoreSection::Games, &[9999, 99, 9999, 300])];
    for (section, counts) in sections {
        let rests = |filter: &StoreFilter| {
            let chosen = (section, *filter);
            (store_chips_rest(locale.language, chosen, 0), store_pills_rest(locale, chosen, counts, "", 0))
        };
        let found: Vec<(i32, i32)> = StoreFilter::of(section).iter().map(rests).collect();
        assert!(found.iter().all(|(chips, _)| *chips == 0), "{section:?}: {found:?}");
        assert!(found[0].1 == 0 && found.is_sorted() && found[3].1 > 0, "{section:?}: {found:?}");
    }
}

#[test]
fn a_menu_marks_the_row_or_the_whole_list() {
    for (_, mut screen) in store_tops() {
        for focus in [Focus::Item, Focus::List] {
            screen.body.set_focus(focus);
            let Top::Store(list) = &screen.body else { panic!("not the Store") };
            assert_eq!(list.focus, focus);
        }
    }
}

/// How many pixels of `area` are drawn exactly `color`.
fn inked(canvas: &Canvas, area: Area, color: u32) -> usize {
    pixels(canvas, area).into_iter().filter(|pixel| *pixel == packed(color)).count()
}

/// How far two packed colours lie apart.
fn apart(one: u16, other: u16) -> u32 {
    let channels = |pixel: u16| [(pixel >> 11) << 1, (pixel >> 5) & 63, (pixel & 31) << 1];
    let gaps = channels(one).into_iter().zip(channels(other)).map(|(from, to)| u32::from(from.abs_diff(to)));
    gaps.map(|gap| gap * gap).sum()
}

/// Which of `inks` is nearest to the area's boldest pixel.
fn nearest(canvas: &Canvas, area: Area, ground: u32, inks: [u32; 3]) -> u32 {
    let boldest = pixels(canvas, area).into_iter().max_by_key(|pixel| apart(*pixel, packed(ground))).unwrap();
    inks.into_iter().min_by_key(|ink| apart(boldest, packed(*ink))).unwrap()
}

#[test]
fn marks_name_the_standing_by_section_in_every_theme() {
    for theme in Theme::ALL {
        let colors = theme.palette();
        for name in [
            "store-list",
            "store-list-unlisted",
            "store-games-list",
            "store-games-later",
            "store-games-later-installed",
        ] {
            let screen = sample_top(name);
            let mut canvas = Canvas::new(400, 240);
            canvas.set_palette(colors);
            draw_top(&mut canvas, &screen);
            let Top::Store(list) = &screen.body else { panic!("not the Store") };
            for (i, row) in list.rows.rows.iter().enumerate().filter(|(i, _)| list.rows.cursor != Some(*i)) {
                let top = LIST_TOP + i as i32 * ROW_HEIGHT;
                let area = (MARK_LEFT, top, MARK_SIDE, ROW_HEIGHT);
                let ink = match row.standing {
                    Standing::Installed => Some(colors.success),
                    Standing::Update => Some(colors.warning),
                    Standing::New | Standing::Listed | Standing::Missing => Some(colors.accent),
                    Standing::Absent | Standing::Unknown => None,
                };
                match ink {
                    Some(ink) => {
                        let inks = [colors.success, colors.warning, colors.accent];
                        assert_eq!(nearest(&canvas, area, colors.surface, inks), ink, "{theme:?} {name} row {i}");
                    }
                    None => assert_plain(&canvas, area, colors.surface),
                }
            }
        }
    }
}

/// The checked rows of menu `name`.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn checked(name: &str) -> Vec<usize> {
    let screen = sample(name);
    let Bottom::Menu(menu) = &screen.body else { panic!("{name} is no menu") };
    let canvas = bottom(&screen);
    let is_checked = |row: &usize| {
        let area = (CHECK_LEFT, MENU_TOP + *row as i32 * MENU_PITCH + MENU_PITCH / 2 - 4, MARK_SIDE, 8);
        let ground = canvas.pixel(CHECK_LEFT - 4, area.1);
        pixels(&canvas, area).into_iter().any(|pixel| pixel != ground)
    };
    (0..menu.rows.rows.len()).filter(is_checked).collect()
}

#[test]
fn a_page_of_values_checks_the_one_in_use() {
    for (name, used) in [
        ("store-section-page", 1),
        ("store-games-types", 0),
        ("store-games-genres", 2),
        ("store-games-region-page", 0),
        ("store-games-region-page-moved", 2),
    ] {
        assert_eq!(checked(name), [used], "{name}");
    }
    assert!(checked("store-options").is_empty());
}

#[test]
fn a_games_region_keeps_its_own_column() {
    let canvas = top(&sample_top("store-games-list"));
    let Top::Store(list) = sample_top("store-games-list").body else { panic!("not the Store") };
    for (i, row) in list.rows.rows.iter().enumerate().filter(|(i, _)| list.rows.cursor != Some(*i)) {
        let y = LIST_TOP + i as i32 * ROW_HEIGHT;
        let has_ink = pixels(&canvas, (REGION.0, y, REGION.1, ROW_HEIGHT)).iter().any(|pixel| *pixel != packed(BG));
        assert_eq!(has_ink, !row.region.is_empty(), "row {i}");
        // The gap before the region stays clear.
        assert_plain(&canvas, (REGION.0 - 8, y, 8, ROW_HEIGHT), BG);
    }
    for region in ["JPN", "USA", "EUR"] {
        assert!(SMALL.width(region) <= REGION.1, "{region}");
    }
}

#[test]
fn a_games_card_says_where_it_stands_and_since_when() {
    let shown = |name: &str| {
        let Bottom::StorePanel(panel) = sample(name).body else { panic!("{name} is no Store panel") };
        let Some(StoreItem::Game(game)) = panel.item else { panic!("{name} has no game") };
        record::start();
        bottom(&sample(name));
        let words: Vec<String> = record::finish_with_texts().1.into_iter().map(|drawn| drawn.text).collect();
        (words.contains(&game.title_id), !game.added.is_empty() && words.contains(&game.added))
    };
    assert_eq!(shown("store-games-card"), (false, false));
    assert_eq!(shown("store-games-card-installed"), (true, false));
    assert_eq!(shown("store-games-card-listed"), (false, true));
    assert_eq!(shown("store-games-later-card-missing"), (false, true));
    assert_eq!(shown("store-games-later-card-no-table"), (false, true));
}

#[test]
fn a_slide_draws_the_chips_alone() {
    let shown = sample("store-games-card");
    let mut slid = shown.clone();
    let Bottom::StorePanel(panel) = &mut slid.body else { panic!("not the Store") };
    panel.shift += 3;
    let mut canvas = bottom(&shown);
    assert!(redraw_bottom(&mut canvas, &shown, &slid));
    assert_same(&canvas, &bottom(&slid), (0, 0, 320, 240));
    let Bottom::StorePanel(panel) = &mut slid.body else { panic!("not the Store") };
    panel.position = "1 of 3".into();
    assert!(!redraw_bottom(&mut canvas, &shown, &slid));
}

#[test]
fn the_open_tab_lights_when_touched() {
    let held = BottomScreen { held: Some(Held::Tab(Tab::Store)), ..sample("store-panel") };
    let lit = inked(&bottom(&held), (230, 202, 45, 38), DARK.warning);
    assert!(lit > inked(&bottom(&sample("store-panel")), (230, 202, 45, 38), DARK.warning));
}
