//! RetroArch started alone from an older system's game.

use server::failure::Failure;
use server::lock::LockExt;
use server::platform::{Media, Power};
use server::state::{Job, Kind, Note, Reach, Subject};
use server::storage::PLAYS_FILE;
use ui::model::{Bottom, Key, Touch};
use ui::{Label, Language};

use super::{FCEUMM, GAMBATTE, GAME, NESTOPIA, QUICKNES, launch, on_game};
use crate::language;
use crate::nav::tests::{confirm, prompt, words};
use crate::nav::titles::launch::tests::{menu, powered, refused};
use crate::platform::Platform;
use crate::tests::Bench;
use crate::whole::FsExt;

/// Launch RetroArch chosen from the game's options.
fn alone(bench: &mut Bench) {
    bench.press(Key::A);
    assert_eq!(menu(bench)[2], (language::string(Label::TitleLaunchRetroarch), true));
    bench.tap(Touch::Row(2));
}

#[test]
fn it_asks_launchs_question_saying_the_core_starts_without_a_game() {
    let mut bench = on_game("retro-alone-asks", GAME, &[FCEUMM]);
    let running = bench.app.state.begin(Job::new(Kind::Download, Subject::Name("Big.cia".into())), 0, Reach::Anywhere);
    launch(&mut bench);
    let game = prompt(&mut bench);
    bench.press(Key::B);
    alone(&mut bench);
    let asked = prompt(&mut bench);
    assert_eq!(asked.lines[0].text, "Closes KGB; RetroArch starts FCeumm Libretro without a game");
    assert_eq!(asked.lines.len(), 3, "the transfers lines stay");
    let mut same = asked.clone();
    same.lines[0] = game.lines[0].clone();
    assert_eq!(same, game);
    bench.press(Key::B);
    assert!(matches!(bench.screens().1.body, Bottom::TitlePanel(_)), "closing the prompt returns to the card");
    drop(running);
}

#[test]
fn it_starts_launchs_core_by_the_plain_jump_and_notes_no_jump() {
    let mut bench = on_game("retro-alone-starts", GAME, &[QUICKNES, NESTOPIA]);
    alone(&mut bench);
    assert!(powered(&bench).is_empty(), "nothing starts before the answer");
    confirm(&mut bench);
    assert_eq!(powered(&bench), [Power::Launch(NESTOPIA, Media::Sd)]);
    assert_eq!(bench.logged(), "LAUNCH Nestopia Libretro");
    assert!(bench.app.sd.stat(PLAYS_FILE).is_err(), "no play file written");
}

#[test]
fn it_refuses_as_launch_for_the_core_but_never_for_the_path() {
    let mut bench = on_game("retro-alone-no-core", GAME, &[]);
    alone(&mut bench);
    let said = ("No RetroArch core for NES games".into(), "Install one as a title, such as FCeumm Libretro".into());
    assert_eq!(refused(&mut bench), said);
    let mut bench = on_game("retro-alone-ending", "/roms/gb/Pocket Hero.sgb", &[GAMBATTE]);
    alone(&mut bench);
    assert_eq!(refused(&mut bench).0, "No installed Game Boy core opens .sgb files");
    // Too long and unreadable for RetroArch, then gone: all start.
    let folder = "a".repeat(165);
    let long = format!("/roms/nes/{folder}/{folder}/{folder}/Long.nes");
    let games = [("retro-alone-long", long.as_str()), ("retro-alone-letters", "/roms/nes/Hack.zip#1.nes")];
    for (name, game) in games.into_iter().chain([("retro-alone-gone", GAME)]) {
        let mut bench = on_game(name, game, &[FCEUMM]);
        if game == GAME {
            bench.app.sd.remove_file(GAME).unwrap();
        }
        alone(&mut bench);
        assert_eq!(words(&prompt(&mut bench)).0, "Launch?", "{name}");
        confirm(&mut bench);
        assert_eq!(powered(&bench), [Power::Launch(FCEUMM, Media::Sd)], "{name}");
    }
}

#[test]
fn it_dims_on_a_stale_list_logs_play_file_notes_and_skips_launch_log_on_failure() {
    let mut stale = on_game("retro-alone-stale", GAME, &[FCEUMM]);
    stale.fake.listing().forget();
    stale.press(Key::A);
    let rows = menu(&mut stale);
    assert_eq!(rows[0], (language::string(Label::TitleLaunch), false));
    assert_eq!(rows[1], (language::string(Label::TitleLaunchAs), false));
    assert_eq!(rows[2], (language::string(Label::TitleLaunchRetroarch), false));
    stale.tap(Touch::Row(2));
    assert!(stale.screens().1.prompt.is_none());

    let mut damaged = on_game("retro-alone-damaged", GAME, &[FCEUMM]);
    damaged.app.sd.write_all(PLAYS_FILE, b"cut").unwrap();
    alone(&mut damaged);
    confirm(&mut damaged);
    let expected = Note::play_record_not_read(Failure::InvalidData).text(Language::DEFAULT.locale());
    let logged: Vec<String> = damaged
        .app
        .state
        .with_log_since(0, |fresh| fresh.lines.map(|line| line.text(Language::DEFAULT.locale())).collect());
    assert!(logged.contains(&expected), "{logged:?}");

    let mut failed = on_game("retro-alone-failed", GAME, &[FCEUMM]);
    alone(&mut failed);
    let before = failed.logged();
    failed.fake.host.power.locked().push(Power::Off);
    confirm(&mut failed);
    assert_eq!(failed.logged(), before);
}
