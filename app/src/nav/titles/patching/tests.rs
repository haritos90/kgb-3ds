//! The game-patching switch, over the settings file on the card.

use server::firm::Luma;
use server::firm::patching::{CONFIG_PATH, GamePatching};
use server::homebrew::source::{How, Source};
use server::homebrew::{Release, Releases};
use server::lock::LockExt;
use server::platform::Power;
use server::signature::Key as ReleaseKey;
use server::state::{Job, Kind, Reach, Subject};
use server::storage::RELEASES_FILE;
use server::version::Version;
use ui::model::{Bottom, FactRow, Focus, Key, MenuRow, Opens, Switch, Tab, Top, Touch};

use crate::language;
use crate::nav::tests::{confirm, prompt, words};
use crate::nav::titles::launch::tests::{HOMEBREW_CHIP, installed, pick};
use crate::nav::when_done::Leave;
use crate::nav::{Ask, Frame};
use crate::tests::{Bench, Fake, answered};
use crate::whole::FsExt;

const ON: &[u8] = b"[meta]\r\nversion = 1\r\n[boot]\r\nenable_game_patching = 1\r\nautoboot = 0\r\n";
const OFF: &[u8] = b"[meta]\r\nversion = 1\r\n[boot]\r\nenable_game_patching = 0\r\nautoboot = 0\r\n";
/// The switch's place among Luma3DS's options.
const ROW: usize = 1;
const LABEL: &str = "Game patching";
const KEY: &str = "enable_game_patching";

/// The table's Luma3DS row, which names the running one.
fn table() -> String {
    let source = Source { how: How::Luma, places: vec!["/boot.firm".into()], marker: String::new() };
    let release = Release { name: "Luma3DS".into(), source, ..Release::default() };
    Releases { checked: 1, releases: vec![release] }.serialize()
}

/// Titles on the running Luma3DS, the card holding `config`.
fn on_luma(name: &str, uses_sd: Option<bool>, config: Option<&[u8]>) -> Bench {
    let version = Version { major: 13, minor: 5, micro: 0 };
    let luma = Luma { version, commit: Some(0x1a2b_3c4d), uses_sd, ..Luma::default() };
    let fake = Fake::new();
    fake.loader.locked().luma = Some(luma);
    let mut bench = Bench::on_console(name, &answered(), fake, ReleaseKey([0; 32]));
    bench.app.sd.mkdirs("/luma").unwrap();
    bench.app.sd.write_all(RELEASES_FILE, table().as_bytes()).unwrap();
    if let Some(bytes) = config {
        bench.app.sd.write_all(CONFIG_PATH, bytes).unwrap();
    }
    installed(&bench, &[]);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(HOMEBREW_CHIP));
    // One frame reads the card, the next takes it.
    bench.screens();
    pick(&mut bench, "Luma3DS");
    bench
}

fn options(bench: &mut Bench) {
    // A frame lets the rows follow the card first.
    bench.screens();
    bench.press(Key::A);
    assert_eq!(row(bench).name, LABEL, "the options are open");
}

/// The switch's row, as drawn.
fn row(bench: &mut Bench) -> MenuRow {
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("not the options") };
    menu.rows.rows[ROW].clone()
}

fn switch(is_on: bool) -> Opens {
    Opens::Switch(Switch { is_on, default: None })
}

fn card(bench: &Bench) -> Vec<u8> {
    bench.app.sd.read_all(CONFIG_PATH).unwrap()
}

/// What Details says of game patching.
fn fact(bench: &mut Bench) -> String {
    bench.press(Key::X);
    let (top, _) = bench.screens();
    let Top::Properties(page) = top.body else { panic!("not the details") };
    bench.press(Key::B);
    let found = page.rows.rows.into_iter().find_map(|row| match row {
        FactRow::Fact { label, value, .. } if label == LABEL => Some(value),
        _ => None,
    });
    found.expect("a game patching fact")
}

/// Where `old` and `new` first differ; how many bytes do.
fn differing(old: &[u8], new: &[u8]) -> (Option<usize>, usize) {
    assert_eq!(old.len(), new.len(), "no byte came or went");
    let at: Vec<usize> = (0..old.len()).filter(|&place| old[place] != new[place]).collect();
    (at.first().copied(), at.len())
}

fn powered(bench: &Bench) -> Vec<Power> {
    bench.fake.host.power.locked().clone()
}

fn toast(bench: &Bench) -> String {
    bench.toast().expect("a toast")
}

/// The question answered yes, and the change taken.
fn answered_yes(bench: &mut Bench) {
    confirm(bench);
    bench.screens();
}

#[test]
fn the_row_is_a_switch_showing_what_the_file_saves() {
    for (is_on, bytes) in [(true, ON), (false, OFF)] {
        let mut bench = on_luma(&format!("patching-row-{is_on}"), Some(true), Some(bytes));
        assert_eq!(fact(&mut bench), language::string(if is_on { ui::Label::FactOn } else { ui::Label::FactOff }));
        options(&mut bench);
        let shown = row(&mut bench);
        assert_eq!((shown.opens, shown.is_enabled, shown.note.as_str()), (switch(is_on), true, ""));
    }
}

#[test]
fn what_cannot_be_told_is_a_dash_and_choosing_it_says_why_and_asks_nothing() {
    let cases = [
        ("unknown", None, Some(ON), "settings location unknown"),
        ("internal", Some(false), Some(ON), "settings in internal memory"),
        ("missing", Some(true), None, "/luma/config.ini not found"),
        ("empty", Some(true), Some(b"".as_slice()), "config.ini is empty"),
        ("no key", Some(true), Some(b"[boot]\r\nautoboot = 0\r\n".as_slice()), "enable_game_patching missing"),
    ];
    for (name, uses_sd, config, cause) in cases {
        let mut bench = on_luma(&format!("patching-dash-{name}"), uses_sd, config);
        assert_eq!(fact(&mut bench), "—", "{name}");
        options(&mut bench);
        let shown = row(&mut bench);
        assert_eq!((shown.value.as_str(), shown.opens, shown.is_enabled), ("—", Opens::Nothing, true), "{name}");
        bench.press(Key::Down);
        bench.press(Key::A);
        assert_eq!(toast(&bench), format!("Not changed: {cause}"), "{name}");
        assert!(bench.screens().1.prompt.is_none(), "{name}: nothing is asked");
        assert_eq!(bench.app.sd.read_all(CONFIG_PATH).ok().as_deref(), config, "{name}: the card is as it was");
    }
}

/// The index of the value's byte in `ON` and `OFF`.
fn value_at() -> usize {
    ON.windows(KEY.len()).position(|window| window == KEY.as_bytes()).unwrap() + KEY.len() + " = ".len()
}

#[test]
fn a_tap_on_the_switch_or_on_its_row_asks_and_keeping_changes_nothing() {
    for (name, touch) in [("switch", Touch::Switch(ROW)), ("row", Touch::Row(ROW))] {
        let mut bench = on_luma(&format!("patching-ask-{name}"), Some(true), Some(ON));
        options(&mut bench);
        bench.tap(touch);
        let (title, name_shown, lines) = words(&prompt(&mut bench));
        assert_eq!((title.as_str(), name_shown.as_str()), ("Turn game patching off?", ""), "{name}");
        let said = [
            "Mods and patches under /luma/titles will no longer apply.",
            "It takes effect at the next start of the console.",
            "Saving settings in Rosalina before then can undo it.",
        ];
        assert_eq!(lines, said, "{name}");
        bench.press(Key::B);
        assert!(bench.screens().1.prompt.is_none() && bench.nav.ask.is_none(), "{name}");
        assert_eq!(card(&bench), ON, "{name}: keeping changes nothing");
        assert!(bench.app.state.transfers().is_empty(), "{name}: no job ran");
    }
}

#[test]
fn the_question_to_turn_it_on_says_so_and_names_its_button() {
    let mut bench = on_luma("patching-ask-on", Some(true), Some(OFF));
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    let (top, _) = bench.screens();
    assert!(matches!(top.body, Top::Titles(list) if list.focus == Focus::Item));
    let asked = prompt(&mut bench);
    assert_eq!(asked.title, "Turn game patching on?");
    assert_eq!(asked.lines[0].text, "Mods and patches under /luma/titles will apply.");
    assert_eq!(asked.confirm.map(|confirm| (confirm.key, confirm.label)), Some((Key::Y, "Turn on".to_string())));
}

#[test]
fn yes_changes_exactly_one_byte_and_offers_the_restart_that_applies_it() {
    let mut bench = on_luma("patching-yes", Some(true), Some(ON));
    assert_eq!(fact(&mut bench), "On", "Details was built before the change");
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    answered_yes(&mut bench);
    assert_eq!(card(&bench), OFF);
    assert_eq!(differing(ON, &card(&bench)), (Some(value_at()), 1));
    let asked = prompt(&mut bench);
    let (title, name, lines) = words(&asked);
    assert_eq!((title.as_str(), name.as_str()), ("Reboot?", ""));
    assert_eq!(
        lines,
        [
            "Game patching will be off from the next start of the console.",
            "Do not save Rosalina settings before rebooting."
        ]
    );
    assert_eq!(asked.cancel.label, "Later");
    assert_eq!(asked.confirm.map(|confirm| (confirm.key, confirm.label)), Some((Key::Y, "Reboot".to_string())));
    bench.press(Key::B);
    assert!(bench.nav.ask.is_none() && powered(&bench).is_empty(), "later leaves the console running");
    assert_eq!(fact(&mut bench), "Off (after restart)");
    options(&mut bench);
    let shown = row(&mut bench);
    assert_eq!((shown.opens, shown.note.as_str()), (switch(false), "(after restart)"));
}

#[test]
fn the_log_and_activity_show_the_save_and_the_old_file_is_kept() {
    let mut bench = on_luma("patching-kept", Some(true), Some(ON));
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    answered_yes(&mut bench);
    assert!(bench.app.state.with_log_since(0, |mut fresh| {
        let locale = ui::Language::DEFAULT.locale();
        fresh.lines.any(|line| line.text(locale).contains(&format!("SAVE {CONFIG_PATH}")))
    }));
    let kept = server::undo::entries(bench.app.storages.as_ref(), &bench.app.state).unwrap();
    assert_eq!(kept.len(), 1, "the old file waits in the undo space");
}

#[test]
fn the_restart_is_asked_through_the_hold_while_a_write_runs_and_goes_at_once_otherwise() {
    let mut bench = on_luma("patching-restart", Some(true), Some(ON));
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    answered_yes(&mut bench);
    let upload = bench.app.state.begin(Job::new(Kind::Upload, Subject::Name("a.cia".into())), 1, Reach::Anywhere);
    confirm(&mut bench);
    assert!(matches!(bench.nav.ask, Some(Ask::Hold { leave: Leave::Restart, .. })), "held for the upload");
    assert!(powered(&bench).is_empty());
    bench.press(Key::B);
    drop(upload);
    // The first sheet is gone; ask again with nothing writing.
    let mut bench = on_luma("patching-restart-now", Some(true), Some(ON));
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    answered_yes(&mut bench);
    confirm(&mut bench);
    assert_eq!(powered(&bench), [Power::Reboot]);
}

#[test]
fn changing_back_to_what_runs_leaves_nothing_to_restart_for() {
    let mut bench = on_luma("patching-back", Some(true), Some(ON));
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    answered_yes(&mut bench);
    bench.press(Key::B);
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    answered_yes(&mut bench);
    assert_eq!(card(&bench), ON, "the byte is back");
    assert!(bench.nav.ask.is_none(), "nothing to restart for");
    assert_eq!(fact(&mut bench), "On");
    options(&mut bench);
    assert_eq!(row(&mut bench).note, "");
}

#[test]
fn a_file_changed_after_it_was_read_is_refused_with_its_cause_and_read_again() {
    let mut bench = on_luma("patching-stale", Some(true), Some(ON));
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    // Another program turned it off meanwhile, in its own way.
    let other = b"[meta]\r\nversion = 1\r\n[boot]\r\nenable_game_patching = 0\r\nautoboot = 1\r\n";
    bench.app.sd.write_all(CONFIG_PATH, other).unwrap();
    answered_yes(&mut bench);
    assert_eq!(toast(&bench), "Not changed: file changed since it was read");
    assert_eq!(card(&bench), other, "what the other program wrote stays");
    assert!(bench.nav.ask.is_none());
    (0..4).for_each(|_| drop(bench.screens()));
    options(&mut bench);
    assert_eq!(row(&mut bench).opens, switch(false), "the row follows the card");
}

#[test]
fn a_later_reading_shows_what_the_card_holds_then() {
    let mut bench = on_luma("patching-reread", Some(true), Some(ON));
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    answered_yes(&mut bench);
    bench.press(Key::B);
    // Rosalina saved what runs, which is what was there before.
    bench.app.sd.write_all(CONFIG_PATH, ON).unwrap();
    // Visiting Details does not read the card again.
    assert_eq!(fact(&mut bench), "Off (after restart)");
    bench.nav.titles.reload();
    (0..4).for_each(|_| drop(bench.screens()));
    assert_eq!(fact(&mut bench), "On");
}

#[test]
fn nothing_starts_while_a_change_waits_to_be_taken() {
    let mut bench = on_luma("patching-busy", Some(true), Some(ON));
    options(&mut bench);
    bench.nav.titles.patching.saving.start(&bench.app, || (None, Ok(GamePatching::default())));
    let frame = Frame::new(&bench.app, &bench.view);
    let Bottom::Menu(menu) = bench.nav.titles.menu_bottom(&frame) else { panic!("not the options") };
    let shown = &menu.rows.rows[ROW];
    assert_eq!((shown.is_enabled, shown.value.as_str(), shown.opens), (false, "…", Opens::Nothing));
    bench.press(Key::Down);
    bench.press(Key::A);
    assert!(bench.nav.ask.is_none() && bench.toast().is_none());
}

#[test]
fn details_shows_the_saved_value_at_once_before_the_next_scan_ends() {
    let mut bench = on_luma("patching-details-now", Some(true), Some(ON));
    assert_eq!(fact(&mut bench), "On");
    let expected = GamePatching::Saved { is_on: false, file: OFF.to_vec() };
    bench.nav.titles.patching.saving.start(&bench.app, move || (Some(true), Ok(expected)));
    let ask = bench.nav.titles.finish_game_patching(&bench.app);
    assert!(matches!(ask, Some(Ask::GamePatchingDone { is_on: false })));
    bench.nav.titles.follow(&bench.app);
    let frame = Frame::new(&bench.app, &bench.view);
    bench.nav.titles.fit_properties(&frame);
    let Top::Properties(page) = bench.nav.titles.properties_top() else { panic!("not the details") };
    let shown = page.rows.rows.into_iter().find_map(|row| match row {
        FactRow::Fact { label, value, .. } if label == LABEL => Some(value),
        _ => None,
    });
    assert_eq!(shown.as_deref(), Some("Off (after restart)"));
}

#[test]
fn undoing_from_activity_between_ticks_refreshes_titles_without_looping() {
    let mut bench = on_luma("patching-undo-tick", Some(true), Some(ON));
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    answered_yes(&mut bench);
    bench.press(Key::B);
    assert_eq!(fact(&mut bench), "Off (after restart)");
    bench.tap(Touch::Tab(Tab::Activity));
    bench.screens();
    let entries = server::undo::entries(bench.app.storages.as_ref(), &bench.app.state).unwrap();
    crate::undo::restore(&bench.app, entries[0].id);
    assert_eq!(card(&bench), ON);
    bench.nav.tick(&bench.app, true);
    bench.tap(Touch::Tab(Tab::Titles));
    (0..4).for_each(|_| drop(bench.screens()));
    assert_eq!(fact(&mut bench), "On");
    options(&mut bench);
    let shown = row(&mut bench);
    assert_eq!((shown.opens, shown.note.as_str()), (switch(true), ""));
    // A quiet tick after the unlisted scan starts no scan.
    let readings = bench.nav.titles.homebrew.readings();
    bench.nav.tick(&bench.app, true);
    (0..4).for_each(|_| drop(bench.screens()));
    assert_eq!(bench.nav.titles.homebrew.readings(), readings);
    bench.tap(Touch::Switch(ROW));
    answered_yes(&mut bench);
    assert_eq!(card(&bench), OFF);
}

#[test]
fn leaving_titles_before_save_finishes_drains_it_and_drops_the_restart_prompt() {
    let mut bench = on_luma("patching-tab-switch", Some(true), Some(ON));
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    confirm(&mut bench);
    assert!(bench.nav.ask.is_none() && card(&bench) == OFF);
    // Switch away before Titles prepares the finished save.
    bench.tap(Touch::Tab(Tab::Activity));
    bench.screens();
    assert!(bench.nav.ask.is_none() && bench.nav.titles.patching.saving.is_free(), "drained off Titles");
    let entries = server::undo::entries(bench.app.storages.as_ref(), &bench.app.state).unwrap();
    crate::undo::restore(&bench.app, entries[0].id);
    assert_eq!(card(&bench), ON);
    bench.nav.tick(&bench.app, true);
    bench.tap(Touch::Tab(Tab::Titles));
    (0..4).for_each(|_| drop(bench.screens()));
    assert!(bench.nav.ask.is_none(), "no stale reboot prompt on return");
    assert_eq!(fact(&mut bench), "On");
}

#[test]
fn a_scan_finishing_while_the_question_is_open_still_refuses_the_changed_file() {
    let mut bench = on_luma("patching-scan-asking", Some(true), Some(ON));
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    // Another program writes and a background scan finishes.
    let other = b"[meta]\r\nversion = 1\r\n[boot]\r\nenable_game_patching = 0\r\nautoboot = 1\r\n";
    bench.app.sd.write_all(CONFIG_PATH, other).unwrap();
    bench.nav.titles.reload_homebrew();
    (0..3).for_each(|_| drop(bench.screens()));
    answered_yes(&mut bench);
    assert_eq!(toast(&bench), "Not changed: file changed since it was read");
    assert_eq!(card(&bench), other);
    let kept = server::undo::entries(bench.app.storages.as_ref(), &bench.app.state).unwrap();
    assert!(kept.is_empty(), "no undo entry for an unchanged file");
}

#[test]
fn rapid_toggle_does_not_rescan_on_success_or_flicker_from_an_older_scan() {
    let mut bench = on_luma("patching-rapid-toggle", Some(true), Some(ON));
    let readings = bench.nav.titles.homebrew.readings();
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    answered_yes(&mut bench);
    bench.press(Key::B);
    bench.screens();
    assert_eq!(bench.nav.titles.homebrew.readings(), readings, "no rescan after a saved toggle");
    options(&mut bench);
    bench.tap(Touch::Switch(ROW));
    // Stage an older scan before saving again.
    bench.nav.titles.reload_homebrew();
    bench.screens();
    confirm(&mut bench);
    bench.press(Key::X);
    let (top, _) = bench.screens();
    let Top::Properties(page) = top.body else { panic!("not the details") };
    let shown = page.rows.rows.into_iter().find_map(|row| match row {
        FactRow::Fact { label, value, .. } if label == LABEL => Some(value),
        _ => None,
    });
    assert_eq!(shown.as_deref(), Some("On"));
    bench.press(Key::B);
    options(&mut bench);
    let shown = row(&mut bench);
    assert_eq!((shown.opens, shown.note.as_str()), (switch(true), ""));
    assert_eq!(card(&bench), ON);
}
