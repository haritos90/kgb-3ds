//! What a Delete's question says, and its job keeps to.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use server::config::{Settings, UndoSpace};
use server::failure::Failure;
use server::files::{self as jobs, Weight};
use server::lock::LockExt;
use server::platform::{Media, Starts, Title};
use server::state::{Finished, JobEnd, Reach, UndoSummary};
use ui::Label;
use ui::model::{Key, Tone};

use super::*;
use crate::language;
use crate::nav::confirm::tests::drawn;
use crate::nav::files::manager::Measured;
use crate::nav::tests::{choose, confirm, files, fill_card, prompt, select};
use crate::platform::Platform;
use crate::tests::{Bench, root};
use crate::whole::FsExt;

/// More than any undo space holds.
const HUGE: u64 = 1 << 40;

fn set_undo(bench: &Bench, undo_space: UndoSpace) {
    let settings = Settings { undo_space, ..bench.app.state.settings() };
    bench.app.state.set_settings(settings);
}

/// Reads the folder again; the second frame shows it.
fn list_again(bench: &mut Bench) {
    bench.nav.files.reload();
    bench.screens();
    bench.screens();
}

/// The lines Delete asks with on `names`, marked when several.
fn asked(bench: &mut Bench, names: &[&str]) -> Vec<(String, Tone)> {
    for name in names.iter().filter(|_| names.len() > 1) {
        select(bench, name);
        bench.press(Key::Select);
    }
    choose(bench, names[0], Action::Delete);
    said(bench)
}

/// The open question's lines.
fn said(bench: &mut Bench) -> Vec<(String, Tone)> {
    prompt(bench).lines.into_iter().map(|line| (line.text, line.tone)).collect()
}

fn line(text: &str, tone: Tone) -> (String, Tone) {
    (text.to_string(), tone)
}

fn frees(bytes: u64) -> (String, Tone) {
    (language::fill(Label::PromptFrees, &[&language::size(bytes)]), Tone::Muted)
}

fn folder() -> (String, Tone) {
    (language::string(Label::PromptFolderOne), Tone::Bad)
}

/// How the last job ended, and whether Undo has it.
fn ended(bench: &Bench) -> (JobEnd, bool) {
    let Some(Finished::Job(job)) = bench.app.state.finished().pop() else { panic!("a finished job") };
    (job.end, job.undo.is_some())
}

#[test]
fn files_undo_keeps_are_said_to_come_back_and_free_nothing() {
    let mut bench = files("ask-delete-kept", &["a.txt", "b.txt"]);
    assert_eq!(asked(&mut bench, &["a.txt"]), [line("Undo puts it back", Tone::Muted)]);
    bench.press(Key::B);
    assert_eq!(asked(&mut bench, &["a.txt", "b.txt"]), [line("Undo puts them back", Tone::Muted)]);
    confirm(&mut bench);
    bench.screens();
    assert!(bench.app.sd.stat("/a.txt").is_err() && bench.app.sd.stat("/b.txt").is_err());
    assert_eq!(ended(&bench), (JobEnd::Done, true));
}

#[test]
fn files_larger_than_the_undo_space_have_no_way_back() {
    let mut bench = files("ask-delete-large", &["a.txt", "b.txt"]);
    let at = bench.nav.files.entries.iter().position(|entry| entry.name == "a.txt").unwrap();
    bench.nav.files.entries[at].size = HUGE;
    let alone = [frees(HUGE), line("Undo cannot keep it: no way back", Tone::Warn)];
    assert_eq!(asked(&mut bench, &["a.txt"]), alone);
    bench.press(Key::B);
    // One entry holds them all, or none.
    let both = [frees(HUGE + 4), line("Undo cannot keep them: no way back", Tone::Warn)];
    assert_eq!(asked(&mut bench, &["a.txt", "b.txt"]), both);
}

#[test]
fn with_the_undo_space_off_the_question_says_what_is_freed() {
    let mut bench = files("ask-delete-off", &["a.txt"]);
    set_undo(&bench, UndoSpace::OFF);
    assert_eq!(asked(&mut bench, &["a.txt"]), [frees(4)]);
    confirm(&mut bench);
    bench.screens();
    assert_eq!(ended(&bench), (JobEnd::Done, false));
}

/// `/roms` with a file of `bytes`, undo at its smallest.
fn with_roms(name: &str, bytes: u64) -> Bench {
    let mut bench = files(name, &["a.txt"]);
    set_undo(&bench, UndoSpace::ALL[1]);
    bench.app.sd.mkdirs("/roms").unwrap();
    std::fs::File::create(root(name).join("roms/game.nds")).unwrap().set_len(bytes).unwrap();
    list_again(&mut bench);
    bench
}

#[test]
fn a_folder_has_no_way_back_until_its_weight_fits_undo() {
    let mut bench = with_roms("ask-delete-folder", 4);
    // No thread is free, so nothing weighs it.
    bench.fake.is_full.store(true, Ordering::Relaxed);
    let forever = line("Undo cannot keep it: no way back", Tone::Warn);
    assert_eq!(asked(&mut bench, &["roms"])[..2], [folder(), forever.clone()]);
    // A better line leaves the held-back confirm as it is.
    let since = bench.nav.ask_since;
    let weight = Some(Weight { bytes: 4, items: 1 });
    *bench.nav.files.manager.measured.locked() = Some(Measured { paths: vec!["/roms".into()], weight });
    let kept = line("Undo puts it back", Tone::Muted);
    assert_eq!(said(&mut bench)[..2], [folder(), kept.clone()]);
    assert_eq!(bench.nav.ask_since, since);
    bench.press(Key::B);

    *bench.nav.files.manager.measured.locked() = None;
    bench.fake.is_full.store(false, Ordering::Relaxed);
    assert_eq!(asked(&mut bench, &["roms"])[..2], [folder(), kept]);
    confirm(&mut bench);
    bench.screens();
    assert_eq!(ended(&bench), (JobEnd::Done, true));

    let mut bench = with_roms("ask-delete-folder-large", UndoSpace::ALL[1].bytes() + 1);
    assert_eq!(asked(&mut bench, &["roms"])[..2], [folder(), forever]);
    let some = asked_beside_own(&mut bench);
    assert_eq!(some[1], line("Undo cannot keep them: no way back", Tone::Warn));
}

/// Delete on `roms` with a folder that undo never covers.
fn asked_beside_own(bench: &mut Bench) -> Vec<(String, Tone)> {
    bench.press(Key::B);
    asked(bench, &["roms", "3ds"])
}

#[test]
fn a_closed_question_stops_its_weighing() {
    let mut bench = with_roms("ask-delete-closed", 4);
    bench.fake.is_full.store(true, Ordering::Relaxed);
    asked(&mut bench, &["roms"]);
    let paths = vec!["/roms".to_string()];
    *bench.nav.files.manager.measured.locked() = Some(Measured { paths: paths.clone(), weight: None });
    let running = bench.app.state.begin(jobs::measure_job(&paths), 0, Reach::Anywhere);
    bench.screens();
    assert!(!running.transfer.is_cancelled());
    bench.press(Key::B);
    assert!(running.transfer.is_cancelled());
    assert!(bench.nav.files.manager.measured.locked().is_none());
}

#[test]
fn what_undo_never_covers_is_counted_apart() {
    let mut bench = files("ask-delete-own", &["a.txt"]);
    // It holds the app's own files.
    let own = asked(&mut bench, &["3ds"]);
    assert_eq!(own[..2], [folder(), line("Undo cannot keep it: no way back", Tone::Warn)]);
    bench.press(Key::B);
    let both = asked(&mut bench, &["3ds", "a.txt"]);
    assert_eq!(both[..2], [folder(), line("No way back for 1 item", Tone::Warn)]);
}

#[test]
fn on_a_full_card_a_delete_has_no_way_back_and_still_goes() {
    let mut bench = files("ask-delete-full", &["a.txt"]);
    fill_card(&mut bench);
    let forever = [frees(4), line("Undo cannot keep it: no way back", Tone::Warn)];
    assert_eq!(asked(&mut bench, &["a.txt"]), forever);
    // Stands for a space that takes nothing.
    set_undo(&bench, UndoSpace::OFF);
    confirm(&mut bench);
    bench.screens();
    assert_eq!(ended(&bench), (JobEnd::Done, false), "the card can be cleared");
}

#[test]
fn on_a_full_card_undo_keeps_what_an_old_entry_makes_room_for() {
    let mut bench = files("ask-delete-full-drops", &["a.txt"]);
    fill_card(&mut bench);
    let entry = |bytes, tickets| UndoSummary { id: 1, paths: Vec::new(), folders: 0, bytes, tickets };
    bench.app.state.set_undo_snapshot(vec![entry(4, 0)]);
    assert_eq!(asked(&mut bench, &["a.txt"]), [line("Undo puts it back", Tone::Muted)]);
    bench.press(Key::B);
    // Ticket copies never leave unasked, and moves free nothing.
    for entry in [entry(4, 1), entry(0, 0)] {
        bench.app.state.set_undo_snapshot(vec![entry]);
        assert_eq!(asked(&mut bench, &["a.txt"])[1], line("Undo cannot keep it: no way back", Tone::Warn));
        bench.press(Key::B);
    }
}

#[test]
fn a_promised_delete_fails_once_undo_cannot_keep_it() {
    let mut bench = files("ask-delete-broken", &["a.txt"]);
    assert_eq!(asked(&mut bench, &["a.txt"]), [line("Undo puts it back", Tone::Muted)]);
    set_undo(&bench, UndoSpace::OFF);
    confirm(&mut bench);
    bench.screens();
    assert!(bench.app.sd.stat("/a.txt").is_ok(), "the file stays");
    assert_eq!(ended(&bench), (JobEnd::Failed(Failure::UndoNeeded.into()), false));
}

#[test]
fn the_long_deletes_question_keeps_the_promise_too() {
    let mut bench = files("ask-delete-long", &["a.txt"]);
    bench.app.sd.mkdirs("/many").unwrap();
    list_again(&mut bench);
    let weight = Some(Weight { bytes: 4, items: 1000 });
    *bench.nav.files.manager.measured.locked() = Some(Measured { paths: vec!["/many".into()], weight });
    asked(&mut bench, &["many"]);
    confirm(&mut bench);
    let long = [line("1,000 items", Tone::Muted), line("Undo puts it back", Tone::Muted)];
    assert_eq!(said(&mut bench), long);
    set_undo(&bench, UndoSpace::OFF);
    confirm(&mut bench);
    bench.screens();
    assert!(bench.app.sd.stat("/many").is_ok(), "the folder stays");
}

/// A title that starts `/Kart.nds`.
fn kart_icon() -> Title {
    let starts = Starts { path: "/Kart.nds".into(), is_there: Some(true), ..Starts::default() };
    Title { id: 0x0004_0000_0FF4_0001, starts: Some(Arc::new(starts)), ..Title::default() }
}

#[test]
fn a_rename_warns_of_a_listed_icon_while_system_memory_will_not_list() {
    let mut bench = files("rename-icon", &["Kart.nds"]);
    bench.relist_without_nand(&[]);
    bench.fake.listing().set_card(Some(kart_icon()));
    let change = Change::Rename { from: "/Kart.nds".into(), to: "/Race.nds".into() };
    assert!(matches!(bench.nav.files.start(&bench.app, change), Some(Ask::BreakIcons { icons: 1, .. })));
}

#[test]
fn icons_are_counted_once_the_title_list_is_read() {
    let mut bench = files("ask-delete-icons", &["Kart.nds", "Lantern.gbc", "a.txt"]);
    let unread = line("HOME Menu icons not checked yet", Tone::Muted);
    assert!(!asked(&mut bench, &["a.txt"]).contains(&unread), "no icon starts a text");
    bench.press(Key::B);
    assert!(asked(&mut bench, &["Lantern.gbc"]).contains(&unread));
    bench.press(Key::B);
    assert!(asked(&mut bench, &["Kart.nds"]).contains(&unread));
    bench.list_titles([], Media::Sd);
    bench.fake.listing().set_card(Some(kart_icon()));
    bench.nav.tick(&bench.app, true);
    let lines = said(&mut bench);
    assert!(lines.contains(&(language::counted(Label::PromptIconsBreak, 1), Tone::Warn)), "{lines:?}");
    assert!(!lines.contains(&unread));
}

#[test]
fn unread_delete_warns_and_refreshes_for_all_icon_targetable_rom_files() {
    let roms = ["App.dsi", "Blast.md", "Break.bin", "Cart.rom", "Pocket.dmg", "Disc.chd", "Pack.zip"];
    let mut bench = files("ask-delete-all-roms", &roms);
    let unread = line("HOME Menu icons not checked yet", Tone::Muted);
    for name in roms {
        assert!(asked(&mut bench, &[name]).contains(&unread), "{name}");
        if name != "Pack.zip" {
            bench.press(Key::B);
        }
    }
    let starts = Starts { path: "/Pack.zip".into(), is_there: Some(true), ..Starts::default() };
    let icon = Title { id: 0x0004_0000_0931_0500, starts: Some(Arc::new(starts)), ..Title::default() };
    bench.list_titles([], Media::Sd);
    bench.fake.listing().set_card(Some(icon));
    bench.nav.tick(&bench.app, true);
    let lines = said(&mut bench);
    assert!(lines.contains(&(language::counted(Label::PromptIconsBreak, 1), Tone::Warn)), "{lines:?}");
    assert!(!lines.contains(&unread));
}

#[test]
fn the_options_name_a_file_by_how_it_ends_and_count_several() {
    let name = "Harbor Lights - The Keeper of the Northern Road (Europe) (Rev 12).cia";
    let mut bench = files("options-long-name", &[name, "a.cia"]);
    select(&mut bench, name);
    bench.press(Key::X);
    let named = drawn(&mut bench, "Harbor");
    assert!(named.len() == 1 && named[0].ends_with("12).cia"), "{named:?}");
    bench.press(Key::B);
    for one in [name, "a.cia"] {
        select(&mut bench, one);
        bench.press(Key::Select);
    }
    bench.press(Key::X);
    assert_eq!(drawn(&mut bench, "selected"), ["2 selected"]);
}

#[test]
fn non_actionable_retro_rom_never_opens_empty_cia_install_prompt() {
    let mut bench = files("retro-no-empty-ask", &["Starlight.gbc", "a.txt"]);
    let mut prefs = server::emu::prefs::Prefs::default();
    assert!(prefs.set_system("gbc", server::emu::prefs::SystemOverride::Off));
    bench.app.emu_prefs.apply(&bench.app, prefs);

    let frame = Frame::new(&bench.app, &bench.view);
    let rom = bench.nav.files.entries.iter().find(|entry| entry.name == "Starlight.gbc").unwrap().clone();
    let effect = bench.nav.files.install(&frame, &[rom], &["/Starlight.gbc".into()]);
    assert!(matches!(effect, Effect::None), "non-actionable retro ROM never opens Ask::Install");

    let text = bench.nav.files.entries.iter().find(|entry| entry.name == "a.txt").unwrap().clone();
    let text_effect = bench.nav.files.install(&frame, &[text], &["/a.txt".into()]);
    assert!(matches!(text_effect, Effect::None), "zero packages never opens Ask::Install");
}
