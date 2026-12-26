//! A launch asked under a closed lid waits for it.

use std::sync::Arc;
use std::time::Duration;

use server::card::dirs;
use server::config::Settings;
use server::failure::Failure;
use server::platform::{Fs, Media, PlayEvent, PlayKind, Power};
use server::retroarch;
use server::state::Note;
use server::storage::PLAYS_FILE;
use server::titles::started::{self, Closer, Jump, Outcome};
use ui::screens::Finger;

use super::{Bench, Input, MOMENT, NO_INPUT, SERVING_UNDER_LID, SHOULDER_KEY, writing};
use crate::buttons::Buttons;
use crate::music::lid_keys::LidKeys;
use crate::nav::NotedJumps;
use crate::period::{LEAVE_PAUSE, RESTART_SETTLE};
use crate::remote::{self, Inputs, Read};
use crate::tests::{Bench as AppBench, answered};
use crate::whole::FsExt;

const GAME: Power = Power::Launch(0x0004_0000_0005_5D00, Media::Sd);
const OTHER_GAME: Power = Power::Launch(0x0004_0000_0003_0800, Media::Sd);
const FCEUMM: u64 = 0x0004_0000_0BAC_0300;
const RETRO_GAME: &str = "/roms/nes/Star Quest.nes";
/// Long past any pause before leaving.
const LONG: Duration = Duration::from_secs(600);

fn core_jump(path: &str) -> (Power, Arc<server::platform::Handoff>) {
    let handoff = Arc::new(retroarch::handoff(path).unwrap());
    (Power::LaunchWith(FCEUMM, Media::Sd, Arc::clone(&handoff)), handoff)
}

/// Serving with the lid closed: the screens are dark.
fn under_a_closed_lid() -> Bench {
    let mut bench = Bench::new(&Settings::default());
    bench.work = SERVING_UNDER_LID;
    bench.console.lid_open = false;
    assert!(!bench.frame(NO_INPUT, None));
    assert!(!bench.lights.is_lit() && bench.lights.is_under_lid());
    bench
}

/// The page's Launch: the API accepted it and began closing.
fn asked_from_the_page(bench: &mut Bench, action: Power) -> bool {
    assert!(bench.state.begin_closing(), "the API refuses while closing");
    bench.frame(NO_INPUT, Some(action))
}

/// A long while with the lid shut: nothing leaves.
fn waits(bench: &mut Bench) {
    bench.later(LONG);
    assert!(!bench.frame(NO_INPUT, None) && !bench.frame(NO_INPUT, None), "a launch leaves under a closed lid");
    assert!(!bench.state.is_closing(), "the server serves on");
    assert_eq!(bench.lights.leaving(), None, "an exit now would jump");
}

/// Opens the lid; true once the app leaves after settling.
fn opens_and_leaves(bench: &mut Bench) -> bool {
    bench.console.lid_open = true;
    assert!(!bench.frame(NO_INPUT, None));
    assert!(bench.lights.is_lit() && bench.console.lit, "the screens come back first");
    bench.later(Duration::from_millis(100));
    assert!(!bench.frame(NO_INPUT, None));
    bench.later(RESTART_SETTLE.saturating_sub(MOMENT));
    assert!(!bench.frame(NO_INPUT, None), "the screens stay lit a moment first");
    bench.later(MOMENT);
    bench.frame(NO_INPUT, None)
}

fn count(bench: &Bench, note: &Note) -> usize {
    bench.state.with_log_since(0, |since| since.lines.filter(|line| line.note == *note).count())
}

#[test]
fn a_launch_from_the_page_under_a_closed_lid_starts_once_the_lid_opens() {
    let mut bench = under_a_closed_lid();
    assert!(!asked_from_the_page(&mut bench, GAME));
    assert!(!bench.state.is_closing() && bench.has_logged(&Note::launch_waits_for_lid()));
    waits(&mut bench);
    assert!(opens_and_leaves(&mut bench));
    assert!(bench.state.is_closing() && bench.has_logged(&Note::closing_for_action()));
    assert_eq!(bench.lights.leaving(), Some(GAME));
}

#[test]
fn a_launch_confirmed_on_the_console_leaves_after_its_note() {
    let mut bench = Bench::new(&Settings::default());
    assert!(!bench.frame(NO_INPUT, Some(GAME)));
    assert!(bench.state.is_closing() && !bench.has_logged(&Note::launch_waits_for_lid()));
    bench.later(LEAVE_PAUSE);
    assert!(bench.frame(NO_INPUT, None));
    assert_eq!(bench.lights.leaving(), Some(GAME));
}

#[test]
fn a_launch_that_finds_the_lid_closed_when_due_waits_for_it() {
    let mut bench = Bench::new(&Settings::default());
    bench.work = SERVING_UNDER_LID;
    assert!(!asked_from_the_page(&mut bench, GAME));
    assert!(bench.state.is_closing());
    bench.console.lid_open = false;
    bench.later(LEAVE_PAUSE);
    assert!(!bench.frame(NO_INPUT, None));
    assert!(bench.has_logged(&Note::launch_waits_for_lid()));
    waits(&mut bench);
    assert!(opens_and_leaves(&mut bench));
    assert_eq!(bench.lights.leaving(), Some(GAME));
}

#[test]
fn a_newer_launch_takes_the_place_of_one_that_waits() {
    let mut bench = under_a_closed_lid();
    asked_from_the_page(&mut bench, GAME);
    waits(&mut bench);
    assert!(!asked_from_the_page(&mut bench, OTHER_GAME));
    assert_eq!(count(&bench, &Note::launch_waits_for_lid()), 2);
    waits(&mut bench);
    assert!(opens_and_leaves(&mut bench));
    assert_eq!(bench.lights.leaving(), Some(OTHER_GAME));
}

#[test]
fn an_update_restart_leaves_a_waiting_launch_in_place() {
    let mut bench = under_a_closed_lid();
    asked_from_the_page(&mut bench, GAME);
    // The installed update's own request.
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)));
    assert!(!bench.has_logged(&Note::restart_waits_for_lid()));
    waits(&mut bench);
    assert!(opens_and_leaves(&mut bench));
    assert_eq!(bench.lights.leaving(), Some(GAME));
}

#[test]
fn a_waiting_launch_lets_writing_work_end_and_says_so_once() {
    let mut bench = under_a_closed_lid();
    asked_from_the_page(&mut bench, GAME);
    waits(&mut bench);
    // An upload the page started while the launch waited.
    let upload = writing(&bench.state);
    bench.console.lid_open = true;
    bench.later(LONG);
    assert!(!bench.frame(NO_INPUT, None) && !bench.frame(NO_INPUT, None), "the upload is cut");
    assert!(!bench.state.is_closing(), "new work is still taken");
    assert_eq!(count(&bench, &Note::launch_waits_for_work()), 1);
    drop(upload);
    assert!(!bench.frame(NO_INPUT, None));
    bench.later(RESTART_SETTLE);
    assert!(bench.frame(NO_INPUT, None));
    assert_eq!(bench.lights.leaving(), Some(GAME));
}

#[test]
fn a_waiting_launch_waits_for_text_typed_meanwhile() {
    let mut bench = under_a_closed_lid();
    asked_from_the_page(&mut bench, GAME);
    bench.console.unsaved = "scale = 2";
    bench.console.lid_open = true;
    assert!(!bench.frame(NO_INPUT, None) && !bench.frame(NO_INPUT, None));
    bench.later(LONG);
    assert!(!bench.frame(NO_INPUT, None), "launched over unsaved text");
    assert!(!bench.state.is_closing());
    bench.console.unsaved = "";
    assert!(!bench.frame(NO_INPUT, None));
    bench.later(RESTART_SETTLE);
    assert!(bench.frame(NO_INPUT, None));
}

#[test]
fn a_waiting_launch_whose_title_was_removed_leaves_the_app_open_and_says_why() {
    let mut bench = under_a_closed_lid();
    asked_from_the_page(&mut bench, GAME);
    waits(&mut bench);
    bench.console.title = Some(Err(Failure::UnknownTitle));
    assert!(!opens_and_leaves(&mut bench), "a jump to a title that is gone");
    assert_eq!((bench.lights.leaving(), bench.state.is_closing()), (None, false));
    assert_eq!((&bench.console.not_started, &bench.console.dropped), (&vec![Failure::UnknownTitle], &vec![GAME]));
    assert!(bench.has_logged(&Note::homebrew_launch_failed("0004000000055D00", Failure::UnknownTitle)));
    bench.later(LONG);
    assert!(!bench.frame(NO_INPUT, None), "it is not tried again");
    // Installed again, it starts.
    bench.console.title = Some(Ok(()));
    assert!(!asked_from_the_page(&mut bench, GAME));
    bench.later(LEAVE_PAUSE);
    assert!(bench.frame(NO_INPUT, None));
}

#[test]
fn a_launch_waits_while_the_title_list_is_busy() {
    let mut bench = Bench::new(&Settings::default());
    bench.frame(NO_INPUT, Some(GAME));
    bench.console.title = None;
    bench.later(LEAVE_PAUSE);
    assert!(!bench.frame(NO_INPUT, None) && bench.state.is_closing(), "looked at again next frame");
    bench.console.title = Some(Ok(()));
    assert!(bench.frame(NO_INPUT, None));
    assert_eq!(bench.lights.leaving(), Some(GAME));
}

#[test]
fn a_title_removed_while_the_app_closes_is_not_jumped_to() {
    let mut bench = Bench::new(&Settings::default());
    bench.frame(NO_INPUT, Some(GAME));
    bench.later(LEAVE_PAUSE);
    assert!(bench.frame(NO_INPUT, None));
    bench.console.title = Some(Err(Failure::UnknownTitle));
    assert_eq!(bench.lights.finish_leaving(&mut bench.console), None);
    assert_eq!(bench.console.dropped, [GAME]);
}

/// What the lights hear after the lid keys.
fn heard_through_the_lid(bench: &Bench, lid: &mut LidKeys, keys: Read, is_on: bool) -> Input {
    let mut pass = remote::Console { keys, finger: Finger::Up, stick: 0 };
    lid.take(&mut pass, !bench.console.lid_open, is_on, bench.console.now);
    Inputs::default().join(pass, &bench.state, bench.console.now, false).lights(true)
}

#[test]
fn shoulder_keys_under_a_closed_lid_neither_start_nor_drop_a_waiting_launch() {
    let down = |keys| Read { down: keys, repeat: keys, held: keys, ..Read::default() };
    let up = |keys| Read { up: keys, ..Read::default() };
    let both = Buttons::L | Buttons::R;
    let presses = [Buttons::L, Buttons::R, both].map(|keys| [down(keys), up(keys)]);
    // The switch on with a song live, then off.
    for is_on in [true, false] {
        let mut bench = under_a_closed_lid();
        asked_from_the_page(&mut bench, GAME);
        let mut lid = LidKeys::default();
        for keys in presses.as_flattened() {
            let input = heard_through_the_lid(&bench, &mut lid, *keys, is_on);
            assert_eq!(input, NO_INPUT, "the lights hear a key the lid keys took");
            assert!(!bench.frame(input, None), "a shoulder key starts the launch");
        }
        // A shoulder key no lid key took.
        assert!(!bench.frame(SHOULDER_KEY, None), "a shoulder key starts the launch");
        waits(&mut bench);
        assert_eq!(count(&bench, &Note::launch_waits_for_lid()), 1, "the launch was asked once");
        assert!(opens_and_leaves(&mut bench));
        assert_eq!(bench.lights.leaving(), Some(GAME));
    }
}

#[test]
fn a_core_jump_under_a_closed_lid_waits_and_ignores_shoulder_keys() {
    let (core, _) = core_jump(RETRO_GAME);
    let mut bench = under_a_closed_lid();
    assert!(!asked_from_the_page(&mut bench, core.clone()));
    assert!(!bench.state.is_closing() && bench.has_logged(&Note::launch_waits_for_lid()));
    assert!(!bench.frame(SHOULDER_KEY, None), "a shoulder key starts the jump");
    waits(&mut bench);
    assert!(opens_and_leaves(&mut bench));
    assert_eq!(bench.lights.leaving(), Some(core));
    // Closing the lid after confirming holds it too.
    let (closing, _) = core_jump(RETRO_GAME);
    let mut late = Bench::new(&Settings::default());
    late.work = SERVING_UNDER_LID;
    assert!(!late.frame(NO_INPUT, Some(closing.clone())));
    late.console.lid_open = false;
    late.later(LEAVE_PAUSE);
    assert!(!late.frame(NO_INPUT, None));
    assert!(late.has_logged(&Note::launch_waits_for_lid()));
    waits(&mut late);
    assert!(opens_and_leaves(&mut late));
    assert_eq!(late.lights.leaving(), Some(closing));
}

#[test]
fn a_held_core_jump_takes_back_its_note_when_replaced_or_dropped() {
    let note_in = |sd: &dyn Fs, noted: &NotedJumps, path: &str| {
        sd.mkdirs(dirs::APP).unwrap();
        let (power, handoff) = core_jump(path);
        let jump = Jump { core: FCEUMM, at: 14_156_640, launches: Some(0), path: path.into() };
        assert!(started::note(sd, jump.clone()).is_empty());
        noted.keep(handoff, jump);
        power
    };
    let jumps = |sd: &dyn Fs| -> Vec<String> {
        let bytes = sd.read_all(PLAYS_FILE).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        text.lines().filter(|line| line.starts_with("jump\t")).map(str::to_string).collect()
    };
    // Replaced while waiting under a closed lid.
    let app = AppBench::new("held-retro-replaced", Some(&answered()));
    let noted = NotedJumps::default();
    let first = note_in(app.app.sd.as_ref(), &noted, RETRO_GAME);
    let mut bench = under_a_closed_lid();
    asked_from_the_page(&mut bench, first.clone());
    assert_eq!(jumps(app.app.sd.as_ref()).len(), 1);
    asked_from_the_page(&mut bench, OTHER_GAME);
    assert_eq!(bench.console.dropped, [first]);
    bench.console.dropped.iter().for_each(|action| noted.take_back(app.app.sd.as_ref(), &bench.state, action));
    assert!(jumps(app.app.sd.as_ref()).is_empty(), "replaced jump's note was taken back");
    // Dropped on app exit while still waiting.
    let app = AppBench::new("held-retro-dropped", Some(&answered()));
    let noted = NotedJumps::default();
    let held = note_in(app.app.sd.as_ref(), &noted, RETRO_GAME);
    let mut bench = under_a_closed_lid();
    asked_from_the_page(&mut bench, held.clone());
    assert_eq!(bench.lights.finish_leaving(&mut bench.console), None);
    assert_eq!(bench.console.dropped, [held]);
    bench.console.dropped.iter().for_each(|action| noted.take_back(app.app.sd.as_ref(), &bench.state, action));
    assert!(jumps(app.app.sd.as_ref()).is_empty(), "dropped jump's note was taken back");
    assert!(app.app.sd.stat(PLAYS_FILE).is_ok());
}

#[test]
fn a_held_core_jump_uses_its_asked_minute_against_the_window() {
    const ASKED: u32 = 14_156_640;
    let jump = Jump { core: FCEUMM, at: ASKED, launches: Some(0), path: RETRO_GAME.into() };
    let run = |started_at: u32| -> Vec<Outcome> {
        let mut closer = Closer::new(std::slice::from_ref(&jump));
        closer.add(PlayEvent { title: FCEUMM, kind: PlayKind::Launch, minutes: started_at });
        closer.add(PlayEvent { title: FCEUMM, kind: PlayKind::Exit, minutes: started_at + 12 });
        closer.finish(started_at + 20).into_iter().map(|(_, outcome)| outcome).collect()
    };
    assert_eq!(run(ASKED + 2), [Outcome::Started { at: ASKED + 2, minutes: 12 }]);
    assert_eq!(run(ASKED + 10), [Outcome::Dropped]);
}
