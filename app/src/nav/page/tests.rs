//! A page's presses that stay on the console.

use std::time::Instant;

use server::card::dirs;
use server::config::registry::{HEADINGS, LIST};
use server::config::{EditorKeys, UndoSpace};
use server::lock::LockExt;
use server::mirror::Withheld;
use server::state::{Active, Job, Kind, Reach, Subject};
use server::storage::{Change, SETTINGS_FILE};
use server::toast::Toast;
use ui::model::{Key, KeyAction, Touch};

use super::*;
use crate::buttons::Buttons;
use crate::nav::code::tests::{pinned, serving};
use crate::nav::files::actions::{Action, position};
use crate::nav::files::edit::tests::{
    NOTE, PATH, TEXT, editing, in_nand, keyboard, listed, on_card, open, page, pump, row_of, shown_keys, tap_char,
    text, vim,
};
use crate::nav::scan::tests::{chooser, scanning};
use crate::nav::tests::{at_cursor, choose, on, pass_guard, typed_line};
use crate::nav::unlock::Gate;
use crate::tests::{Bench, answered};
use crate::whole::FsExt;

mod joined;
mod prompts;

/// `key` pressed and let go on a watching page.
fn from_page(bench: &mut Bench, key: Key) -> Flow {
    let bit = Buttons::from(key);
    bench.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page))
}

fn tapped_from_page(bench: &mut Bench, touch: Touch) -> Flow {
    let none = Buttons::empty();
    bench.keys(&Keys::new(none, none, none, (none, 0), Some(touch)).by(Source::Page))
}

/// Whether the console said the press stays there.
fn refused(bench: &Bench) -> bool {
    bench.app.refusals.take_toast().is_some_and(|raised| raised.toast == Toast::ConsoleOnly)
}

#[test]
fn a_page_neither_exits_nor_stops_the_server() {
    let mut bench = on("page-home", Tab::Home);
    assert!(matches!(from_page(&mut bench, Key::Start), Flow::Stay) && refused(&bench));
    assert!(matches!(from_page(&mut bench, home::SERVER), Flow::Stay) && refused(&bench));
    assert!(bench.app.should_serve, "still serving");
    assert!(!matches!(bench.press(Key::Start), Flow::Stay) || bench.nav.ask.is_some(), "the console may");
}

#[test]
fn a_pages_b_still_closes_what_lies_over_the_first_tab() {
    let mut bench = on("page-home-back", Tab::Home);
    let job = bench.app.state.begin(Job::new(Kind::Copy, Subject::Name("a".into())), 9, Reach::Anywhere);
    let is_home = |bench: &mut Bench| matches!(bench.screens().1.body, Bottom::Home(tab) if tab.picker.is_none());
    for open in [Touch::Key(Key::A), Touch::WhenDone] {
        tapped_from_page(&mut bench, open);
        assert!(!is_home(&mut bench), "{open:?} opened nothing");
        from_page(&mut bench, Key::B);
        assert!(is_home(&mut bench) && !refused(&bench), "{open:?}");
    }
    drop(job);
}

#[test]
fn a_page_changes_no_lock_nand_or_debug_setting() {
    let mut bench = Bench::new("page-settings", Some(&answered()));
    bench.tap(Touch::Tab(Tab::System));
    bench.press(Key::Down);
    bench.press(Key::A);
    let mut kept = Vec::new();
    for _ in 0..LIST.len() - HEADINGS.len() {
        bench.press(Key::Up);
        let (top, _) = bench.screens();
        let Top::Setting(help) = &top.body else { panic!("not a setting's card") };
        if !is_kept_setting(&help.name) {
            continue;
        }
        let before = bench.app.state.settings();
        for key in [Key::A, Key::X, Key::Y, Key::Left, Key::Right] {
            from_page(&mut bench, key);
            assert!(refused(&bench), "{}: {key:?}", help.name);
        }
        assert_eq!(bench.app.state.settings(), before, "{}", help.name);
        kept.push(help.name.clone());
    }
    // Walked up from the first row, so from the last.
    let nand = ["Debug options", "NAND access"];
    let lock = ["New app password", "App password", "Sign out all browsers", "PIN"];
    assert_eq!(kept, [nand.as_slice(), &lock].concat());
}

/// On `bench`'s withheld screen, a page's presses only move.
fn takes_only_moves(bench: &mut Bench, what: &str) {
    let (top, bottom) = bench.screens();
    let withheld = bench.nav.withheld(&top, &bottom);
    assert!(withheld.top || withheld.bottom, "{what} is withheld");
    for key in [Key::A, Key::X, Key::Y, Key::Select, Key::Start, Key::Left, Key::Right] {
        assert!(matches!(from_page(bench, key), Flow::Stay) && refused(bench), "{what}: {key:?}");
    }
    let (top, bottom) = bench.screens();
    assert_eq!(bench.nav.withheld(&top, &bottom), withheld, "{what}: still shown");
    from_page(bench, Key::Down);
    assert!(!refused(bench), "{what}: a move");
}

#[test]
fn a_page_presses_nothing_but_moves_on_a_withheld_screen() {
    let (mut bench, _) = serving("page-qr", &pinned());
    from_page(&mut bench, Key::X);
    let (_, bottom) = bench.screens();
    assert!(matches!(bottom.body, Bottom::Qr(_)), "a page may open the QR code; it sees none of it");
    takes_only_moves(&mut bench, "the QR code");
    from_page(&mut bench, Key::B);
    assert!(!refused(&bench), "back is a move");
    let (_, bottom) = bench.screens();
    assert!(matches!(bottom.body, Bottom::Home(_)), "left the QR code");
}

#[test]
fn every_withheld_screen_takes_only_moves_from_a_page() {
    let mut bench = on("page-withheld", Tab::Home);
    bench.tap(Touch::Tab(Tab::Files));
    bench.nav.files.show(SETTINGS_FILE);
    assert!((0..100).any(|_| at_cursor(&mut bench) == "settings.ini"), "listed");
    from_page(&mut bench, Key::A);
    assert!(!refused(&bench), "a page may open it; it sees none of it");
    takes_only_moves(&mut bench, "the settings file");
    let mut bench = on("page-undo", Tab::Home);
    bench.app.sd.mkdirs(dirs::UNDO).unwrap();
    bench.app.sd.write_all(&server::paths::join(dirs::UNDO, "notes.txt"), b"words").unwrap();
    bench.tap(Touch::Tab(Tab::Files));
    bench.nav.files.show(dirs::UNDO);
    assert!((0..100).any(|_| at_cursor(&mut bench) == "undo"), "listed");
    bench.press(Key::A);
    assert!((0..100).any(|_| at_cursor(&mut bench) == "notes.txt"), "opened");
    takes_only_moves(&mut bench, "the undo space");
    let mut settings = answered();
    settings.is_debug = true;
    let mut bench = Bench::new("page-identifiers", Some(&settings));
    bench.tap(Touch::Tab(Tab::System));
    // Debug, then Monitor and Diagnostics.
    bench.press(Key::Up);
    bench.press(Key::A);
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.press(Key::X);
    takes_only_moves(&mut bench, "the console's identifiers");
}

#[test]
fn a_page_never_shows_the_console_identifiers() {
    let mut settings = answered();
    settings.is_debug = true;
    let mut bench = Bench::new("page-ids", Some(&settings));
    bench.tap(Touch::Tab(Tab::System));
    bench.press(Key::Up);
    bench.press(Key::A);
    bench.press(Key::Down);
    bench.press(Key::A);
    let (top, _) = bench.screens();
    assert!(matches!(top.body, Top::Facts(_)), "{:?}", top.body);
    assert!(matches!(from_page(&mut bench, Key::X), Flow::Stay) && refused(&bench));
    let (top, bottom) = bench.screens();
    assert!(!bench.nav.withheld(&top, &bottom).top, "still hidden");
}

/// A running copy that `reach` says who may cancel.
fn copying(bench: &Bench, reach: Reach) -> Active {
    bench.app.state.begin(Job::new(Kind::Copy, Subject::Name("sys".into())), 0, reach)
}

/// Opens `ask` with its guard already over.
fn asked(bench: &mut Bench, ask: Ask) {
    bench.nav.ask = Some(ask);
    pass_guard(bench);
}

#[test]
fn a_page_cannot_sign_every_browser_out() {
    let mut bench = on("page-sign-out", Tab::System);
    asked(&mut bench, Ask::SignOutAll);
    for key in [Key::Y, Key::A] {
        assert!(matches!(from_page(&mut bench, key), Flow::Stay) && refused(&bench), "{key:?}");
    }
    assert!(matches!(bench.nav.ask, Some(Ask::SignOutAll)), "still asking");
}

#[test]
fn a_page_answers_only_prompts_that_lose_nothing() {
    let mut bench = on("page-prompts", Tab::Home);
    asked(&mut bench, Ask::StopServer { transfers: 1 });
    for key in [Key::Y, Key::A] {
        assert!(matches!(from_page(&mut bench, key), Flow::Stay) && refused(&bench), "{key:?}");
    }
    assert!(bench.nav.ask.is_some() && bench.app.should_serve, "still asking, still serving");
    from_page(&mut bench, Key::B);
    assert!(!refused(&bench) && bench.nav.ask.is_none(), "a page may say no");
    let [console_only, other] = [Reach::Console, Reach::Anywhere].map(|reach| copying(&bench, reach));
    asked(&mut bench, Ask::CancelAll);
    from_page(&mut bench, Key::Y);
    assert!(other.transfer.is_cancelled() && !console_only.transfer.is_cancelled(), "all a page may cancel");
    assert!(refused(&bench) && bench.nav.ask.is_none(), "answered, one job left");
}

#[test]
fn a_page_answers_the_game_patching_question_but_not_the_restart_after_it() {
    let mut bench = on("page-patching", Tab::Home);
    asked(&mut bench, Ask::GamePatching { is_on: true, expected: Box::default() });
    from_page(&mut bench, Key::Y);
    assert!(!refused(&bench) && bench.nav.ask.is_none(), "one byte, kept for undo");
    asked(&mut bench, Ask::GamePatchingDone { is_on: true });
    from_page(&mut bench, Key::Y);
    assert!(refused(&bench) && bench.nav.ask.is_some(), "the restart stays at the console");
    assert!(bench.fake.host.power.locked().is_empty());
}

#[test]
fn a_page_taps_no_kept_setting() {
    let mut bench = Bench::new("page-taps", Some(&answered()));
    bench.tap(Touch::Tab(Tab::System));
    bench.press(Key::Down);
    bench.press(Key::A);
    let before = bench.app.state.settings();
    let mut tapped = 0;
    for _ in 0..LIST.len() - HEADINGS.len() {
        bench.press(Key::Up);
        let (_, bottom) = bench.screens();
        let Bottom::Menu(menu) = &bottom.body else { panic!("not the settings list") };
        let kept: Vec<usize> =
            (0..menu.rows.rows.len()).filter(|at| is_kept_setting(&menu.rows.rows[*at].name)).collect();
        for at in kept {
            for touch in [Touch::Row(at), Touch::Switch(at)] {
                assert!(matches!(tapped_from_page(&mut bench, touch), Flow::Stay) && refused(&bench), "{touch:?}");
                tapped += 1;
            }
        }
    }
    assert!(tapped > 0 && bench.app.state.settings() == before, "{tapped} taps");
}

#[test]
fn a_page_types_a_search_but_never_opens_the_system_keyboard() {
    let mut bench = on("page-search", Tab::Files);
    tapped_from_page(&mut bench, Touch::Search);
    let globe = Touch::Row(row_of(&keyboard(&mut bench), KeyAction::System));
    assert!(matches!(tapped_from_page(&mut bench, globe), Flow::Stay) && refused(&bench));
    assert!(typed_line(&bench).is_some(), "the keys stay open");
    assert!(matches!(bench.tap(globe), Flow::Type(_)), "the console may");
    from_page(&mut bench, Key::B);
    asked(&mut bench, Ask::LinkFrom { last: None });
    assert!(matches!(from_page(&mut bench, Key::Y), Flow::Stay) && refused(&bench), "typing a link");
    assert!(bench.nav.ask.is_none() && !bench.nav.is_typing_link, "the chooser is cancelled");
}

#[test]
fn a_page_never_opens_the_camera() {
    let mut bench = chooser("page-camera");
    assert!(matches!(from_page(&mut bench, Key::A), Flow::Stay) && refused(&bench), "A on the lit Scan");
    let tap = tapped_from_page(&mut bench, Touch::Key(Key::A));
    assert!(matches!(tap, Flow::Stay) && refused(&bench), "a tap on Scan");
    // Up and A together land the pad on Scan.
    from_page(&mut bench, Key::Down);
    assert!(!refused(&bench), "moving the lit button");
    let both =
        Keys::new(Buttons::A | Buttons::UP, Buttons::UP, Buttons::UP, (Buttons::empty(), 0), None).by(Source::Page);
    assert!(matches!(bench.keys(&both), Flow::Stay) && refused(&bench), "Up and A together");
    assert_eq!(bench.fake.lens.opens(), 0, "nothing started the camera");
    assert!(matches!(bench.nav.ask, Some(Ask::LinkFrom { .. })), "the chooser stays open");
    bench.press(Key::Up);
    bench.press(Key::A);
    assert!(bench.fake.lens.is_open(), "the console may");
    assert!(!refused(&bench), "and is not refused");
}

#[test]
fn a_page_changes_nothing_while_the_camera_scans() {
    let mut bench = scanning("page-scanning");
    let keys = [Key::B, Key::A, Key::X, Key::Y, Key::Up, Key::Down, Key::L, Key::R, Key::Start, Key::Select];
    for key in keys {
        assert!(matches!(from_page(&mut bench, key), Flow::Stay) && refused(&bench), "{key:?}");
    }
    for touch in [Touch::Key(Key::B), Touch::Tab(Tab::Files), Touch::Row(0)] {
        assert!(matches!(tapped_from_page(&mut bench, touch), Flow::Stay) && refused(&bench), "{touch:?}");
    }
    assert!(bench.nav.scan.is_open() && bench.fake.lens.is_open(), "still scanning");
    assert_eq!(bench.fake.lens.opens(), 1);
    assert!(bench.nav.ask.is_none(), "no prompt came of it");
    bench.press(Key::B);
    assert!(!bench.nav.scan.is_open() && !bench.fake.lens.is_open(), "the console ends it");
    assert!(matches!(bench.nav.ask, Some(Ask::LinkFrom { .. })), "back at the chooser");
    assert!(!refused(&bench), "the console is never refused");
}

#[test]
fn a_page_still_cancels_the_chooser_and_answers_the_scan_failure() {
    let mut bench = chooser("page-chooser");
    from_page(&mut bench, Key::B);
    assert!(!refused(&bench) && bench.nav.ask.is_none(), "Cancel is the page's");
    let mut bench = chooser("page-cannot-scan");
    bench.fake.lens.refuse(server::failure::Failure::CameraBusy);
    bench.press(Key::A);
    assert!(matches!(bench.nav.ask, Some(Ask::BlockedThen { .. })), "the camera could not start");
    guard_over(&mut bench);
    from_page(&mut bench, Key::B);
    assert!(!refused(&bench), "going back is a move");
    assert!(matches!(bench.nav.ask, Some(Ask::LinkFrom { .. })), "to the chooser");
    assert_eq!(bench.fake.lens.opens(), 0, "a refused start is no open");
}

/// Taps the key typing `letter` from a page.
fn letter_from_page(bench: &mut Bench, letter: char) -> Flow {
    let row = row_of(&keyboard(bench), KeyAction::Char(letter));
    tapped_from_page(bench, Touch::Row(row))
}

/// The open prompt's guard over.
fn guard_over(bench: &mut Bench) {
    pass_guard(bench);
}

#[test]
fn a_page_types_into_a_card_file_and_saves_it() {
    let mut bench = editing("page-edit-card");
    assert!(matches!(letter_from_page(&mut bench, 'q'), Flow::Stay) && !refused(&bench));
    from_page(&mut bench, Key::Y);
    pump(&mut bench);
    assert!(!refused(&bench));
    assert_eq!(on_card(&bench, PATH), format!("q{TEXT}"), "saved, the old version kept");
}

#[test]
fn a_page_may_save_but_never_discard() {
    let mut bench = editing("page-discard");
    letter_from_page(&mut bench, 'q');
    from_page(&mut bench, Key::B);
    assert!(matches!(bench.nav.ask, Some(Ask::SaveChanges(_))), "B asks");
    guard_over(&mut bench);
    assert!(matches!(from_page(&mut bench, DISCARD), Flow::Stay) && refused(&bench));
    assert!(bench.nav.files.is_editing() && text(&bench) == format!("q{TEXT}"), "the text stays");
    from_page(&mut bench, Key::Y);
    pump(&mut bench);
    assert!(!refused(&bench) && !bench.nav.files.is_editing(), "saved, then closed");
    assert_eq!(on_card(&bench, PATH), format!("q{TEXT}"));
}

#[test]
fn a_page_ends_no_app_from_the_editor() {
    let mut bench = editing("page-editor-exit");
    letter_from_page(&mut bench, 'q');
    assert!(matches!(from_page(&mut bench, Key::Start), Flow::Stay));
    assert!(matches!(bench.nav.ask, Some(Ask::SaveChanges(_))), "START asks");
    guard_over(&mut bench);
    for key in [Key::Y, DISCARD] {
        assert!(matches!(from_page(&mut bench, key), Flow::Stay) && refused(&bench), "{key:?}");
    }
    pump(&mut bench);
    assert!(!bench.nav.is_leaving(&bench.app) && bench.nav.files.is_editing());
    assert_eq!(on_card(&bench, PATH), TEXT);
}

#[test]
fn a_page_replaces_a_changed_file_only_while_the_undo_space_keeps_it() {
    for (is_kept, name) in [(true, "page-replace-kept"), (false, "page-replace-lost")] {
        let mut bench = editing(name);
        if !is_kept {
            bench.app.update_settings(|settings| settings.undo_space = UndoSpace::OFF);
        }
        letter_from_page(&mut bench, 'q');
        let other = format!("{TEXT}other = 1\n");
        bench.app.sd.write_all(PATH, other.as_bytes()).unwrap();
        from_page(&mut bench, Key::Y);
        pump(&mut bench);
        assert!(matches!(bench.nav.ask, Some(Ask::ReplaceChanged(_))), "{name}: asks");
        guard_over(&mut bench);
        from_page(&mut bench, Key::Y);
        pump(&mut bench);
        assert_eq!(refused(&bench), !is_kept, "{name}");
        let kept = if is_kept { format!("q{TEXT}") } else { other };
        assert_eq!(on_card(&bench, PATH), kept, "{name}");
    }
}

#[test]
fn a_pages_forced_quit_asks_and_keeps_the_text() {
    let mut bench = vim("page-vim-quit");
    [':', 'q', '!'].into_iter().for_each(|character| tap_char(&mut bench, character));
    from_page(&mut bench, Key::A);
    assert!(matches!(bench.nav.ask, Some(Ask::SaveChanges(_))), ":q! from a page asks");
    assert!(bench.nav.files.is_editing() && text(&bench) == format!("q{TEXT}"));
}

#[test]
fn a_page_never_opens_a_nand_file_in_the_editor() {
    let mut bench = in_nand("page-edit-nand");
    choose(&mut bench, NOTE, Action::Edit);
    let ask = bench.nav.ask.take().expect("asks first");
    // On the card, only the question's own rule refuses.
    bench.nav.files.show(PATH);
    pump(&mut bench);
    asked(&mut bench, ask);
    let (top, bottom) = bench.screens();
    assert_eq!(bench.nav.withheld(&top, &bottom), Withheld::default());
    assert!(matches!(from_page(&mut bench, Key::Y), Flow::Stay) && refused(&bench));
    assert!(matches!(bench.nav.ask, Some(Ask::EditNand(_))) && !bench.nav.files.is_editing());
    from_page(&mut bench, Key::B);
    assert!(!refused(&bench) && bench.nav.ask.is_none(), "a page may go back");
}

#[test]
fn the_keys_before_a_nand_change_take_nothing_from_a_page() {
    let path = format!("/:ctrnand/title/{NOTE}");
    for change in [Change::SaveEdit { path: path.clone(), is_replacing: false }, Change::NewFolder { path }] {
        let mut bench = in_nand("page-sequence");
        let Gate::Shut(unlock) = Gate::of(&bench.app, change) else { panic!("locked NAND asks for keys") };
        bench.nav.ask = Some(Ask::Unlock(unlock));
        let shown = shown_keys(&mut bench).expect("keys to press");
        // Even the right keys, in order.
        for key in shown.keys.iter().copied().chain([Key::Down, Key::Up, Key::B, Key::A, Key::L]) {
            assert!(matches!(from_page(&mut bench, key), Flow::Stay) && refused(&bench), "{key:?}");
        }
        assert_eq!(shown_keys(&mut bench).map(|after| after.done), Some(0), "no key counted");
        assert!(!bench.app.state.is_nand_unlocked(Instant::now()));
    }
}

/// A NAND file the console opened in the editor.
fn editing_in_nand(name: &str, keys: EditorKeys) -> Bench {
    let mut bench = in_nand(name);
    bench.app.update_settings(|settings| settings.editor_keys = keys);
    open(&mut bench, NOTE);
    crate::nav::tests::confirm(&mut bench);
    pump(&mut bench);
    assert!(bench.nav.files.is_editing());
    bench
}

#[test]
fn a_page_finishes_nothing_vim_waits_for_in_unseen_text() {
    let mut bench = editing_in_nand("page-vim-nand", EditorKeys::Vim);
    tap_char(&mut bench, 'd');
    for key in [Key::Down, Key::Up, Key::B] {
        assert!(matches!(from_page(&mut bench, key), Flow::Stay) && refused(&bench), "{key:?}");
    }
    assert!(!page(&mut bench).is_unsaved, "no line went");
    bench.press(Key::B);
    from_page(&mut bench, Key::Down);
    assert!(!refused(&bench), "with nothing waiting a move is a move");
    from_page(&mut bench, Key::B);
    assert!(!refused(&bench) && !bench.nav.files.is_editing(), "B leaves");
}

#[test]
fn a_page_types_and_holds_nothing_in_unseen_text() {
    let mut bench = editing_in_nand("page-type-nand", EditorKeys::Standard);
    let row = row_of(&keyboard(&mut bench), KeyAction::Char('e'));
    for touch in [Touch::Row(row), Touch::Hold(row)] {
        assert!(matches!(tapped_from_page(&mut bench, touch), Flow::Stay) && refused(&bench), "{touch:?}");
    }
    assert!(matches!(from_page(&mut bench, Key::Y), Flow::Stay) && refused(&bench), "no save");
    assert!(!page(&mut bench).is_unsaved && keyboard(&mut bench).held.is_none());
}

#[test]
fn a_page_gets_no_editor_on_the_settings_file_or_the_undo_space() {
    let mut bench = listed("page-edit-own");
    bench.app.sd.write_all(SETTINGS_FILE, b"port = 5000\n").unwrap();
    bench.nav.files.show(SETTINGS_FILE);
    assert!((0..100).any(|_| at_cursor(&mut bench) == "settings.ini"), "listed");
    from_page(&mut bench, Key::X);
    tapped_from_page(&mut bench, Touch::Row(position(Action::Edit)));
    pump(&mut bench);
    assert!(!bench.nav.files.is_editing() && matches!(bench.nav.ask, Some(Ask::Blocked { .. })), "refused");
    let mut bench = listed("page-edit-undo");
    bench.app.sd.mkdirs(dirs::UNDO).unwrap();
    bench.app.sd.write_all(&server::paths::join(dirs::UNDO, "notes.txt"), b"words").unwrap();
    bench.nav.files.show(&server::paths::join(dirs::UNDO, "notes.txt"));
    assert!((0..100).any(|_| at_cursor(&mut bench) == "notes.txt"), "listed");
    assert!(matches!(from_page(&mut bench, Key::X), Flow::Stay) && refused(&bench), "no Options unseen");
}
