//! The tab bar's slots, and the Store's sections.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::canvas::record;
use ui::font::SMALL;
use ui::lang::Label;
use ui::model::{
    AddedList, Bottom, BottomScreen, FactRow, Focus, Held, Key, Standing, StoreFilter, StoreItem, StoreSection, Tab,
    Tone, Top, TopScreen, Touch,
};
use ui::palette::{DARK, Theme, ThemePalette};
use ui::screens::{
    BOTTOM, added_pills_rest, draw_bottom, draw_top, redraw_bottom, redraw_top, store_chips_rest, store_pills_rest,
};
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
    samples::bottoms().into_iter().filter(|(_, screen)| matches!(screen.tab, Tab::Homebrew | Tab::Store)).collect()
}

fn store_tops() -> Vec<(&'static str, TopScreen)> {
    samples::tops().into_iter().filter(|(_, screen)| matches!(screen.body, Top::Store(_))).collect()
}

#[test]
fn seven_tabs_take_equal_slots() {
    let screen = sample("store-panel");
    let found: Vec<Touch> = (0..BOTTOM.0).map(|x| touch(&screen, x, BAR_ROW).unwrap()).collect();
    let widths = Tab::ALL.map(|tab| found.iter().filter(|each| **each == Touch::Tab(tab)).count());
    assert_eq!(widths, [46, 46, 46, 46, 46, 45, 45]);
    assert!(widths.iter().max().unwrap() - widths.iter().min().unwrap() <= 1);
    assert_eq!(widths.iter().sum::<usize>(), found.len());
    let mut order = found.clone();
    order.dedup();
    assert_eq!(order, Tab::ALL.map(Touch::Tab));
    assert_ne!(touch(&screen, 10, 201), Some(Touch::Tab(Tab::Home)));
    assert_eq!(touch(&screen, 10, 202), Some(Touch::Tab(Tab::Home)));
}

#[test]
fn every_store_page_answers_the_tabs_in_the_bars_order_and_no_sheet_does() {
    // Keys take the bar's place, as in Files.
    let has_bar =
        |screen: &BottomScreen| !matches!(screen.body, Bottom::Picture(_) | Bottom::Shot(_) | Bottom::Keyboard(_));
    for (name, screen) in store_bottoms().into_iter().filter(|(_, screen)| has_bar(screen)) {
        let found: Vec<Option<Touch>> = TAB_MIDDLES.iter().map(|x| touch(&screen, *x, BAR_ROW)).collect();
        if screen.prompt.is_some() {
            // A long list's own buttons may lie there.
            assert!(!found.iter().any(|touch| matches!(touch, Some(Touch::Tab(_)))), "{name}");
        } else {
            assert_eq!(found, Tab::ALL.map(|tab| Some(Touch::Tab(tab))), "{name}");
        }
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
    // At full size: each tab's name fits with side padding.
    let names = [
        (Label::TabHome, 46),
        (Label::TabTitles, 46),
        (Label::TabFiles, 46),
        (Label::TabMusic, 46),
        (Label::BarHomebrew, 46),
        (Label::TabStore, 45),
        (Label::TabSystem, 45),
    ];
    for language in Language::ALL {
        for (name, width) in names {
            assert!(SMALL.width(language.text(name)) <= width - 4, "{language:?} {name:?}");
        }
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

/// Every text `draw` puts on its canvas.
fn drawn_words(draw: impl FnOnce() -> Canvas) -> Vec<String> {
    record::start();
    draw();
    record::finish_with_texts().1.into_iter().map(|drawn| drawn.text).collect()
}

fn words(screen: &TopScreen) -> Vec<String> {
    drawn_words(|| top(screen))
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
fn every_chip_fits_and_the_pills_slide_to_the_chosen_one() {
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

#[expect(clippy::panic, reason = "test helper fails the test")]
fn added_list(screen: &TopScreen) -> &AddedList {
    let Top::AddedStore(added) = &screen.body else { panic!("not an added store") };
    added
}

#[test]
fn an_added_store_offers_the_filters_its_file_answers() {
    let filters = StoreFilter::ADDED;
    let chips = (0..filters.len()).map(Touch::Filter);
    let order: Vec<Touch> = [Touch::Key(Key::Left)].into_iter().chain(chips).chain([Touch::Key(Key::Right)]).collect();
    for name in ["store-added-panel", "store-added-panel-refused"] {
        assert_eq!(sweep(&sample(name), 150), order, "{name}");
    }
    let locale = samples::texts::language().locale();
    let rest = |store, filter| added_pills_rest(locale, (store, filter), &[142, 5, 1], "", 0);
    assert!(filters.iter().all(|filter| rest("Harbor Shelf", *filter) == 0));
    // A long name takes no more than its room.
    let long = "Copper Kettle: Games and Tools of the Northern Coast";
    assert_eq!(rest(long, StoreFilter::Updates), rest(&long.repeat(2), StoreFilter::Updates));
}

#[test]
fn an_added_store_names_itself_and_tags_what_homebrew_has() {
    let screen = sample_top("store-added-list");
    let (added, words) = (added_list(&screen), words(&screen));
    assert!(words.contains(&added.store));
    let tagged = added.list.rows.rows.iter().filter(|row| !row.region.is_empty()).count();
    let tag = samples::texts::language().text(Label::StripHomebrew);
    assert_eq!((tagged, words.iter().filter(|word| *word == tag).count()), (1, 1));
}

#[test]
fn an_added_store_says_why_it_shows_no_app() {
    let language = samples::texts::language();
    for (name, said) in [
        ("store-added-list-checking", Label::EmptyStoreChecking),
        ("store-added-list-refused", Label::EmptyStoreFailed),
        ("store-added-list-empty", Label::EmptyAddedStore),
        ("store-added-list-none", Label::EmptyNoApps),
    ] {
        assert!(words(&sample_top(name)).iter().any(|word| word == language.text(said)), "{name}");
    }
    let Bottom::AddedStore(panel) = sample("store-added-panel-refused").body else { panic!("not an added store") };
    let words = drawn_words(|| bottom(&sample("store-added-panel-refused")));
    assert!([panel.store.name, panel.store.cause, panel.store.advice].iter().all(|said| words.contains(said)));
}

#[test]
fn a_full_section_page_adds_no_store() {
    let last = |name: &str| touch(&sample(name), 100, MENU_TOP + 5 * MENU_PITCH + MENU_PITCH / 2);
    assert_eq!(last("store-added-sections-full"), Some(Touch::Row(5)));
    assert_eq!(last("store-added-sections-full-end"), None);
}

#[test]
fn an_added_stores_rows_and_chips_draw_alone() {
    let shown = sample_top("store-added-list");
    let mut next = shown.clone();
    next.body.set_focus(Focus::None);
    let Top::AddedStore(added) = &mut next.body else { panic!("not an added store") };
    added.list.rows.cursor = Some(5);
    let mut canvas = top(&shown);
    assert!(redraw_top(&mut canvas, &shown, &next));
    assert_same(&canvas, &top(&next), (0, 0, 400, 240));
    let Top::AddedStore(added) = &mut next.body else { panic!("not an added store") };
    added.store = "Quiet Corner".into();
    assert!(!redraw_top(&mut canvas, &shown, &next));
    let shown = sample("store-added-panel");
    let mut slid = shown.clone();
    let Bottom::AddedStore(added) = &mut slid.body else { panic!("not an added store") };
    added.panel.shift += 3;
    let mut canvas = bottom(&shown);
    assert!(redraw_bottom(&mut canvas, &shown, &slid));
    assert_same(&canvas, &bottom(&slid), (0, 0, 320, 240));
}

#[test]
fn a_menu_marks_the_row_or_the_whole_list() {
    let mut screen = sample_top("store-added-list");
    screen.body.set_focus(Focus::List);
    assert_eq!(added_list(&screen).list.focus, Focus::List);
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

#[test]
fn what_goes_is_red_from_its_label_to_its_path() {
    // Where facts begin, a row's height, and where values start.
    let (top, pitch, label, value) = (30, 16, (16, 100), (130, 200));
    let screen = sample_top("store-run-deletes");
    let Top::Properties(page) = &screen.body else { panic!("no facts") };
    for theme in Theme::ALL {
        let colors = theme.palette();
        let mut canvas = Canvas::new(400, 240);
        canvas.set_palette(colors);
        draw_top(&mut canvas, &screen);
        let mut reds = 0;
        for (at, row) in page.rows.rows.iter().enumerate() {
            let FactRow::Fact { label: name, tone, .. } = row else { continue };
            let y = top + at as i32 * pitch;
            let red = |(x, w)| inked(&canvas, (x, y, w, pitch), colors.error) > 0;
            let is_bad = *tone == Tone::Bad;
            reds += usize::from(is_bad);
            assert_eq!((red(label), red(value)), (is_bad, is_bad), "{theme:?} {name}");
        }
        assert!(reds > 1, "{theme:?}");
    }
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
            "store-list-broken",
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
                    Standing::Update | Standing::NoTitle | Standing::NoFiles => Some(colors.warning),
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
        ("store-section-page", 0),
        ("store-added-sections-two", 1),
        ("store-games-types", 0),
        ("store-games-types-end", 5),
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

/// Drawn list texts with their pen and right edge.
fn placed(name: &str) -> Vec<(String, i32, i32)> {
    record::start();
    top(&sample_top(name));
    record::finish_with_texts().1.into_iter().map(|drawn| (drawn.text, drawn.x, drawn.right)).collect()
}

#[test]
fn a_games_tag_follows_its_name_and_takes_room_from_nothing_else() {
    let (plain, tagged) = (placed("store-games-list"), placed("store-games-list-tags-long"));
    let Top::Store(list) = sample_top("store-games-list-tags-long").body else { panic!("not the Store") };
    for row in &list.rows.rows {
        let tag = tagged.iter().find(|(text, ..)| *text == row.platform);
        assert_eq!(tag.is_some(), !row.platform.is_empty(), "{}", row.name);
    }
    let row = &list.rows.rows[5];
    let named = |texts: &[(String, i32, i32)]| {
        texts.iter().find(|(text, ..)| row.name.starts_with(text.split('…').next().unwrap()) && text.len() > 8).cloned()
    };
    let (alone, beside) = (named(&plain).unwrap(), named(&tagged).unwrap());
    assert!(beside.0.contains('…') && beside.2 < alone.2, "{alone:?} {beside:?}");
    let find = |texts: &[(String, i32, i32)], wanted: &str| texts.iter().find(|(text, ..)| text == wanted).cloned();
    for fact in [&row.detail, &row.region] {
        assert_eq!(find(&plain, fact), find(&tagged, fact), "{fact}");
    }
    let (_, pen, _) = find(&tagged, &row.platform).unwrap();
    assert!(beside.2 < pen, "the tag stands after the name");
}

#[test]
fn a_games_card_names_its_platform_and_leaves_the_download_to_details() {
    let language = samples::texts::language();
    for (name, platform) in [
        ("store-games-card", Label::Platform3ds),
        ("store-games-card-gba", Label::PlatformGameBoyAdvance),
        ("store-games-card-new-3ds", Label::PlatformNew3ds),
        ("store-games-card-dsiware", Label::TitleTypeDsiware),
        ("store-games-card-demo", Label::Platform3ds),
    ] {
        let words = drawn_words(|| bottom(&sample(name)));
        let is_said = |label: Label| words.iter().any(|word| word == language.text(label));
        assert!(is_said(Label::FactPlatform) && is_said(platform), "{name}: {words:?}");
        assert!(!is_said(Label::FactDownload) && !is_said(Label::ValueNotOffered), "{name}: {words:?}");
    }
    let words = drawn_words(|| bottom(&sample("store-games-later-card-missing")));
    assert!(!words.iter().any(|word| word == language.text(Label::FactPlatform)), "unknown, it takes no line");
}

#[test]
fn what_only_kgbs_record_tells_is_marked_on_cards_and_rows() {
    let count = |words: Vec<String>, mark: &str| words.iter().filter(|word| *word == mark).count();
    let on_card = |name: &str, mark: &str| count(drawn_words(|| bottom(&sample(name))), mark);
    let in_list = |name: &str| count(words(&sample_top(name)), "KGB's record");
    let version = "Version · KGB's record";
    assert_eq!((on_card("store-panel-update", "KGB's record"), on_card("titles-panel-homebrew", version)), (0, 0));
    for kind in ["update", "newest", "file", "standing"] {
        assert_eq!(on_card(&format!("store-panel-{kind}-recorded"), "KGB's record"), 1, "{kind}");
    }
    assert_eq!(on_card("store-panel-version-recorded", version), 1);
    // Missing files are read: only the version is marked.
    assert_eq!((on_card("store-panel-no-files", version), on_card("store-panel-no-files-recorded", version)), (0, 1));
    for (kind, mark) in [("homebrew", "KGB's record"), ("version", version), ("standing", "Status · KGB's record")] {
        assert_eq!(on_card(&format!("titles-panel-{kind}-recorded"), mark), 1, "{kind}");
    }
    assert_eq!((in_list("titles-list-homebrew"), in_list("titles-list-homebrew-recorded")), (0, 2));
}

#[test]
fn a_games_card_says_where_it_stands_and_since_when() {
    let shown = |name: &str| {
        let Bottom::StorePanel(panel) = sample(name).body else { panic!("{name} is no Store panel") };
        let Some(StoreItem::Game(game)) = panel.item else { panic!("{name} has no game") };
        let words = drawn_words(|| bottom(&sample(name)));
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
    let held = BottomScreen { held: Some(Held::Tab(Tab::Homebrew)), ..sample("store-panel") };
    let lit = inked(&bottom(&held), (184, 202, 46, 38), DARK.warning);
    assert!(lit > inked(&bottom(&sample("store-panel")), (184, 202, 46, 38), DARK.warning));
}
