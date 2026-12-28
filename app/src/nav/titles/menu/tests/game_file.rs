//! An icon's game file: shown in Files, and its loss.

use std::sync::Arc;

use server::config::View;
use server::lock::LockExt;
use server::platform::{Media, Starts, Title};
use server::titles::Family;
use server::titles::rows::{News, Row as Listed};
use ui::Label;
use ui::model::{Bottom, Key, MenuRow, Tone};
use ui::screens::MENU_WINDOW;

use super::Row;
use crate::buttons::Buttons;
use crate::language;
use crate::nav::tests::{confirm, prompt, words};
use crate::nav::titles::Built;
use crate::nav::titles::uninstall::Target;
use crate::nav::{Ask, Effect, Frame, Keys, RowCursor};
use crate::tests::{Bench, Fake, answered, wait_until};

/// The icon, and its update, which stays.
const ICON: u64 = 0x0004_0000_0FF4_0001;
const UPDATE: u64 = 0x0004_000E_0FF4_0001;
const KART: &str = "Dash Karts DS";
const KART_PATH: &str = "/roms/nds/Dash Karts DS (Europe).nds";
/// The icon, its update, and whether its file is there.
fn icon(is_there: bool) -> Family {
    let starts = Starts { path: KART_PATH.into(), is_there: Some(is_there), ..Starts::default() };
    let base = Title { id: ICON, media: Some(Media::Sd), size: 1, starts: Some(Arc::new(starts)), ..Title::default() };
    let update = Title { id: UPDATE, media: Some(Media::Sd), size: 1, ..Title::default() };
    Family { id: ICON, name: KART.into(), base: Some(base), update: Some(update), ..Family::default() }
}

/// Titles on the icon, its game file `is_there` or not.
fn on_icon(name: &str, is_there: bool) -> Bench {
    let mut bench = Bench::on_console(name, &answered(), Fake::new());
    bench.nav.titles.shown = vec![Listed::Title { family: Arc::new(icon(is_there)), news: News::default() }];
    bench.nav.titles.title = RowCursor::default();
    let turn = bench.app.plat.titles_turn();
    bench.nav.titles.built =
        Some(Built { stamp: 0, turn, view: View::default(), homebrew: 0, search: 0, has_added: false });
    bench.nav.titles.open_menu();
    bench
}

fn options(bench: &Bench) -> Vec<MenuRow> {
    let frame = Frame::new(&bench.app, &bench.view);
    let Bottom::Menu(menu) = bench.nav.titles.menu_bottom(&frame) else { panic!("not the options") };
    menu.rows.rows
}

/// What A does on the menu's row `at`.
fn choose(bench: &mut Bench, at: usize) -> Effect {
    bench.nav.titles.open_menu();
    let total = bench.nav.titles.menu_rows().len();
    bench.nav.titles.action.jump(at, total, MENU_WINDOW);
    let frame = Frame::new(&bench.app, &bench.view);
    let pressed = Buttons::from(Key::A);
    bench.nav.titles.menu_input(&frame, &Keys::new(pressed, pressed, pressed, (Buttons::empty(), 0), None))
}

/// The sheet the Game file row opens.
fn sheet(bench: &mut Bench) -> Ask {
    let Effect::Ask(ask) = choose(bench, 2) else { panic!("no sheet") };
    ask
}

#[test]
fn an_icon_shows_its_game_file_second_and_both_rows_refuse_once_it_is_gone() {
    let mut there = on_icon("icon-there", true);
    let names: Vec<String> = options(&there).into_iter().map(|row| row.name).collect();
    assert_eq!(names[..3], [Label::TitleLaunch, Label::TitleShowInFiles, Label::TitleProperties].map(language::string));
    assert!(matches!(choose(&mut there, 1), Effect::ShowFile(path) if path == KART_PATH));
    let mut gone = on_icon("icon-gone", false);
    let rows = options(&gone);
    let why = language::string(Label::TitleLaunchNoFile);
    let shown = |row: &MenuRow| (row.name.clone(), row.is_enabled, row.value.clone(), row.tone);
    let expected = [
        (language::string(Label::TitleLaunch), false, why.clone(), Tone::Muted),
        (language::string(Label::TitleShowInFiles), false, why, Tone::Muted),
        (language::string(Label::TitleGameFile), true, language::string(Label::FactGameMissing), Tone::Warn),
    ];
    assert_eq!(rows[..3].iter().map(shown).collect::<Vec<_>>(), expected);
    assert_eq!(gone.nav.titles.action.cursor(), 0, "the menu opens on Launch");
    assert!(matches!(choose(&mut gone, 0), Effect::None) && matches!(choose(&mut gone, 1), Effect::None));
    assert!(
        !super::rows_of(Listed::Title { family: Arc::new(icon(true)), news: News::default() }).contains(&Row::GameFile)
    );
    let bundled = Starts { is_there: Some(false), runner: server::platform::Runner::RedViper, ..Starts::default() };
    let vb = Title { id: ICON, media: Some(Media::Sd), size: 1, starts: Some(Arc::new(bundled)), ..Title::default() };
    let vb_family = Family { id: ICON, name: "Star Volley".into(), base: Some(vb), ..Family::default() };
    let vb_rows = super::rows_of(Listed::Title { family: Arc::new(vb_family.clone()), news: News::default() });
    assert!(!vb_rows.contains(&Row::ShowInFiles) && !vb_rows.contains(&Row::GameFile));
    assert!(crate::nav::titles::uninstall::Sheet::of_icon(&vb_family, None).is_none());
}

#[test]
fn the_game_file_row_asks_about_the_icon_alone() {
    let mut bench = on_icon("icon-sheet", false);
    let Ask::Uninstall(sheet) = sheet(&mut bench) else { panic!("not the uninstall sheet") };
    let id = |target: &Target| match target {
        Target::Part { title, .. } => title.id,
        Target::Save(_) | Target::Mods { .. } => 0,
    };
    let ticked: Vec<u64> = sheet.ticks.iter().filter(|tick| tick.is_on).map(|tick| id(&tick.target)).collect();
    assert_eq!(ticked, [ICON]);
    let asked = Ask::Uninstall(sheet).prompt(false).expect("a prompt");
    let lines = [Label::UninstallExpectedAt, Label::UninstallRemovedOnPurpose].map(language::string);
    let expected = vec![lines[0].clone(), KART_PATH.to_string(), lines[1].clone()];
    assert_eq!(words(&asked), (language::string(Label::UninstallTitle), KART.to_string(), expected));
    assert!(asked.lines[1].is_path && asked.is_dangerous);
    let confirm = asked.confirm.expect("a confirm");
    assert_eq!((confirm.key, confirm.label), (Key::Y, language::string(Label::ButtonUninstall)));
    assert_eq!((asked.cancel.key, asked.cancel.label), (Key::B, language::string(Label::ButtonKeep)));
    assert!(asked.facts.is_empty() && asked.choices.is_empty(), "no size, no ticks");
}

#[test]
fn keep_leaves_everything_and_uninstall_removes_only_the_icon() {
    let mut bench = on_icon("icon-keep", false);
    let (kept, removed) = (sheet(&mut bench), sheet(&mut bench));
    bench.nav.open(kept);
    assert_eq!(prompt(&mut bench).title, language::string(Label::UninstallTitle));
    bench.press(Key::B);
    assert!(bench.nav.ask.is_none(), "Keep closes the sheet");
    assert!(bench.fake.deleted.locked().is_empty(), "and removes nothing");
    bench.nav.open(removed);
    confirm(&mut bench);
    wait_until(|| bench.nav.titles.removal.has_result(), "the removal never ended");
    assert_eq!(*bench.fake.deleted.locked(), [ICON]);
}
