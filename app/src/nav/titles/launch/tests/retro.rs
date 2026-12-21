//! Launching an older system's game through a RetroArch core title.

mod alone;
mod cut;
mod record;

use std::sync::Arc;
use std::time::{Duration, Instant};

use server::failure::Failure;
use server::lock::LockExt;
use server::platform::{Fs, Media, Power};
use server::retroarch;
use server::titles::kept::Build;
use ui::Label;
use ui::model::{Key, Tab, Touch};

use super::{Shelf, menu, open_cell, pick, powered, refused};
use crate::language;
use crate::nav::files::actions::Action;
use crate::nav::tests::{choose, confirm, on, prompt, select, words};
use crate::platform::Platform;
use crate::tests::{Bench, answered};
use crate::whole::FsExt;

const GAME: &str = "/roms/nes/Star Quest.nes";
const NAME: &str = "Star Quest";
const FCEUMM: u64 = 0x0004_0000_0BAC_0300;
const NESTOPIA: u64 = 0x0004_0000_0BAC_0400;
const QUICKNES: u64 = 0x0004_0000_0BAC_0F00;
const GAMBATTE: u64 = 0x0004_0000_0BAC_0100;
const GENESIS_PLUS_GX: u64 = 0x0004_0000_0BAC_0600;
const BLUEMSX: u64 = 0x0004_0000_0BAC_9A00;
/// The older systems' filter's place among the chips.
const RETRO_CHIP: usize = 4;

/// Writes `bytes` to `path`, making its folders.
fn put(sd: &dyn Fs, path: &str, bytes: &[u8]) {
    sd.mkdirs(server::paths::parent(path)).unwrap();
    sd.write_all(path, bytes).unwrap();
}

/// Lists `ids` installed on `media`.
fn installed(bench: &Bench, ids: &[u64], media: Media) {
    let builds = ids.iter().map(|id| Build { id: *id, media, version: 0, size: 0 }).collect();
    bench.fake.listing().list(&Shelf(builds), None).unwrap();
}

/// Titles on the game at `game`, the cores `ids` installed.
fn on_game(name: &str, game: &str, ids: &[u64]) -> Bench {
    let mut bench = on(name, Tab::Home);
    put(bench.app.sd.as_ref(), game, b"NES\x1a");
    installed(&bench, ids, Media::Sd);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(RETRO_CHIP));
    bench.screens();
    pick(&mut bench, server::paths::stem(server::paths::name(game)));
    bench
}

/// Launch chosen from the game's options.
fn launch(bench: &mut Bench) {
    bench.press(Key::A);
    assert_eq!(menu(bench)[0], (language::string(Label::TitleLaunch), true));
    bench.tap(Touch::Row(0));
}

/// The jump that starts `game` in the core `id`.
fn jump(id: u64, game: &str) -> Power {
    Power::LaunchWith(id, Media::Sd, Arc::new(retroarch::handoff(game).unwrap()))
}

/// The failure's message and fix as the refusal shows them.
fn told(failure: Failure) -> (String, String) {
    let capital = |text: &str| text[..1].to_uppercase() + &text[1..];
    (capital(language::cause_of(failure)), capital(&language::string(failure.fix_label())))
}

#[test]
fn the_question_names_the_core_then_it_starts_with_the_game() {
    let mut bench = on_game("retro-launch", GAME, &[FCEUMM]);
    launch(&mut bench);
    let (title, name, lines) = words(&prompt(&mut bench));
    assert_eq!((title.as_str(), name.as_str()), ("Launch?", NAME));
    assert_eq!(lines, ["Closes KGB; RetroArch starts it with FCeumm Libretro"]);
    assert!(powered(&bench).is_empty(), "nothing starts before the answer");
    confirm(&mut bench);
    assert_eq!(powered(&bench), [jump(FCEUMM, GAME)]);
    assert_eq!(bench.logged(), format!("LAUNCH {GAME}"));
}

#[test]
fn the_first_core_installed_in_the_tables_order_starts_it() {
    let mut bench = on_game("retro-order", GAME, &[QUICKNES, NESTOPIA]);
    launch(&mut bench);
    assert_eq!(words(&prompt(&mut bench)).2, ["Closes KGB; RetroArch starts it with Nestopia Libretro"]);
    confirm(&mut bench);
    assert_eq!(powered(&bench), [jump(NESTOPIA, GAME)]);
}

#[test]
fn the_card_names_the_system_and_neither_code_nor_save() {
    let cell = |item: &ui::model::TitleDetail, attribute: ui::model::Attribute| {
        item.cells.iter().find(|cell| cell.attribute == attribute).map(|cell| cell.value.clone())
    };
    let text = |words: &str, tone| Some(ui::model::CellValue::Text(words.to_string(), tone));
    let mut bench = on_game("retro-card", "/roms/snes/Sky Racer.sfc", &[]);
    let (_, bottom) = bench.screens();
    let ui::model::Bottom::TitlePanel(panel) = bottom.body else { panic!("not the title card") };
    let item = panel.item.unwrap();
    assert_eq!(item.card, ui::model::CardType::Older);
    assert_eq!(cell(&item, ui::model::Attribute::Type), text("Retro game", ui::model::Tone::Plain));
    assert_eq!(cell(&item, ui::model::Attribute::Form), text("SNES file", ui::model::Tone::Plain));
    assert_eq!(cell(&item, ui::model::Attribute::Via), text("—", ui::model::Tone::Muted));
    assert_eq!(cell(&item, ui::model::Attribute::Runs), text("Emulated", ui::model::Tone::Plain));
    assert_eq!(cell(&item, ui::model::Attribute::Encryption), text("—", ui::model::Tone::Muted));
    assert_eq!(cell(&item, ui::model::Attribute::Code), None);
    let mut with_core = on_game("retro-card-core", GAME, &[FCEUMM]);
    let (_, bottom) = with_core.screens();
    let ui::model::Bottom::TitlePanel(panel) = bottom.body else { panic!("not the title card") };
    let item = panel.item.unwrap();
    assert_eq!(cell(&item, ui::model::Attribute::Via), text("FCeumm Libretro", ui::model::Tone::Plain));
}

#[test]
fn without_a_core_the_refusal_names_the_system_and_a_core() {
    let mut bench = on_game("retro-no-core", GAME, &[]);
    launch(&mut bench);
    let said =
        ("No RetroArch core for NES games".to_string(), "Install one as a title, such as FCeumm Libretro".to_string());
    assert_eq!(refused(&mut bench), said);
    let mut bench = on_game("retro-no-core-sfc", "/roms/snes/Sky Racer.sfc", &[FCEUMM]);
    launch(&mut bench);
    let said = ("No RetroArch core for Super NES games".into(), "Install one as a title, such as Snes9x 2010".into());
    assert_eq!(refused(&mut bench), said);
}

#[test]
fn a_core_of_the_system_not_taking_the_ending_is_refused_by_the_ending() {
    let mut bench = on_game("retro-no-core-sgb", "/roms/gb/Pocket Hero.SGB", &[GAMBATTE]);
    launch(&mut bench);
    let said = ("No installed Game Boy core opens .sgb files".into(), "Install one as a title, such as Gearboy".into());
    assert_eq!(refused(&mut bench), said);
    // Another system's core that opens the ending changes nothing.
    let mut bench = on_game("retro-no-core-rom", "/roms/sms/Kid.rom", &[GENESIS_PLUS_GX, BLUEMSX]);
    launch(&mut bench);
    let said =
        ("No installed Master System core opens .rom files".into(), "Install one as a title, such as SMSplus".into());
    assert_eq!(refused(&mut bench), said);
}

#[test]
fn each_guard_refuses_before_the_question_and_starts_nothing() {
    // Three folders deep, past the 511 bytes RetroArch takes.
    let folder = "a".repeat(165);
    let long = format!("/roms/nes/{folder}/{folder}/{folder}/Long.nes");
    let cases = [
        ("retro-letters", "/roms/nes/Hack.zip#1.nes", Failure::CorePathUnreadable),
        ("retro-long", long.as_str(), Failure::CorePathTooLong),
    ];
    for (name, game, failure) in cases {
        let mut bench = on_game(name, game, &[FCEUMM]);
        launch(&mut bench);
        assert_eq!(refused(&mut bench), told(failure), "{name}");
    }
    // RetroArch reads a folder named so as an archive too.
    let mut bench = on_game("retro-archive-folder", "/roms/nes/Pack.zip#1/Game.nes", &[FCEUMM]);
    launch(&mut bench);
    let said = ("Path RetroArch cannot open".to_string(), "Rename the file or its folder".to_string());
    assert_eq!(refused(&mut bench), said);
    let mut gone = on_game("retro-gone-before", GAME, &[FCEUMM]);
    gone.app.sd.remove_file(GAME).unwrap();
    launch(&mut gone);
    assert_eq!(refused(&mut gone), told(Failure::NotFound));
}

#[test]
fn what_changes_after_the_question_starts_nothing_and_the_app_stays() {
    let mut gone = on_game("retro-gone-after", GAME, &[FCEUMM]);
    launch(&mut gone);
    gone.app.sd.remove_file(GAME).unwrap();
    confirm(&mut gone);
    assert!(powered(&gone).is_empty());
    assert_eq!(gone.logged(), format!("LAUNCH {GAME}: not found"));
    let mut removed = on_game("retro-core-removed", GAME, &[FCEUMM]);
    launch(&mut removed);
    removed.fake.listing().forget();
    installed(&removed, &[], Media::Sd);
    confirm(&mut removed);
    assert!(powered(&removed).is_empty());
    assert_eq!(removed.logged(), format!("LAUNCH {GAME}: no RetroArch core title installed"));
    let mut refused = on_game("retro-jump-refused", GAME, &[FCEUMM]);
    launch(&mut refused);
    refused.fake.host.power.locked().push(Power::Off);
    confirm(&mut refused);
    assert!(refused.logged().starts_with(&format!("LAUNCH {GAME}: ")));
}

#[test]
fn files_offers_no_launch_on_a_hidden_or_side_file_even_when_shown() {
    let mut settings = answered();
    settings.files.has_hidden = true;
    let mut bench = Bench::new("retro-files-hidden", Some(&settings));
    for name in ["/Star Quest.nes", "/._Star Quest.nes", "/.Moon Base.nes"] {
        put(bench.app.sd.as_ref(), name, b"NES\x1a");
    }
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    let launch = language::string(Label::ActionLaunch);
    assert_eq!(open_cell(&mut bench, "Star Quest.nes").0, launch);
    bench.press(Key::B);
    for name in ["._Star Quest.nes", ".Moon Base.nes"] {
        assert_ne!(open_cell(&mut bench, name).0, launch, "{name}");
        bench.press(Key::B);
    }
}

#[test]
fn files_offers_launch_on_a_mega_drive_md_file_only_once_read_as_no_text() {
    let mut bench = on("retro-files-md", Tab::Home);
    let sd = bench.app.sd.as_ref();
    put(sd, "/roms/gen/README.md", b"# Racers");
    put(sd, "/roms/gen/Road Blaster.md", &[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    for folder in ["roms", "gen"] {
        select(&mut bench, folder);
        bench.press(Key::A);
    }
    let launch = language::string(Label::ActionLaunch);
    assert_ne!(open_cell(&mut bench, "Road Blaster.md").0, launch, "not read yet: text");
    bench.press(Key::B);
    read_at_rest(&mut bench, "Road Blaster.md");
    assert_eq!(open_cell(&mut bench, "Road Blaster.md"), (launch.clone(), true));
    bench.press(Key::B);
    read_at_rest(&mut bench, "README.md");
    assert_ne!(open_cell(&mut bench, "README.md").0, launch);
}

/// Rests the Files cursor on `name` until it is read.
fn read_at_rest(bench: &mut Bench, name: &str) {
    select(bench, name);
    while bench.nav.files.until().is_some_and(|until| Instant::now() < until) {
        std::thread::sleep(Duration::from_millis(5));
    }
    bench.screens();
    bench.screens();
}

#[test]
fn files_offers_the_same_launch_for_an_older_systems_game_on_the_sd_card() {
    let mut bench = on("retro-files", Tab::Home);
    let sd = bench.app.sd.as_ref();
    put(sd, "/Star Quest.nes", b"NES\x1a");
    put(sd, "/README.md", b"# Notes");
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    let launch = language::string(Label::ActionLaunch);
    assert_eq!(open_cell(&mut bench, "Star Quest.nes"), (launch.clone(), true));
    bench.press(Key::B);
    assert_ne!(open_cell(&mut bench, "README.md").0, launch, "Markdown stays text outside the folder");
    bench.press(Key::B);
    // Before the titles are read, the launch waits for them.
    choose(&mut bench, "Star Quest.nes", Action::Open);
    assert_eq!(refused(&mut bench), told(Failure::TitlesUnread));
    installed(&bench, &[FCEUMM], Media::Nand);
    choose(&mut bench, "Star Quest.nes", Action::Open);
    let (title, name, lines) = words(&prompt(&mut bench));
    assert_eq!((title.as_str(), name.as_str(), lines.len()), ("Launch?", "Star Quest.nes", 1));
    confirm(&mut bench);
    let handoff = Arc::new(retroarch::handoff("/Star Quest.nes").unwrap());
    assert_eq!(powered(&bench), [Power::LaunchWith(FCEUMM, Media::Nand, handoff)]);
}
