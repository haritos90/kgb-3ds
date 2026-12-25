//! What tells of a question nobody has answered yet.

use server::state::{Job, JobEnd, Kind as JobKind, Reach, Subject, Which};
use server::store::follow::Phase;

use super::*;
use crate::nav::Beacon;
use crate::platform::{Glow, Pattern};
use crate::tests::wait_until;

/// Lantern's run at its first question, the light on.
fn asking(test: &str, count: usize) -> Bench {
    let unpack = |name: &str| step("extractFile", &["file", name, "input", "", "output", "/"]);
    let (menu, system) = (zip("boot.3dsx", b"menu"), zip("luma/config.ini", b"set"));
    let both = [["a.zip", "/a.zip"], ["b.zip", "/b.zip"]].map(|[from, to]| [download(from, to), unpack(to)]);
    let bodies: [(&str, &[u8]); 3] = [("lantern.3dsx", b"new"), ("a.zip", &menu), ("b.zip", &system)];
    let mut bench = placed(test, &[with_steps(&both[..count].concat())], &bodies);
    bench.app.state.edit_settings(|settings| settings.has_job_led = true);
    run(&mut bench, "Install");
    wait_for(&bench, 1);
    bench
}

/// Waits for the question `number` of the only run.
fn wait_for(bench: &Bench, number: u32) {
    let is_it = |phase: Phase| matches!(phase, Phase::Asking(question) if question.number == number);
    wait_until(|| bench.app.store_runs().iter().any(|run| is_it(run.look().phase)), "the question");
}

/// The patterns shown since the last look.
fn shown(bench: &Bench) -> Vec<Pattern> {
    std::mem::take(&mut *bench.fake.led.lock().unwrap())
}

/// Ends the only run without an answer.
fn end(bench: &mut Bench) {
    bench.app.cancel(Which::Every, Source::Console);
    finish(bench);
}

#[test]
fn a_question_blinks_until_a_press_and_the_next_one_again() {
    let mut bench = asking("store-light", 2);
    let (mut beacon, now) = (Beacon::default(), Instant::now());
    let mut frames = |bench: &Bench, is_pressed: bool| {
        let changes = [is_pressed, false].map(|is_pressed| beacon.follow(&bench.app, is_pressed, now));
        let told = shown(bench);
        assert_eq!(changes.into_iter().filter(|has_changed| *has_changed).count(), told.len(), "each change is told");
        told
    };
    assert_eq!(frames(&bench, false), [Pattern::of(Glow::Asks)]);
    assert!(frames(&bench, false).is_empty(), "one call lasts");
    assert_eq!(frames(&bench, true), [Pattern::OFF]);
    assert!(frames(&bench, false).is_empty(), "it was seen");
    question(&mut bench);
    answer(&mut bench, Key::Y);
    wait_for(&bench, 2);
    assert_eq!(frames(&bench, false), [Pattern::of(Glow::Asks)]);
    end(&mut bench);
    assert_eq!(frames(&bench, false), [Pattern::OFF], "a cancelled run leaves it dark");
}

#[test]
fn a_question_lights_nothing_while_the_setting_is_off() {
    let mut bench = asking("store-light-off", 1);
    bench.app.state.edit_settings(|settings| settings.has_job_led = false);
    let mut beacon = Beacon::default();
    let has_changed = (0..3).any(|_| beacon.follow(&bench.app, false, Instant::now()));
    assert!(!has_changed && shown(&bench).is_empty());
    end(&mut bench);
}

#[test]
fn a_run_that_only_waits_counts_as_no_work_beside_no_other() {
    let mut bench = asking("store-only-asks", 1);
    assert!(bench.app.state.is_writing() && bench.app.state.is_only_asking());
    let upload = Job::new(JobKind::Upload, Subject::Name("a.bin".into()));
    let other = bench.app.state.begin(upload, 1, Reach::Anywhere);
    assert!(!bench.app.state.is_only_asking(), "another job writes");
    other.end(JobEnd::Cancelled);
    assert!(bench.app.state.is_only_asking());
    end(&mut bench);
    assert!(!bench.app.state.is_only_asking());
}
