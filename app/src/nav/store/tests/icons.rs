//! The apps' icons beside the rows, on the card and in Details.

use server::config::Theme;
use server::homebrew::icons::Icons;
use server::storage::ICONS_FILE;
use ui::model::Icon;
use ui::palette::ThemePalette;

use super::*;
use crate::tests::icons_of;

/// The icons' file on the card, as a check leaves it.
fn bring(bench: &Bench, names: &[&str]) {
    bench.app.sd.write_all(ICONS_FILE, &icons_of(names)).unwrap();
    bench.app.homebrew.brought.icons.set(Icons::read(bench.app.sd.as_ref()));
}

/// Each row's name and the pixels of its icon.
fn sizes(bench: &mut Bench) -> Vec<(String, Option<usize>)> {
    list(bench).rows.rows.into_iter().map(|row| (row.name, row.icon.map(|icon| icon.len()))).collect()
}

fn card_icon(bench: &mut Bench) -> Option<Icon> {
    let StoreItem::App(app) = card(bench) else { panic!("not an app") };
    app.icon
}

#[test]
fn rows_and_cards_show_the_icons_that_a_check_brought() {
    let mut bench = stocked("store-icons");
    assert!(sizes(&mut bench).iter().all(|(_, icon)| icon.is_none()), "no file yet");
    assert_eq!(card_icon(&mut bench).as_deref(), Some(&[][..]), "the card keeps its place");
    bring(&bench, &["Anvil Backup", "Ember Player"]);
    let first = bench.screens().0;
    let Top::Store(first) = first.body else { panic!("not the list") };
    assert_eq!(first.rows.rows[0].icon.as_deref(), Some(&[][..]), "on its way, not missing");
    let shown: Vec<(String, Option<usize>)> = sizes(&mut bench);
    let with: Vec<&str> = shown.iter().filter(|(_, icon)| icon.is_some()).map(|(name, _)| name.as_str()).collect();
    assert_eq!(with, ["Anvil Backup", "Ember Player"]);
    assert_eq!(shown[0].1, Some(18 * 18));
    assert_eq!(card_icon(&mut bench).unwrap().len(), 48 * 48);
    bench.press(Key::A);
    let Bottom::Pager(pager) = bench.screens().1.body else { panic!("not Details") };
    assert_eq!(pager.icon.unwrap().len(), 48 * 48);
}

#[test]
fn see_through_parts_take_the_frame_of_the_theme() {
    let mut bench = stocked("store-icons-theme");
    bring(&bench, &["Anvil Backup"]);
    let behind = |bench: &mut Bench| card_icon(bench).unwrap()[47];
    let mut shown = Vec::new();
    for theme in [Theme::Dark, Theme::Light] {
        bench.app.state.set_settings(Settings { theme, ..bench.app.state.settings() });
        let rgb = theme.palette().frame;
        let packed = (rgb >> 8 & 0xF800 | rgb >> 5 & 0x07E0 | rgb >> 3 & 0x001F) as u16;
        assert_eq!(behind(&mut bench), packed, "{theme:?}");
        shown.push(packed);
    }
    assert_ne!(shown[0], shown[1]);
}

#[test]
fn another_file_replaces_the_icons_read_before() {
    let mut bench = stocked("store-icons-anew");
    bring(&bench, &["Anvil Backup"]);
    assert_eq!(sizes(&mut bench)[0].1, Some(18 * 18));
    bring(&bench, &["Dune Racer 3D"]);
    let shown = sizes(&mut bench);
    assert_eq!((shown[0].1, shown[1].1), (None, Some(18 * 18)));
    // A file that went missing leaves the placeholder.
    bring(&bench, &["Anvil Backup"]);
    bench.app.sd.remove_file(ICONS_FILE).unwrap();
    assert_eq!(sizes(&mut bench)[0].1, None);
}
