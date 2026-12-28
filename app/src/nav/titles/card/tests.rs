use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock};

use server::firm::{Firm, FirmFile, Luma};
use server::games::Facts;
use server::homebrew::known::TWILIGHT_TITLE;
use server::platform::{Named, Starts};
use server::retroarch::System;
use server::roms::{Rom, RomKind};
use server::sources::Sourced;
use server::titles::families;
use server::titles::homebrew::HomebrewFile;
use ui::model::{Bottom, Tab, Touch};

use super::*;
use crate::nav::tests::on;
use crate::nav::titles::launch::tests::installed;
use crate::platform::Platform;
use crate::tests::{Bench, Fake, Installed, answered, known};

/// A game the table lists, its update and DLC known.
const GAME: u64 = 0x0004_0000_0007_2A00;
const UPDATE: u64 = 0x0004_000E_0007_2A00;
const DLC: u64 = 0x0004_008C_0007_2A00;
/// A listed DSiWare title, its ID ending in its code.
const DSIWARE: u64 = 0x0004_8004_4B32_3245;
/// Listed Virtual Console games: GBA, then Game Boy.
const GBA: u64 = 0x0004_0000_0007_4800;
const GAME_BOY: u64 = 0x0004_0000_0004_0A00;
const SYSTEM: u64 = 0x0004_0010_0002_1800;
/// IDs the table does not list.
const APP: u64 = 0x0004_0000_0FFF_FF00;
const ICON: u64 = 0x0004_0000_0FF4_0001;
/// makerom's product code, as homebrew carries it.
const HOMEBREW_CODE: &str = "CTR-P-CTAP";
const KART_PATH: &str = "/roms/nds/Dash Karts DS (Europe).nds";
const KART_CODE: &str = "ADKE";
const KART: &str = "Dash Karts DS";

/// The games table's rows for the listed titles above.
const ROWS: [&str; 5] = [
    "0004000000040A00\tvirtual_console\t\t\t15132\taction|platformer\t\ten\tgame_boy\tPebble Hopper\tOwlfeather\t",
    "0004000000072A00\tgame\t1.1.0\t0.0.0\t15673\taction|adventure|communication\tlocal\tja\tcard_download\tCavern Choir 4\tFernhollow\t",
    "0004000000074800\tvirtual_console\t\t\t\t\t\ten|ja\tgame_boy_advance\tSundial Valley\tBrindle Works\t",
    "0004000E00021800\taddon\t14.6.0\t0.2.0\t\t\t\t\t\tMosaic Update\t\t",
    "000480044B323245\tdsiware\t\t\t15841\taction|racing|sports\t\ten\tdownload\tCoastline Sports\tOwlfeather\t",
];
static KNOWN: LazyLock<Facts> =
    LazyLock::new(|| known("card-facts", &ROWS, [GAME, DSIWARE, GBA, GAME_BOY, SYSTEM, APP, ICON]));

fn title(id: u64, media: Media) -> Title {
    Title { id, media: Some(media), size: 1, product: HOMEBREW_CODE.into(), ..Title::default() }
}

/// An icon starting `KART_PATH`; its code is read while there.
fn icon(is_there: Option<bool>) -> Title {
    let code = if is_there == Some(true) { KART_CODE } else { "" }.to_string();
    Title {
        starts: Some(Arc::new(Starts { path: KART_PATH.into(), is_there, code, ..Starts::default() })),
        ..title(ICON, Media::Sd)
    }
}

fn card_of(titles: Vec<Title>) -> TitleDetail {
    card_in(titles, None)
}

/// The card while Luma3DS starts `gba` for GBA-mode titles.
fn card_in(titles: Vec<Title>, gba: Option<GbaMode>) -> TitleDetail {
    card_by(&KNOWN, titles, &Look::default(), gba)
}

/// The card by the games table's `facts`.
fn card_by(facts: &Facts, titles: Vec<Title>, look: &Look, gba: Option<GbaMode>) -> TitleDetail {
    let family = &families(titles, facts)[0];
    title_detail(title_offer(family, look, &News::default(), None, gba, None), family, look, DateFormat::default())
}

fn value(detail: &TitleDetail, attribute: Attribute) -> CellValue {
    let cell = detail.cells.iter().find(|cell| cell.attribute == attribute);
    cell.unwrap_or_else(|| panic!("{:?} has no {attribute:?}", detail.card)).value.clone()
}

fn words(label: Label, tone: Tone) -> CellValue {
    CellValue::Text(language::string(label), tone)
}

/// One title of each type, with the card it takes.
fn every_type() -> Vec<(Vec<Title>, CardType)> {
    vec![
        (vec![title(GAME, Media::Sd)], CardType::Game),
        (vec![title(APP, Media::Sd)], CardType::Homebrew),
        (vec![title(SYSTEM, Media::Nand)], CardType::System),
        (vec![title(DSIWARE, Media::Nand)], CardType::Ds),
        (vec![icon(Some(true))], CardType::Ds),
        (vec![title(GBA, Media::Sd)], CardType::Gba),
        (vec![title(GAME_BOY, Media::Sd)], CardType::Older),
    ]
}

#[test]
fn each_type_offers_a_cell_for_every_place_its_row_set_names() {
    for (titles, card) in every_type() {
        let detail = card_of(titles);
        assert_eq!(detail.card, card);
        let offered: BTreeSet<&str> = detail.cells.iter().map(|cell| cell.attribute.key()).collect();
        let named: BTreeSet<&str> = card.places().map(|place| place.attribute.key()).collect();
        assert_eq!(offered, named, "{card:?}");
    }
}

#[test]
fn what_the_app_does_not_read_shows_the_dash() {
    let gba = card_of(vec![title(GBA, Media::Sd)]);
    assert_eq!((value(&gba, Attribute::Via), value(&gba, Attribute::Code)), (dash(), dash()));
    assert_eq!(value(&gba, Attribute::Runs), words(Label::RunsNative, Tone::Plain));
    let icon = card_of(vec![icon(Some(true))]);
    assert_eq!(value(&icon, Attribute::Publisher), dash());
    assert_eq!(value(&icon, Attribute::Via), words(Label::ViaNdsBootstrap, Tone::Plain));
}

#[test]
fn a_gba_titles_via_is_what_luma_starts_for_gba_mode() {
    let via = |gba| value(&card_in(vec![title(GBA, Media::Sd)], gba), Attribute::Via);
    assert_eq!(via(Some(GbaMode::Nintendo)), words(Label::ViaGbaMode, Tone::Plain));
    assert_eq!(via(Some(GbaMode::OpenAgbFirm)), words(Label::ViaOpenAgbFirm, Tone::Plain));
    assert_eq!(via(None), dash());
    let game = card_in(vec![title(GAME, Media::Sd)], Some(GbaMode::OpenAgbFirm));
    assert_eq!(value(&game, Attribute::Form), words(Label::FormTitleSd, Tone::Plain));
    assert!(game.cells.iter().all(|cell| cell.attribute != Attribute::Via), "a 3DS game has no Via");
}

#[test]
fn each_type_names_what_it_is_and_how_it_runs() {
    let older = card_of(vec![title(GAME_BOY, Media::Sd)]);
    assert_eq!(value(&older, Attribute::Type), words(Label::PlatformGameBoy, Tone::Plain));
    assert_eq!(value(&older, Attribute::Via), words(Label::TitleTypeVirtualConsole, Tone::Plain));
    assert_eq!(value(&older, Attribute::Runs), words(Label::RunsEmulated, Tone::Plain));
    let dsiware = card_of(vec![title(DSIWARE, Media::Nand)]);
    assert_eq!(value(&dsiware, Attribute::Form), words(Label::FormTitleNand, Tone::Plain));
    assert_eq!(value(&dsiware, Attribute::Via), words(Label::ViaDsMode, Tone::Plain));
    assert_eq!(value(&dsiware, Attribute::Code), plain("K22E"));
    let app = card_of(vec![title(APP, Media::Sd)]);
    assert_eq!(value(&app, Attribute::Via), words(Label::FlagHomeMenu, Tone::Plain));
    assert_eq!(value(&app, Attribute::Form), words(Label::FormTitleSd, Tone::Plain));
    let card = card_of(vec![title(GAME, Media::GameCard)]);
    assert_eq!(value(&card, Attribute::Type), words(Label::TitleTypeGame, Tone::Plain));
    assert_eq!(value(&card, Attribute::Form), words(Label::StorageGameCard, Tone::Plain));
}

#[test]
fn base_update_and_dlc_show_their_states_with_the_lists_letters() {
    let letters = |detail: &TitleDetail| -> Vec<Part> {
        detail.cells.iter().filter_map(|cell| cell.letter.as_ref()).map(|letter| letter.part).collect()
    };
    let newest = Title { version: 1040, ..title(UPDATE, Media::Sd) };
    let counted = Title { items: Some(Items { installed: 3, total: Some(5) }), ..title(DLC, Media::Sd) };
    let whole = card_of(vec![title(GAME, Media::Sd), newest.clone(), counted]);
    assert_eq!(value(&whole, Attribute::Base), CellValue::Mark(Part::Whole));
    assert_eq!(value(&whole, Attribute::Update), CellValue::Text("1.1.0".into(), Tone::Good));
    assert_eq!(value(&whole, Attribute::Dlc), CellValue::Text("3/5".into(), Tone::Warn));
    assert_eq!(letters(&whole), [Part::Whole, Part::Whole, Part::Partial]);
    let older = Title { version: 16, ..title(UPDATE, Media::Sd) };
    let partial = card_of(vec![title(GAME, Media::Sd), older]);
    assert_eq!(value(&partial, Attribute::Update), CellValue::Text("0.1.0/1.1.0".into(), Tone::Warn));
    assert_eq!(value(&partial, Attribute::Dlc), CellValue::Mark(Part::Missing));
    assert_eq!(letters(&partial), [Part::Whole, Part::Partial, Part::Missing]);
    let alone = card_of(vec![newest]);
    assert_eq!(value(&alone, Attribute::Base), words(Label::ValueNotInstalled, Tone::Warn));
    assert_eq!(value(&alone, Attribute::Type), words(Label::TitleTypeUpdate, Tone::Plain));
    assert_eq!(letters(&alone), [Part::Missing, Part::Whole, Part::Missing]);
    let system = card_of(vec![title(SYSTEM, Media::Nand)]);
    let parts = [Attribute::Base, Attribute::Update, Attribute::Dlc].map(|attribute| value(&system, attribute));
    // The table lists its update and DLC; neither is installed.
    assert_eq!(parts, [CellValue::Mark(Part::Whole), CellValue::Mark(Part::Missing), CellValue::Mark(Part::Missing)]);
    let app = card_of(vec![title(APP, Media::Sd)]);
    assert!(app.cells.iter().all(|cell| cell.letter.is_none()), "homebrew has no parts");
}

#[test]
fn a_dsiware_code_is_its_ids_low_half() {
    assert_eq!(id_code(DSIWARE), "K22E");
    assert_eq!(id_code(APP), "");
}

#[test]
fn an_icon_shows_its_game_files_code_and_the_dash_once_it_is_gone() {
    assert_eq!(value(&card_of(vec![icon(Some(true))]), Attribute::Code), plain(KART_CODE));
    let gone = card_of(vec![icon(Some(false))]);
    assert_eq!((value(&gone, Attribute::Code), gone.state.is_some()), (dash(), true));
}

#[test]
fn an_icon_whose_game_file_is_gone_carries_the_pill() {
    let missing = Line::new(language::string(Label::StateGameFileMissing), Tone::Warn);
    assert_eq!(card_of(vec![icon(Some(false))]).state, Some(missing));
    assert_eq!(card_of(vec![icon(Some(true))]).state, None);
    assert_eq!(card_of(vec![icon(None)]).state, None);
}

#[test]
fn a_game_shows_its_year_and_genres_and_homebrew_none() {
    let game = card_of(vec![title(GAME, Media::Sd)]);
    let genres = [Label::GenreAction, Label::GenreAdventure, Label::GenreCommunication].map(language::string);
    assert_eq!(game.tags[1..], genres);
    assert_eq!(game.tags[0], "2012");
    assert!(card_of(vec![title(APP, Media::Sd)]).tags.is_empty());
}

#[test]
fn the_publisher_has_a_cell_and_no_pill() {
    for (id, publisher) in [(GAME, "Fernhollow"), (GAME_BOY, "Owlfeather"), (GBA, "Brindle Works")] {
        let card = card_of(vec![title(id, Media::Sd)]);
        assert_eq!(value(&card, Attribute::Publisher), plain(publisher), "{:?}", card.card);
        assert!(card.tags.iter().all(|tag| tag != publisher), "{:?}: told once", card.card);
    }
    let named = Named { publisher: "Fernhollow Co., Ltd.".into(), ..Named::default() };
    let look = Look { named: Some(Arc::new(named)), ..Look::default() };
    let own = card_by(&KNOWN, vec![title(GAME, Media::Sd)], &look, None);
    assert_eq!(value(&own, Attribute::Publisher), plain("Fernhollow Co., Ltd."), "the icon file's comes first");
}

#[test]
fn without_a_table_each_card_leaves_out_what_it_does_not_know() {
    let bare = |titles| card_by(&Facts::default(), titles, &Look::default(), None);
    for (titles, _) in every_type() {
        let card = bare(titles);
        assert!(card.tags.is_empty() && !card.cells.is_empty(), "{:?}", card.card);
    }
    let retail = |id| Title { product: "CTR-N-QAAE".into(), ..title(id, Media::Sd) };
    for id in [GAME, GBA, GAME_BOY] {
        let card = bare(vec![retail(id)]);
        assert_eq!((card.card, value(&card, Attribute::Publisher)), (CardType::Game, dash()));
        assert_eq!(value(&card, Attribute::Type), words(Label::TitleTypeGame, Tone::Plain));
    }
    let older = Title { version: 16, ..title(UPDATE, Media::Sd) };
    let updated = bare(vec![retail(GAME), older]);
    assert_eq!(value(&updated, Attribute::Update), CellValue::Text("0.1.0".into(), Tone::Good));
    assert_eq!(value(&updated, Attribute::Dlc), dash());
    let system = bare(vec![title(SYSTEM, Media::Nand)]);
    assert_eq!((system.card, value(&system, Attribute::Update)), (CardType::System, dash()));
}

#[test]
fn a_column_takes_the_widest_value_of_its_types_list() {
    let date = DateFormat::default();
    assert_eq!(layout::widest(CardType::Game, Attribute::Form, date), language::string(Label::FormTitleSd));
    assert_eq!(layout::widest(CardType::Homebrew, Attribute::Via, date), language::string(Label::ViaHbLauncher));
    assert_eq!(layout::widest(CardType::Ds, Attribute::Type, date), language::string(Label::TitleTypeHomebrew));
    assert_eq!(layout::widest(CardType::Gba, Attribute::Encryption, date), language::string(Label::EncryptionSeed));
}

/// The console records play for titles alone.
const PLAY: [Attribute; 4] = [Attribute::PlayTime, Attribute::ScreenTime, Attribute::Launches, Attribute::Last];

#[test]
fn a_files_unread_attributes_show_the_dash() {
    let bench = Bench::on_console("card-files", &answered(), Fake::new());
    let (frame, titles, news) = (Frame::new(&bench.app, &bench.view), &bench.nav.titles, News::default());
    let rom = |kind, path: &str| Rom { kind, path: path.into(), code: "AMCE".into(), ..Rom::default() };
    let ds = titles.rom_card(&frame, &rom(RomKind::Ds, KART_PATH), &[]);
    let gba = titles.rom_card(&frame, &rom(RomKind::Gba, "/gba/Green Gem.gba"), &[]);
    let retro = titles.rom_card(&frame, &rom(RomKind::Retro(System::Snes), "/roms/snes/Sky Racer.sfc"), &[]);
    let firm = Firm::File(FirmFile { path: "/firm/Tool.firm".into(), ..FirmFile::default() });
    let firm = titles.firm_card(&frame, &firm, &news, Recorded::default());
    let luma = titles.firm_card(&frame, &Firm::Luma(Luma::default()), &news, Recorded::default());
    let file = titles.file_card(&frame, &HomebrewFile::default(), &news, Recorded::default());
    for detail in [&ds, &gba, &retro, &firm, &luma, &file] {
        let unread = detail
            .cells
            .iter()
            .filter(|cell| PLAY.contains(&cell.attribute) || cell.attribute == Attribute::Encryption);
        assert!(unread.clone().count() >= 4 && unread.clone().all(|cell| cell.value == dash()), "{:?}", detail.card);
    }
    assert_eq!((value(&ds, Attribute::Via), value(&ds, Attribute::Code)), (dash(), plain("AMCE")));
    assert_eq!(value(&ds, Attribute::Runs), words(Label::RunsNative, Tone::Plain));
    assert_eq!((value(&gba, Attribute::Via), value(&gba, Attribute::Runs)), (dash(), dash()));
    assert_eq!((value(&firm, Attribute::Via), value(&firm, Attribute::Version)), (dash(), dash()));
    assert_eq!((value(&luma, Attribute::Form), value(&luma, Attribute::Via)), (dash(), dash()));
    assert_eq!((value(&file, Attribute::Version), value(&file, Attribute::Latest)), (dash(), dash()));
}

#[test]
fn a_gba_file_runs_natively_through_open_agb_firm_once_it_is_on_the_card() {
    let mut bench = Bench::on_console("card-gba-file", &answered(), Fake::new());
    let gba = Rom { kind: RomKind::Gba, path: "/gba/Green Gem.gba".into(), ..Rom::default() };
    let card = |bench: &Bench| bench.nav.titles.rom_card(&Frame::new(&bench.app, &bench.view), &gba, &[]);
    let firm = |name: &str| Firm::File(FirmFile { path: format!("/luma/payloads/{name}"), ..FirmFile::default() });
    bench.nav.titles.cached.firms = vec![firm("GodMode9.firm")];
    assert_eq!((value(&card(&bench), Attribute::Via), value(&card(&bench), Attribute::Runs)), (dash(), dash()));
    bench.nav.titles.cached.firms.push(firm("open_agb_firm.firm"));
    let shown = card(&bench);
    assert_eq!(value(&shown, Attribute::Via), words(Label::ViaOpenAgbFirm, Tone::Plain));
    assert_eq!(value(&shown, Attribute::Runs), words(Label::RunsNative, Tone::Plain));
}

#[test]
fn a_homebrew_ds_file_says_so_on_the_ds_card() {
    let bench = Bench::on_console("card-ds-homebrew", &answered(), Fake::new());
    let homebrew =
        Rom { kind: RomKind::Ds, is_homebrew: true, path: "/roms/nds/Starfield.nds".into(), ..Rom::default() };
    let card = bench.nav.titles.rom_card(&Frame::new(&bench.app, &bench.view), &homebrew, &[]);
    assert_eq!(card.card, CardType::Ds);
    assert_eq!(value(&card, Attribute::Type), words(Label::TitleTypeHomebrew, Tone::Plain));
}

#[test]
fn a_ds_file_names_twlmenu_once_launch_finds_it_installed_else_its_home_icon() {
    let mut bench = Bench::on_console("card-ds-file", &answered(), Fake::new());
    let kart = Rom { kind: RomKind::Ds, path: KART_PATH.into(), ..Rom::default() };
    let via = |bench: &Bench, icons: &[String]| {
        value(&bench.nav.titles.rom_card(&Frame::new(&bench.app, &bench.view), &kart, icons), Attribute::Via)
    };
    let icons = [KART.to_string()];
    let bootstrap = words(Label::ViaNdsBootstrap, Tone::Plain);
    assert_eq!((via(&bench, &[]), via(&bench, &icons)), (dash(), bootstrap.clone()));
    // Its files alone: Launch refuses, so the card names none.
    bench.nav.titles.cached.sourced = vec![Sourced { title: TWILIGHT_TITLE, ..Sourced::default() }];
    assert_eq!((via(&bench, &[]), via(&bench, &icons)), (dash(), bootstrap));
    installed(&bench, &[TWILIGHT_TITLE]);
    let twlmenu = words(Label::ViaTwlMenu, Tone::Plain);
    assert_eq!((via(&bench, &[]), via(&bench, &icons)), (twlmenu.clone(), twlmenu));
}

#[test]
fn an_apps_files_are_not_told_of_before_the_first_look_at_the_card() {
    let mut bench = on("card-first-look", Tab::Home);
    installed(&bench, &[TWILIGHT_TITLE]);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.tap(Touch::Tab(Tab::Titles));
    let state = |bench: &mut Bench| {
        let Bottom::TitlePanel(panel) = bench.screens().1.body else { panic!("not the title's card") };
        panel.item.expect("a title").state
    };
    assert_eq!(state(&mut bench), None);
    drop(held);
    bench.fake.workers.settle();
    // One frame takes what was read, the next shows it.
    bench.screens();
    assert_eq!(state(&mut bench), Some(Line::new("Files missing", Tone::Warn)));
}

#[test]
fn a_retro_game_card_shows_its_core_or_a_dash_and_emulated() {
    const GAMBATTE: u64 = 0x0004_0000_0BAC_0100;
    const GEARBOY: u64 = 0x0004_0000_0BAC_D400;
    let bench = Bench::on_console("card-retro-file", &answered(), Fake::new());
    let sgb = Rom { kind: RomKind::Retro(System::Gb), path: "/roms/gb/Pocket Hero.sgb".into(), ..Rom::default() };
    let card = |bench: &Bench| bench.nav.titles.rom_card(&Frame::new(&bench.app, &bench.view), &sgb, &[]);
    let bare = card(&bench);
    assert_eq!(bare.card, CardType::Older);
    assert_eq!(value(&bare, Attribute::Type), words(Label::TitleTypeRetroGame, Tone::Plain));
    assert_eq!(value(&bare, Attribute::Form), plain("GB file"));
    assert_eq!(value(&bare, Attribute::Via), dash());
    assert_eq!(value(&bare, Attribute::Runs), words(Label::RunsEmulated, Tone::Plain));
    // Gambatte does not open .sgb; Gearboy does.
    installed(&bench, &[GAMBATTE]);
    assert_eq!(value(&card(&bench), Attribute::Via), dash());
    bench.fake.listing().forget();
    installed(&bench, &[GAMBATTE, GEARBOY]);
    assert_eq!(value(&card(&bench), Attribute::Via), plain("Gearboy"));
    // Told also while system memory's titles will not list.
    let core = Installed { id: GEARBOY, media: Media::Sd, version: 0, product: "" };
    bench.relist_without_nand(&[core]);
    assert_eq!(value(&card(&bench), Attribute::Via), plain("Gearboy"));
}

#[test]
fn retro_gba_and_red_viper_home_icons_show_their_true_system_and_runner() {
    use server::platform::{CoreInfo, CoreMode, Runner};
    const GAMBATTE: u64 = 0x0004_0000_0BAC_0100;
    let icon_title = |product: &str, starts: Starts| Title {
        product: product.into(),
        starts: Some(Arc::new(starts)),
        ..title(0x0004_0000_0931_0100, Media::Sd)
    };
    let gbc = icon_title(
        "CTR-H-GB9AC3",
        Starts {
            path: "/roms/gb/Pocket Lantern.gbc".into(),
            is_there: Some(true),
            runner: Runner::Core(CoreInfo { key: "gambatte".into(), version: Some(2), mode: CoreMode::Own }),
            ..Starts::default()
        },
    );
    let gbc_card = card_of(vec![gbc]);
    assert_eq!(gbc_card.card, CardType::Older);
    assert_eq!(value(&gbc_card, Attribute::Type), words(Label::SystemGbc, Tone::Plain));
    assert_eq!(value(&gbc_card, Attribute::Form), words(Label::FormTitleSd, Tone::Plain));
    assert_eq!(value(&gbc_card, Attribute::Via), plain("Gambatte"));
    assert_eq!(value(&gbc_card, Attribute::Runs), words(Label::RunsEmulated, Tone::Plain));

    let snes = icon_title(
        "CTR-H-SNES01",
        Starts {
            path: "/roms/snes/Sky Racer.sfc".into(),
            is_there: Some(true),
            runner: Runner::Core(CoreInfo { key: "snes9x2010".into(), version: None, mode: CoreMode::Shared }),
            ..Starts::default()
        },
    );
    let snes_card = card_of(vec![snes]);
    assert_eq!(snes_card.card, CardType::Older);
    assert_eq!(value(&snes_card, Attribute::Type), words(Label::SystemSnes, Tone::Plain));
    assert_eq!(value(&snes_card, Attribute::Via), plain("Snes9x 2010"));
    assert_eq!(value(&snes_card, Attribute::Runs), words(Label::RunsEmulated, Tone::Plain));

    let vb = icon_title("CTR-P-CTAP", Starts { runner: Runner::RedViper, ..Starts::default() });
    let vb_card = card_of(vec![vb]);
    assert_eq!(vb_card.card, CardType::Older);
    assert_eq!(value(&vb_card, Attribute::Type), words(Label::SystemVb, Tone::Plain));
    assert_eq!(value(&vb_card, Attribute::Via), words(Label::ViaRedViper, Tone::Plain));
    assert_eq!(value(&vb_card, Attribute::Runs), words(Label::RunsEmulated, Tone::Plain));
    assert_eq!(vb_card.state, None);

    let gba_core = icon_title(
        "CTR-H-GBA001",
        Starts {
            path: "/gba/Green Gem.gba".into(),
            is_there: Some(true),
            runner: Runner::Core(CoreInfo { key: "mgba".into(), version: Some(1), mode: CoreMode::Own }),
            ..Starts::default()
        },
    );
    let gba_card = card_of(vec![gba_core]);
    assert_eq!(gba_card.card, CardType::Gba);
    assert_eq!(value(&gba_card, Attribute::Type), words(Label::TitleTypeGbaGame, Tone::Plain));
    assert_eq!(value(&gba_card, Attribute::Via), plain("mGBA"));
    assert_eq!(value(&gba_card, Attribute::Runs), words(Label::RunsEmulated, Tone::Plain));

    let unmarked_gba = icon_title(
        "CTR-H-GBA002",
        Starts { path: "/gba/Green Gem.gba".into(), is_there: Some(true), ..Starts::default() },
    );
    let bare_gba = card_of(vec![unmarked_gba]);
    assert_eq!(bare_gba.card, CardType::Gba);
    assert_eq!((value(&bare_gba, Attribute::Via), value(&bare_gba, Attribute::Runs)), (dash(), dash()));

    // Unmarked GB icon uses an installed core when present.
    let bench = Bench::on_console("card-unmarked-gb", &answered(), Fake::new());
    let gb = icon_title(
        "CTR-H-GB0001",
        Starts { path: "/roms/gb/Pocket Lantern.gb".into(), is_there: Some(true), ..Starts::default() },
    );
    let family = &families(vec![gb], &Facts::default())[0];
    let frame = Frame::new(&bench.app, &bench.view);
    let bare_gb = bench.nav.titles.family_card(&frame, family, &News::default(), Recorded::default());
    assert_eq!(value(&bare_gb, Attribute::Type), words(Label::SystemGb, Tone::Plain));
    assert_eq!(value(&bare_gb, Attribute::Via), dash());
    assert_eq!(value(&bare_gb, Attribute::Runs), words(Label::RunsEmulated, Tone::Plain));
    installed(&bench, &[GAMBATTE]);
    let paired_gb = bench.nav.titles.family_card(&frame, family, &News::default(), Recorded::default());
    assert_eq!(value(&paired_gb, Attribute::Via), plain("Gambatte"));
}

#[test]
fn every_retro_core_fits_unclipped_in_the_older_card_via_cell() {
    use server::platform::{CoreInfo, CoreMode, Runner};
    use ui::canvas::record;
    use ui::model::{BottomScreen, TitleFilter, TitlePanel};
    use ui::screens::{BOTTOM, draw_bottom};
    use ui::{Canvas, Language};

    let (mut seen, mut clipped) = (BTreeSet::new(), Vec::new());
    for system in System::ALL {
        let path = format!("{}/Pocket.{}", system.folder(), system.endings()[0]);
        for core in system.cores().iter().filter(|core| seen.insert(core.key)) {
            assert!(!core.short_name().contains("Libretro"), "{}: {}", core.key, core.short_name());
            let runner = Runner::Core(CoreInfo { key: core.key.into(), version: Some(1), mode: CoreMode::Own });
            let starts = Starts { path: path.clone(), is_there: Some(true), runner, ..Starts::default() };
            let item = Some(card_of(vec![Title { starts: Some(Arc::new(starts)), ..title(ICON, Media::Sd) }]));
            let panel = TitlePanel {
                item,
                position: "1 of 1".into(),
                filter: TitleFilter::RetroGames,
                shift: 0,
                actions: Vec::new(),
                is_searched: false,
            };
            let screen = BottomScreen {
                tab: Tab::Titles,
                body: Bottom::TitlePanel(panel),
                prompt: None,
                flow: None,
                held: None,
            };
            let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
            canvas.set_language(Language::DEFAULT);
            record::start();
            draw_bottom(&mut canvas, &screen);
            let lost: Vec<_> = record::finish().into_iter().filter(|clip| clip.whole == core.short_name()).collect();
            if !lost.is_empty() {
                clipped.push(format!("{}: {:?}", core.key, lost[0].shown));
            }
        }
    }
    assert_eq!(seen.len(), 28);
    assert!(clipped.is_empty(), "cores clipped in Via:\n{}", clipped.join("\n"));
}
