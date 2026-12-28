//! HOME and POWER while something is written, and after.

use server::config::Settings;
use server::state::{Job, Kind, Reach, Subject};

use super::{Bench, NO_INPUT, SERVING_UNDER_LID, Work, writing};

impl Bench {
    /// Jumps to the HOME Menu so far, after a pass.
    fn heed_jump(&mut self) -> usize {
        let state = self.state.clone();
        self.lights.heed_jump(&mut self.console, &state);
        self.console.jumps
    }
}

#[test]
fn power_waits_for_writing_and_acts_in_the_first_pass_after() {
    let mut bench = Bench::new(&Settings::default());
    let install = writing(&bench.state);
    assert_eq!((bench.heed_jump(), bench.console.told_waits), (0, 0), "nothing was pressed");
    bench.console.presses += 1;
    assert_eq!((bench.heed_jump(), bench.heed_jump()), (0, 0));
    assert_eq!(bench.console.told_waits, 1, "said once");
    drop(install);
    assert_eq!((bench.heed_jump(), bench.heed_jump()), (1, 1));
    // The next press during work is told of again.
    let _install = writing(&bench.state);
    bench.console.presses += 1;
    assert_eq!((bench.heed_jump(), bench.console.told_waits), (1, 2));
}

#[test]
fn a_home_press_the_system_rejected_acts_once_the_work_ends() {
    let mut bench = Bench::new(&Settings::default());
    let install = writing(&bench.state);
    bench.console.rejected += 1;
    assert_eq!((bench.heed_jump(), bench.heed_jump()), (0, 0));
    assert_eq!(bench.console.told_waits, 1, "said once");
    drop(install);
    assert_eq!((bench.heed_jump(), bench.heed_jump()), (1, 1), "a press goes HOME once");
    // The work ended before the press was told of.
    bench.console.rejected += 1;
    assert_eq!((bench.heed_jump(), bench.heed_jump()), (2, 2));
    assert_eq!(bench.console.told_waits, 1);
}

#[test]
fn a_press_waits_for_an_install_that_begins_in_the_same_frame() {
    for is_home in [true, false] {
        let mut bench = Bench::new(&Settings::default());
        bench.console.allowed.jump = false;
        let press = if is_home { &mut bench.console.rejected } else { &mut bench.console.presses };
        *press += 1;
        assert_eq!((bench.heed_jump(), bench.heed_jump(), bench.console.told_waits), (0, 0, 1));
        bench.console.allowed.jump = true;
        assert_eq!((bench.heed_jump(), bench.heed_jump()), (1, 1), "HOME {is_home}");
    }
}

#[test]
fn a_press_with_nothing_written_acts_at_once() {
    let mut bench = Bench::new(&Settings::default());
    bench.console.presses += 1;
    assert_eq!((bench.heed_jump(), bench.console.told_waits), (1, 0));
}

#[test]
fn a_waiting_press_lights_screens_dark_by_choice_only() {
    let mut bench = Bench::new(&Settings::default());
    let _install = writing(&bench.state);
    bench.darken();
    bench.fade_out();
    bench.console.presses += 1;
    bench.heed_jump();
    assert!(bench.lights.is_lit() && bench.console.lit && bench.console.told_waits == 1);
    let mut lidded = Bench::new(&Settings::default());
    let _upload = writing(&lidded.state);
    lidded.work = SERVING_UNDER_LID;
    lidded.console.lid_open = false;
    lidded.frame(NO_INPUT, None);
    lidded.console.presses += 1;
    lidded.heed_jump();
    assert!(!lidded.console.lit && lidded.lights.is_under_lid(), "a closed lid stays dark");
}

#[test]
fn an_uninstall_holds_home_sleep_and_power_until_it_ends() {
    let mut bench = Bench::new(&Settings::default());
    let uninstall = bench.state.begin(Job::new(Kind::Uninstall, Subject::Title("Game".into())), 1, Reach::Anywhere);
    let sync = |bench: &mut Bench| {
        bench.work =
            Work { is_writing: bench.state.is_writing(), is_asking: bench.state.is_only_asking(), ..Work::default() };
        bench.frame(NO_INPUT, None);
    };
    sync(&mut bench);
    assert!(!bench.console.allowed.home && !bench.console.allowed.sleep);
    bench.console.lid_open = false;
    sync(&mut bench);
    assert!(!bench.console.allowed.sleep && bench.lights.is_under_lid());
    bench.console.lid_open = true;
    sync(&mut bench);
    bench.console.rejected += 1;
    bench.console.presses += 1;
    assert_eq!((bench.heed_jump(), bench.console.told_waits), (0, 1));
    uninstall.transfer.cancel();
    sync(&mut bench);
    assert!(!bench.console.allowed.home && !bench.console.allowed.sleep && bench.heed_jump() == 0);
    drop(uninstall);
    sync(&mut bench);
    assert!(bench.console.allowed.home && bench.console.allowed.sleep);
    assert_eq!(bench.heed_jump(), 1);
}
