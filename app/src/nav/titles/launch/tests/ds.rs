//! Launching a DS game file through TWiLight Menu++.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::card::dirs;
use server::config::Settings;
use server::failure::Failure;
use server::homebrew::games::{GameFolder, Games, Holds, Reading};
use server::homebrew::{Release, Releases};
use server::lock::LockExt;
use server::platform::{Fs, Media, Power};
use server::state::Finished;
use server::storage::{AUTORUN_FILE, CHECKED_FILE, RELEASES_FILE};
use server::time::Formats;
use server::titles::kept::Build;
use server::titles::rows::Row;
use server::titles::title_type::TitleType;
use ui::Label;
use ui::model::{Key, Tab, Touch};

use super::{Shelf, menu, open_cell, pick, powered, refused};
use crate::buttons::Buttons;
use crate::language;
use crate::nav::files::actions::Action;
use crate::nav::tests::{choose, confirm, on, prompt, select, words};
use crate::nav::{Flow, Keys};
use crate::period::CONFIRM_GUARD;
use crate::platform::Platform;
use crate::remote::Source;
use crate::tests::{Bench, answered, card};
use crate::whole::FsExt;

const TWILIGHT: u64 = 0x0004_8004_5352_4C41;
const SETTINGS: &str = "/_nds/TWiLightMenu/settings.ini";
const BOOTSTRAP: &str = "/_nds/nds-bootstrap-release.nds";
const HOMEBREW_BOOTSTRAP: &str = "/_nds/nds-bootstrap-hb-release.nds";
const MENU: &str = "/_nds/TWiLightMenu/main.srldr";
const GAME: &str = "/roms/nds/Dash Kart.nds";
/// TWiLight Menu++'s file once it has started a game.
const WRITTEN: &str = "[SRLOADER]\r\nROM_FOLDER = sd:/roms/nds\r\nAUTORUNGAME = 0\r\n";
/// The DS games filter's place among the chips.
const DS_CHIP: usize = 2;
const NAME: &str = "DASH KART";
/// A name TWiLight Menu++ cannot read, and its save.
const UNREADABLE: &str = "/roms/nds/Dash \u{1F3AE} Kart.nds";
const UNREADABLE_SAVE: &str = "/roms/nds/saves/Dash \u{1F3AE} Kart.sav";
/// How long noting a rename for undo may take.
const NOTE_WAIT: Duration = Duration::from_secs(5);

/// The kept table: TWiLight Menu++'s row alone.
fn table() -> String {
    let reading = Reading { file: SETTINGS.into(), key: "ROM_FOLDER".into() };
    let folder = GameFolder { holds: Holds::DsGames, default: "/roms/nds".into(), reading: Some(reading) };
    let games = Games { folders: vec![folder], ..Games::default() };
    let release = Release { name: "TWiLight Menu++".into(), ids: vec![TWILIGHT], games, ..Release::default() };
    Releases { checked: 1, releases: vec![release] }.serialize()
}

/// A retail game's header: Nintendo's tools set both hooks.
fn header() -> Vec<u8> {
    let mut bytes = vec![0; 0x200];
    bytes[..NAME.len()].copy_from_slice(NAME.as_bytes());
    bytes[0x70..0x74].copy_from_slice(&0x0200_0A58u32.to_le_bytes());
    bytes[0x74..0x78].copy_from_slice(&0x0238_0158u32.to_le_bytes());
    bytes
}

/// A homebrew header: no hooks, code as libnds starts it.
fn homebrew_header() -> Vec<u8> {
    let mut bytes = header();
    bytes[0x70..0x78].fill(0);
    let at = u32::try_from(bytes.len()).unwrap();
    bytes[0x20..0x24].copy_from_slice(&at.to_le_bytes());
    bytes[0x24..0x2C].copy_from_slice(&[0x0200_0000u32; 2].map(u32::to_le_bytes).concat());
    bytes.extend([0xE3A0_0301u32, 0xE580_0208, 0xE3A0_0013, 0xE129_F000].iter().flat_map(|word| word.to_le_bytes()));
    bytes
}

/// TWiLight Menu++'s settings, a whole nds-bootstrap, its own program.
fn twilight() -> Vec<(&'static str, Vec<u8>)> {
    vec![(SETTINGS, WRITTEN.into()), (BOOTSTRAP, vec![1; 16 * 1024]), (MENU, vec![1; 16 * 1024])]
}

/// Writes `bytes` to `path`, making its folders.
fn put(sd: &dyn Fs, path: &str, bytes: &[u8]) {
    sd.mkdirs(server::paths::parent(path)).unwrap();
    sd.write_all(path, bytes).unwrap();
}

/// Titles on the game at `game`, with `files`, under `settings`.
fn on_game(name: &str, settings: &Settings, files: &[(&str, Vec<u8>)], game: &str) -> Bench {
    on_file(name, settings, files, (game, &header()))
}

/// Titles on the game file `game`, which holds `head`.
fn on_file(name: &str, settings: &Settings, files: &[(&str, Vec<u8>)], (game, head): (&str, &[u8])) -> Bench {
    let mut bench = Bench::new(name, Some(settings));
    let sd = bench.app.sd.as_ref();
    put(sd, RELEASES_FILE, table().as_bytes());
    put(sd, game, head);
    files.iter().for_each(|(path, bytes)| put(sd, path, bytes));
    let builds = files.iter().any(|(path, _)| *path == SETTINGS).then_some(Build {
        id: TWILIGHT,
        media: Media::Nand,
        version: 0,
        size: 0,
    });
    bench.fake.listing().list(&Shelf(builds.into_iter().collect()), None).unwrap();
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(DS_CHIP));
    bench.screens();
    pick(&mut bench, NAME);
    bench
}

/// Launch chosen from the game's options.
fn launch(bench: &mut Bench) {
    bench.press(Key::A);
    assert_eq!(menu(bench)[0], (language::string(Label::TitleLaunch), true));
    bench.tap(Touch::Row(0));
}

fn read(bench: &Bench, path: &str) -> Option<String> {
    bench.app.sd.read_all(path).ok().map(|bytes| String::from_utf8(bytes).unwrap())
}

/// Every log line, oldest first.
fn log(bench: &Bench) -> Vec<String> {
    let locale = ui::Language::DEFAULT.locale();
    bench.app.state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(locale)).collect())
}

#[test]
fn the_question_names_the_game_then_the_keys_are_written_and_twilight_menu_starts() {
    let mut bench = on_game("ds-launch", &answered(), &twilight(), GAME);
    launch(&mut bench);
    let (title, name, lines) = words(&prompt(&mut bench));
    assert_eq!((title.as_str(), name.as_str()), ("Launch?", NAME));
    let said = [Label::PromptLaunchDs, Label::PromptLaunchDsAutorun].map(language::string);
    assert_eq!(lines, said);
    assert_eq!(read(&bench, SETTINGS).as_deref(), Some(WRITTEN), "nothing is written before the answer");
    confirm(&mut bench);
    assert_eq!(powered(&bench), [Power::Launch(TWILIGHT, Media::Nand)]);
    let written = read(&bench, SETTINGS).unwrap();
    assert!(written.contains("ROM_PATH = sd:/roms/nds/Dash Kart.nds\r\n") && written.contains("AUTORUNGAME = 1\r\n"));
    assert_eq!(read(&bench, AUTORUN_FILE), Some(format!("{SETTINGS}\n0\n")));
    assert_eq!(bench.logged(), format!("LAUNCH {GAME}"));
}

#[test]
fn the_next_start_puts_the_autorun_key_back() {
    let sd = card("ds-launch-start");
    sd.mkdirs(dirs::APP).unwrap();
    answered().save(sd.as_ref(), Formats::default()).unwrap();
    put(sd.as_ref(), SETTINGS, WRITTEN.replace("= 0", "= 1").as_bytes());
    put(sd.as_ref(), AUTORUN_FILE, format!("{SETTINGS}\n0\n").as_bytes());
    let bench = Bench::on(sd);
    assert_eq!(read(&bench, SETTINGS).as_deref(), Some(WRITTEN));
    assert_eq!(read(&bench, AUTORUN_FILE), None);
    let restored = log(&bench).iter().any(|line| line == "RESTORE TWiLight Menu++ AUTORUNGAME = 0");
    assert!(restored, "{:?}", log(&bench));
}

/// The failure's message and fix as the refusal shows them.
fn told(failure: Failure) -> (String, String) {
    let capital = |text: &str| text[..1].to_uppercase() + &text[1..];
    (capital(language::cause_of(failure)), capital(&language::string(failure.fix_label())))
}

#[test]
fn each_guard_refuses_before_the_question_and_writes_nothing() {
    let [settings, bootstrap, menu] = twilight().try_into().unwrap();
    let cases = [
        ("ds-not-installed", vec![bootstrap.clone(), menu.clone()], GAME, Failure::TwilightMissing),
        ("ds-no-files", vec![settings.clone(), bootstrap.clone()], GAME, Failure::TwilightFilesMissing),
        ("ds-no-bootstrap", vec![settings.clone(), menu.clone()], GAME, Failure::BootstrapMissing),
        // No folder TWiLight Menu++ reads to move the game to.
        ("ds-path", unreadable_folder(), "/roms/\u{1F3AE}/Kart.nds", Failure::GamePathUnwritable),
    ];
    for (name, files, game, failure) in cases {
        let mut bench = on_game(name, &answered(), &files, game);
        bench.press(Key::A);
        bench.tap(Touch::Row(0));
        assert_eq!(refused(&mut bench), told(failure), "{name}");
        let kept = files.iter().find(|(path, _)| *path == SETTINGS).map(|(_, bytes)| bytes.clone());
        let after = (bench.app.sd.read_all(SETTINGS).ok(), read(&bench, AUTORUN_FILE));
        assert_eq!(after, (kept, None), "{name}");
        assert!(bench.app.sd.stat(game).is_ok(), "{name}");
    }
    assert_eq!(told(Failure::TwilightMissing).0, "No TWiLight Menu++ title installed");
}

/// Settings naming a DS games folder TWiLight Menu++ cannot read.
fn unreadable_folder() -> Vec<(&'static str, Vec<u8>)> {
    let mut files = twilight();
    files[0].1 = WRITTEN.replace("roms/nds", "roms/\u{1F3AE}").into_bytes();
    files
}

/// The rename question's title, lines and A button.
fn rename_asked(bench: &mut Bench) -> (String, Vec<String>, String) {
    let asked = prompt(bench);
    let (title, name, lines) = words(&asked);
    assert_eq!(name, NAME);
    assert_eq!(asked.cancel.label, language::string(Label::ButtonKeep));
    (title, lines, asked.confirm.expect("a rename button").label)
}

/// Waits for the rename's undo entry; the files it restores.
fn undone(bench: &Bench) -> usize {
    let until = Instant::now() + NOTE_WAIT;
    let kept = loop {
        let noted = bench.app.state.finished().into_iter().find_map(|finished| match finished {
            Finished::Job(job) => job.undo,
            Finished::Install(_) => None,
        });
        match noted {
            Some(kept) => break kept,
            None if Instant::now() < until => std::thread::sleep(Duration::from_millis(1)),
            None => panic!("no undo entry"),
        }
    };
    server::undo::restore(bench.app.sd.as_ref(), &bench.app.state, kept).unwrap().placed.len()
}

#[test]
fn an_unreadable_name_is_renamed_with_its_save_then_the_launch_is_asked() {
    let mut files = twilight();
    files.push((UNREADABLE_SAVE, b"save".to_vec()));
    let mut bench = on_game("ds-rename", &answered(), &files, UNREADABLE);
    launch(&mut bench);
    let (title, lines, button) = rename_asked(&mut bench);
    assert_eq!((title.as_str(), button.as_str()), ("Rename to launch?", "Rename"));
    let said = [
        language::string(Label::PromptRenameLetters),
        "New name: Dash Kart.nds".to_string(),
        "Renamed with it: save".to_string(),
    ];
    assert_eq!(lines, said);
    assert!(bench.app.sd.stat(UNREADABLE).is_ok(), "nothing moves before the answer");
    confirm(&mut bench);
    let (title, name, lines) = words(&prompt(&mut bench));
    assert_eq!((title.as_str(), name.as_str(), lines.len()), ("Launch?", NAME, 2));
    let saved = read(&bench, "/roms/nds/saves/Dash Kart.sav");
    assert_eq!((read(&bench, UNREADABLE_SAVE), saved.as_deref()), (None, Some("save")));
    assert!(bench.app.sd.stat(GAME).is_ok() && bench.app.sd.stat(UNREADABLE).is_err());
    let renamed = log(&bench).into_iter().filter(|line| line.starts_with("RENAME ")).collect::<Vec<_>>();
    assert_eq!(renamed, ["RENAME /roms/nds/saves/Dash Kart.sav", "RENAME /roms/nds/Dash Kart.nds"]);
    confirm(&mut bench);
    assert_eq!(powered(&bench), [Power::Launch(TWILIGHT, Media::Nand)]);
    assert!(read(&bench, SETTINGS).unwrap().contains("ROM_PATH = sd:/roms/nds/Dash Kart.nds\r\n"));
    // One undo brings both names back.
    assert_eq!(undone(&bench), 2);
    assert!(bench.app.sd.stat(UNREADABLE).is_ok() && bench.app.sd.stat(UNREADABLE_SAVE).is_ok());
}

#[test]
fn keep_leaves_every_name_and_launches_nothing() {
    let mut bench = on_game("ds-rename-keep", &answered(), &twilight(), UNREADABLE);
    launch(&mut bench);
    assert_eq!(rename_asked(&mut bench).2, "Rename");
    bench.press(Key::B);
    assert!(bench.app.sd.stat(UNREADABLE).is_ok() && bench.app.sd.stat(GAME).is_err());
    assert!(powered(&bench).is_empty() && read(&bench, AUTORUN_FILE).is_none());
}

/// Game and save in a folder TWiLight Menu++ cannot read.
fn in_unreadable_folder(name: &str) -> Bench {
    let mut bench = on(name, Tab::Home);
    let sd = bench.app.sd.as_ref();
    put(sd, RELEASES_FILE, table().as_bytes());
    put(sd, "/\u{1F3AE}/Dash Kart.nds", &header());
    put(sd, "/\u{1F3AE}/saves/Dash Kart.sav", b"save");
    twilight().iter().for_each(|(path, bytes)| put(sd, path, bytes));
    let build = Build { id: TWILIGHT, media: Media::Nand, version: 0, size: 0 };
    bench.fake.listing().list(&Shelf(vec![build]), None).unwrap();
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    select(&mut bench, "\u{1F3AE}");
    bench.press(Key::A);
    bench.screens();
    bench
}

#[test]
fn a_game_in_a_folder_twilight_menu_cannot_read_moves_to_its_ds_games_folder() {
    let mut bench = in_unreadable_folder("ds-move");
    choose(&mut bench, "Dash Kart.nds", Action::Open);
    let asked = prompt(&mut bench);
    let (title, name, lines) = words(&asked);
    assert_eq!((title.as_str(), name.as_str()), ("Move to launch?", "Dash Kart.nds"));
    let said = [
        language::string(Label::PromptRenameFolderLetters),
        "Moves to the DS games folder: /roms/nds/Dash Kart.nds".to_string(),
        "Moved with it: save".to_string(),
    ];
    assert_eq!((lines.as_slice(), asked.confirm.unwrap().label.as_str()), (said.as_slice(), "Move"));
    confirm(&mut bench);
    assert_eq!(words(&prompt(&mut bench)).0, "Launch?");
    assert_eq!(read(&bench, "/roms/nds/saves/Dash Kart.sav").as_deref(), Some("save"));
    confirm(&mut bench);
    assert!(read(&bench, SETTINGS).unwrap().contains("ROM_PATH = sd:/roms/nds/Dash Kart.nds\r\n"));
}

#[test]
fn without_settings_the_question_is_the_same_and_the_launch_writes_them() {
    let mut bench = on_game("ds-unstarted", &answered(), &twilight(), GAME);
    bench.app.sd.remove_file(SETTINGS).unwrap();
    launch(&mut bench);
    let (title, _, lines) = words(&prompt(&mut bench));
    assert_eq!((title.as_str(), lines.len()), ("Launch?", 2));
    assert_eq!(read(&bench, SETTINGS), None, "nothing is written before the answer");
    confirm(&mut bench);
    assert_eq!(powered(&bench), [Power::Launch(TWILIGHT, Media::Nand)]);
    let written = read(&bench, SETTINGS).unwrap();
    assert!(written.starts_with("[SRLOADER]\r\nROM_PATH = sd:/roms/nds/Dash Kart.nds\r\n"), "{written}");
    assert!(written.ends_with("AUTORUNGAME = 1\r\nLANGUAGE_SET = 1\r\nREGION_SET = 1\r\n"), "{written}");
}

#[test]
fn a_game_gone_after_the_question_writes_nothing_and_the_app_stays() {
    let mut bench = on_game("ds-gone", &answered(), &twilight(), GAME);
    launch(&mut bench);
    bench.app.sd.remove_file(GAME).unwrap();
    confirm(&mut bench);
    assert!(powered(&bench).is_empty());
    assert_eq!((read(&bench, SETTINGS).as_deref(), read(&bench, AUTORUN_FILE)), (Some(WRITTEN), None));
    assert_eq!(bench.logged(), format!("LAUNCH {GAME}: not found"));
}

#[test]
fn a_refused_jump_puts_the_autorun_key_back_at_once() {
    let mut bench = on_game("ds-refused", &answered(), &twilight(), GAME);
    launch(&mut bench);
    bench.fake.host.power.locked().push(Power::Off);
    confirm(&mut bench);
    assert_eq!(
        (read(&bench, SETTINGS).unwrap().contains("AUTORUNGAME = 0\r\n"), read(&bench, AUTORUN_FILE)),
        (true, None)
    );
    assert!(log(&bench).iter().any(|line| line.starts_with(&format!("LAUNCH {GAME}: "))));
}

#[test]
fn files_offers_the_same_launch_for_a_ds_game_on_the_sd_card() {
    let mut bench = on("ds-files", Tab::Home);
    let sd = bench.app.sd.as_ref();
    put(sd, RELEASES_FILE, table().as_bytes());
    put(sd, "/Dash Kart.nds", &header());
    put(sd, "/Race.gba", b"data");
    twilight().iter().for_each(|(path, bytes)| put(sd, path, bytes));
    let build = Build { id: TWILIGHT, media: Media::Nand, version: 0, size: 0 };
    bench.fake.listing().list(&Shelf(vec![build]), None).unwrap();
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    let launch = language::string(Label::ActionLaunch);
    assert_eq!(open_cell(&mut bench, "Dash Kart.nds"), (launch.clone(), true));
    bench.press(Key::B);
    assert_ne!(open_cell(&mut bench, "Race.gba").0, launch);
    bench.press(Key::B);
    choose(&mut bench, "Dash Kart.nds", Action::Open);
    let (title, name, lines) = words(&prompt(&mut bench));
    assert_eq!((title.as_str(), name.as_str(), lines.len()), ("Launch?", "Dash Kart.nds", 2));
    confirm(&mut bench);
    assert_eq!(powered(&bench), [Power::Launch(TWILIGHT, Media::Nand)]);
    assert!(read(&bench, SETTINGS).unwrap().contains("ROM_PATH = sd:/Dash Kart.nds\r\n"));
}

/// `key` pressed and let go on a watching page.
fn from_page(bench: &mut Bench, key: Key) -> Flow {
    let bit = Buttons::from(key);
    bench.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page))
}

/// A page's A and Y leave `title` open.
fn page_cannot_answer(bench: &mut Bench, title: &str) {
    assert_eq!(words(&prompt(bench)).0, title);
    // The guard against a hasty answer is over.
    bench.nav.ask_since = Instant::now().checked_sub(CONFIRM_GUARD).unwrap();
    for key in [Key::A, Key::Y] {
        assert!(matches!(from_page(bench, key), Flow::Stay), "{title}: {key:?}");
        assert_eq!(words(&prompt(bench)).0, title, "{title}: still asked after {key:?}");
    }
    assert!(powered(bench).is_empty() && read(bench, AUTORUN_FILE).is_none(), "{title}: nothing started");
}

#[test]
fn a_watching_page_cannot_answer_the_launch_rename_or_move_question() {
    let mut launching = on_game("ds-page-launch", &answered(), &twilight(), GAME);
    launch(&mut launching);
    page_cannot_answer(&mut launching, "Launch?");
    confirm(&mut launching);
    assert_eq!(powered(&launching), [Power::Launch(TWILIGHT, Media::Nand)], "the console's A starts it");

    let mut renaming = on_game("ds-page-rename", &answered(), &twilight(), UNREADABLE);
    launch(&mut renaming);
    page_cannot_answer(&mut renaming, "Rename to launch?");
    assert!(renaming.app.sd.stat(UNREADABLE).is_ok() && renaming.app.sd.stat(GAME).is_err(), "nothing renamed");
    confirm(&mut renaming);
    assert!(
        words(&prompt(&mut renaming)).0 == "Launch?" && renaming.app.sd.stat(GAME).is_ok(),
        "the console's A renames"
    );

    let mut moving = in_unreadable_folder("ds-page-move");
    choose(&mut moving, "Dash Kart.nds", Action::Open);
    page_cannot_answer(&mut moving, "Move to launch?");
    assert!(
        moving.app.sd.stat("/\u{1F3AE}/Dash Kart.nds").is_ok() && moving.app.sd.stat(GAME).is_err(),
        "nothing moved"
    );
    confirm(&mut moving);
    assert!(words(&prompt(&mut moving)).0 == "Launch?" && moving.app.sd.stat(GAME).is_ok(), "the console's A moves");
}

const CHEATS: &str = "/_nds/nds-bootstrap/cheatData.bin";
const WIDESCREEN: &str = "/_nds/nds-bootstrap/wideCheatData.bin";

/// TWiLight Menu++'s files, and codes it built for another game.
fn with_other_codes() -> Vec<(&'static str, Vec<u8>)> {
    let named = b"[NDS-BOOTSTRAP]\r\nNDS_PATH = sd:/roms/nds/Old.nds\r\n".to_vec();
    let codes = [("/_nds/nds-bootstrap.ini", named), (CHEATS, vec![0, 0, 0, 0xCF]), (WIDESCREEN, vec![0, 0, 0, 0xCF])];
    [twilight(), codes.into(), vec![(CHECKED_FILE, Vec::new())]].concat()
}

/// Launch asked from Files, the game at the card's root.
fn launched_from_files(name: &str, files: &[(&str, Vec<u8>)], head: &[u8]) -> Bench {
    let mut bench = on(name, Tab::Home);
    let sd = bench.app.sd.as_ref();
    put(sd, RELEASES_FILE, table().as_bytes());
    put(sd, "/Dash Kart.nds", head);
    files.iter().for_each(|(path, bytes)| put(sd, path, bytes));
    let build = Build { id: TWILIGHT, media: Media::Nand, version: 0, size: 0 };
    bench.fake.listing().list(&Shelf(vec![build]), None).unwrap();
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    choose(&mut bench, "Dash Kart.nds", Action::Open);
    bench
}

#[test]
fn both_jumps_from_titles_and_files_remove_another_games_codes_and_say_so_next() {
    for as_homebrew in [false, true] {
        for from_files in [false, true] {
            let name = format!("ds-codes-{as_homebrew}-{from_files}");
            let mut bench = if from_files {
                launched_from_files(&name, &with_other_codes(), &header())
            } else {
                let mut bench = on_game(&name, &answered(), &with_other_codes(), GAME);
                launch(&mut bench);
                bench
            };
            bench.fake.runs_as_homebrew.store(as_homebrew, Ordering::Relaxed);
            confirm(&mut bench);
            assert_eq!(powered(&bench), [Power::Launch(TWILIGHT, Media::Nand)], "{name}");
            assert_eq!((read(&bench, CHEATS), read(&bench, WIDESCREEN)), (None, None), "{name}");
            let next = Bench::on(bench.app.sd.clone());
            let said = [CHEATS, WIDESCREEN].map(|path| format!("REMOVE {path}"));
            assert!(said.iter().all(|line| log(&next).contains(line)), "{name}: {:?}", log(&next));
        }
    }
}

#[test]
fn a_ds_file_typed_homebrew_is_asked_and_started_as_a_ds_game() {
    let (homebrew, files) = (homebrew_header(), [twilight(), vec![(HOMEBREW_BOOTSTRAP, vec![1; 16 * 1024])]].concat());
    let mut bench = on_file("ds-launch-homebrew", &answered(), &files, (GAME, &homebrew));
    let Some(Row::Rom { rom, .. }) = bench.nav.titles.current_row() else { panic!("no game file row") };
    assert_eq!(TitleType::of_rom(rom), TitleType::Homebrew);
    launch(&mut bench);
    let said = [Label::PromptLaunchDs, Label::PromptLaunchDsAutorun].map(language::string);
    let started = |mut bench: Bench| {
        let (title, _, lines) = words(&prompt(&mut bench));
        assert_eq!((title.as_str(), lines), ("Launch?", said.to_vec()));
        confirm(&mut bench);
        assert_eq!(powered(&bench), [Power::Launch(TWILIGHT, Media::Nand)]);
        let written = read(&bench, SETTINGS).unwrap();
        assert!(written.contains("AUTORUNGAME = 1\r\n") && written.contains("HOMEBREW_BOOTSTRAP = 1\r\n"));
    };
    started(bench);
    started(launched_from_files("ds-launch-homebrew-files", &files, &homebrew));
}
