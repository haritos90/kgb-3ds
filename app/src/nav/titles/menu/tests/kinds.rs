//! Launch leads every row's options; dimmed, it says why.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use server::config::View;
use server::failure::Failure;
use server::firm::{Firm, FirmFile, Luma};
use server::homebrew::known::TWILIGHT_TITLE;
use server::platform::{Media, Title};
use server::retroarch::System;
use server::roms::{Rom, RomKind};
use server::titles::Family;
use server::titles::homebrew::HomebrewFile;
use server::titles::ready::Readiness;
use server::titles::rows::{News, Row as Listed};
use ui::Label;
use ui::model::{Bottom, Key, MenuRow};
use ui::screens::MENU_ROWS;

use crate::buttons::Buttons;
use crate::language;
use crate::nav::flow::Effect;
use crate::nav::titles::Built;
use crate::nav::titles::launch::Start;
use crate::nav::{Ask, Frame, Keys, RowCursor};
use crate::tests::{Bench, Fake, answered};

/// A game, a DLC alone, and the app itself.
const GAME: u64 = 0x0004_0000_0005_5D00;
const DLC: u64 = 0x0004_008C_0005_5D00;
/// A DS-type app the user installed, and the system's own.
const DS_APP: u64 = 0x0004_8004_4852_4541;
const DS_SYSTEM: u64 = 0x0004_8005_4238_3841;
const OWN: u64 = 0x0004_0000_0009_9D00;

/// Numbers each test's card.
static CARDS: AtomicUsize = AtomicUsize::new(0);

fn game(id: u64, media: Media) -> Listed {
    let base = Title { id, media: Some(media), ..Title::default() };
    Listed::Title { family: Box::new(Family { base: Some(base), ..Family::default() }), news: News::default() }
}

fn firm(firm: Firm) -> Listed {
    Listed::Firm { firm: Box::new(firm), news: News::default() }
}

/// `listed`'s options, open, with the app running as `OWN`.
fn opened(listed: Listed) -> Bench {
    let mut fake = Fake::new();
    fake.host.own = Some((OWN, Media::Sd));
    let name = format!("menu-kinds-{}", CARDS.fetch_add(1, Ordering::Relaxed));
    let mut bench = Bench::on_console(&name, &answered(), fake);
    bench.nav.titles.shown = vec![listed];
    bench.nav.titles.title = RowCursor::default();
    let turn = bench.app.plat.titles_turn();
    bench.nav.titles.built =
        Some(Built { stamp: 0, turn, view: View::default(), homebrew: 0, search: 0, has_added: false });
    bench.nav.titles.open_menu();
    bench
}

/// The options of `listed`, with the app running as `OWN`.
fn options_of(listed: Listed) -> Vec<MenuRow> {
    let bench = opened(listed);
    let frame = Frame::new(&bench.app, &bench.view);
    let Bottom::Menu(menu) = bench.nav.titles.menu_bottom(&frame) else { panic!("not the options") };
    menu.rows.rows
}

/// The first row's name, state and value.
fn first(listed: Listed) -> (String, bool, String) {
    let rows = options_of(listed);
    (rows[0].name.clone(), rows[0].is_enabled, rows[0].value.clone())
}

/// The failure's own words.
fn reason(failure: Failure) -> String {
    language::cause(&failure.into())
}

#[test]
fn launch_is_the_first_row_of_every_kind_and_acts_where_it_can() {
    let launch = language::string(Label::TitleLaunch);
    let file = || Listed::File { file: HomebrewFile::default(), news: News::default() };
    let ds_game = || Listed::Rom { rom: Arc::new(Rom::default()), icons: Vec::new() };
    let kinds = [
        ("title", game(GAME, Media::Sd)),
        ("card", game(GAME, Media::GameCard)),
        ("DS-type app", game(DS_APP, Media::Nand)),
        ("program", file()),
        ("DS game file", ds_game()),
    ];
    for (kind, listed) in kinds {
        assert_eq!(first(listed), (launch.clone(), true, String::new()), "{kind}");
    }
}

#[test]
fn launch_is_dimmed_with_the_failures_own_words_where_it_cannot_start() {
    let launch = language::string(Label::TitleLaunch);
    let rom = |rom: Rom| Listed::Rom { rom: Arc::new(rom), icons: Vec::new() };
    let family = Listed::Title { family: Box::default(), news: News::default() };
    let cases = [
        ("the app's own title", game(OWN, Media::Sd), Failure::AlreadyRunning),
        ("a title that is no app", game(DLC, Media::Sd), Failure::NotLaunchable),
        ("the system's DS-type title", game(DS_SYSTEM, Media::Nand), Failure::NotLaunchable),
        ("a family without its game", family, Failure::NotLaunchable),
        ("a FIRM file", firm(Firm::File(FirmFile::default())), Failure::NotLaunchable),
        ("Luma3DS", firm(Firm::Luma(Luma::default())), Failure::NotLaunchable),
        ("a GBA game file", rom(Rom { kind: RomKind::Gba, ..Rom::default() }), Failure::NotLaunchable),
        ("a DSi-only game file", rom(Rom { is_dsi_only: true, ..Rom::default() }), Failure::NotLaunchable),
    ];
    for (kind, listed, failure) in cases {
        assert_eq!(first(listed), (launch.clone(), false, reason(failure)), "{kind}");
    }
}

#[test]
fn a_ds_type_app_whose_files_are_missing_is_not_offered() {
    let app = |readiness| {
        let Listed::Title { mut family, news } = game(TWILIGHT_TITLE, Media::Nand) else { panic!("not a title") };
        family.readiness = Some(readiness);
        first(Listed::Title { family, news })
    };
    let launch = language::string(Label::TitleLaunch);
    assert_eq!(app(Readiness::NoFiles), (launch.clone(), false, "Files missing".into()));
    for readiness in [Readiness::Ready, Readiness::Unknown] {
        assert_eq!(app(readiness), (launch.clone(), true, String::new()), "{readiness:?}");
    }
}

#[test]
fn a_ds_type_app_starts_from_nand() {
    let mut bench = opened(game(DS_APP, Media::Nand));
    let press = Buttons::from(Key::A);
    let keys = Keys::new(press, press, press, (Buttons::empty(), 0), None);
    let frame = Frame::new(&bench.app, &bench.view);
    let Effect::Ask(Ask::Launch(launch)) = bench.nav.titles.menu_input(&frame, &keys) else { panic!("no question") };
    assert!(matches!(launch.start, Start::Title(DS_APP, Media::Nand)));
}

#[test]
fn the_other_rows_follow_launch_in_their_old_order() {
    let names = |listed| options_of(listed).into_iter().map(|row| row.name).collect::<Vec<_>>();
    let text = |labels: &[Label]| labels.iter().map(|label| language::string(*label)).collect::<Vec<_>>();
    let (launch, details, files) = (Label::TitleLaunch, Label::TitleProperties, Label::TitleShowInFiles);
    let firm_file = firm(Firm::File(FirmFile::default()));
    assert_eq!(names(firm_file), text(&[launch, files, details]));
    assert_eq!(names(firm(Firm::Luma(Luma::default()))), text(&[launch, Label::TitleGamePatching, details]));
    let rom = |kind| Listed::Rom { rom: Arc::new(Rom { kind, ..Rom::default() }), icons: Vec::new() };
    let uninstall = Label::TitleUninstall;
    for kind in [RomKind::Ds, RomKind::Gba] {
        assert_eq!(names(rom(kind)), text(&[launch, files, details, uninstall]), "{kind:?}");
    }
    // An older system's game: RetroArch alone right under Launch.
    let alone = Label::TitleLaunchRetroarch;
    assert_eq!(names(rom(RomKind::Retro(System::Nes))), text(&[launch, alone, files, details, uninstall]));
}

#[test]
fn a_opens_the_options_and_x_the_details_with_their_hints() {
    let mut bench = super::on_programs("menu-keys", &["/3ds/Tool.3dsx"], "Tool.3dsx");
    let (top, bottom) = bench.screens();
    let hint = |top: &ui::model::TopScreen| top.hints.first().map(|hint| (hint.keys.to_vec(), hint.label.to_string()));
    assert_eq!(hint(&top), Some((vec![Key::A], language::string(Label::ControlOptions))));
    let Bottom::TitlePanel(panel) = bottom.body else { panic!("not the title card") };
    let actions: Vec<_> = panel.actions.iter().map(|action| (action.binding.key, action.binding.label)).collect();
    assert_eq!(
        actions,
        [(Key::A, Label::ControlOptions), (Key::X, Label::ControlProperties), (Key::Y, Label::ControlView)]
    );
    assert!(panel.actions[0].is_primary && !panel.actions[1].is_primary);
    bench.press(Key::A);
    assert!(matches!(bench.screens().1.body, Bottom::Menu(_)), "A opens the options");
    bench.press(Key::B);
    bench.press(Key::X);
    assert!(!matches!(bench.screens().1.body, Bottom::Menu(_) | Bottom::TitlePanel(_)), "X opens the details");
    bench.press(Key::B);
    assert!(matches!(bench.screens().1.body, Bottom::TitlePanel(_)), "B goes back to the card");
}

#[test]
fn the_card_games_options_keep_their_scroll_while_the_cursor_climbs_back() {
    let mut bench = opened(game(GAME, Media::GameCard));
    let press = |bench: &mut Bench, key: Key| {
        let bit = Buttons::from(key);
        let keys = Keys::new(bit, bit, bit, (Buttons::empty(), 0), None);
        let frame = Frame::new(&bench.app, &bench.view);
        bench.nav.titles.menu_input(&frame, &keys);
        let Bottom::Menu(menu) = bench.nav.titles.menu_bottom(&frame) else { panic!("not the options") };
        (menu.rows.first, menu.shift, menu.rows.cursor.expect("a cursor"))
    };
    let mut drawn = (0, 0, 0);
    // Seven rows: the last lies below the whole rows.
    for _ in 0..MENU_ROWS {
        drawn = press(&mut bench, Key::Down);
    }
    let (first, shift, at) = drawn;
    assert!(first > 0 && at + 1 == MENU_ROWS, "the cursor rides the bottom line");
    assert_eq!(press(&mut bench, Key::Up), (first, shift, at - 1));
}
