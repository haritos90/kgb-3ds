use super::*;

#[test]
fn a_restart_under_a_closed_lid_serves_until_lit_then_waits_two_seconds() {
    let mut bench = Bench::new(&Settings::default());
    bench.work = SERVING_UNDER_LID;
    bench.console.lid_open = false;
    assert!(!bench.frame(NO_INPUT, None));
    assert!(!bench.lights.is_lit() && !bench.console.lit, "the closed lid darkens the screens");
    assert!(!bench.console.allowed.sleep, "serving keeps the console awake");
    // The update installs and asks to restart.
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)));
    assert!(bench.has_logged(&Note::restart_waits_for_lid()));
    assert!(!bench.state.is_closing(), "the server keeps serving meanwhile");
    bench.later(UPDATE_RESTART_PAUSE * 4);
    assert!(!bench.frame(NO_INPUT, None), "a due restart waits for the lid");
    assert!(!bench.state.is_closing());
    // The lid opens: the screens come back first.
    bench.console.lid_open = true;
    assert!(!bench.frame(NO_INPUT, None));
    assert!(bench.lights.is_lit() && bench.console.lit && bench.console.relit == 1);
    assert!(!bench.state.is_closing(), "work is refused only once lit");
    bench.later(Duration::from_millis(100));
    assert!(!bench.frame(NO_INPUT, None));
    assert!(bench.state.is_closing() && bench.has_logged(&Note::closing_for_action()));
    bench.later(RESTART_SETTLE.saturating_sub(MOMENT));
    assert!(!bench.frame(NO_INPUT, None), "the screens stay lit a moment first");
    bench.later(MOMENT);
    assert!(bench.frame(NO_INPUT, None), "two seconds lit, the restart goes");
}

#[test]
fn a_restart_with_the_lid_open_closes_at_once_and_leaves_after_its_note() {
    let mut bench = Bench::new(&Settings::default());
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)));
    assert!(bench.state.is_closing() && !bench.has_logged(&Note::restart_waits_for_lid()));
    bench.later(UPDATE_RESTART_PAUSE);
    // Lit since the request: the note's pause covers the settling.
    assert!(bench.frame(NO_INPUT, None));
}

#[test]
fn a_restart_waits_for_writing_and_says_so_once() {
    let mut bench = Bench::new(&Settings::default());
    let upload = writing(&bench.state);
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)));
    bench.later(UPDATE_RESTART_PAUSE);
    assert!(!bench.frame(NO_INPUT, None) && !bench.frame(NO_INPUT, None));
    assert!(!bench.state.is_closing(), "new work is still taken");
    let told = bench
        .state
        .with_log_since(0, |since| since.lines.filter(|line| line.note == Note::restart_waits_for_work()).count());
    assert_eq!(told, 1);
    drop(upload);
    bench.state.with_transfers(|list| assert!(list.is_empty()));
    assert!(!bench.frame(NO_INPUT, None), "lit again from now");
    bench.later(RESTART_SETTLE);
    assert!(bench.frame(NO_INPUT, None));
}

#[test]
fn a_restart_waits_for_unsaved_text_and_refuses_no_work_meanwhile() {
    let mut bench = Bench::new(&Settings::default());
    bench.console.unsaved = "scale = 2";
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)));
    bench.later(UPDATE_RESTART_PAUSE * 4);
    assert!(!bench.frame(NO_INPUT, None), "restarted over unsaved text");
    assert!(!bench.state.is_closing(), "the text can still be saved");
    assert!(!bench.has_logged(&Note::restart_waits_for_lid()));
    bench.console.unsaved = "";
    assert!(!bench.frame(NO_INPUT, None) && bench.state.is_closing());
    bench.later(RESTART_SETTLE);
    assert!(bench.frame(NO_INPUT, None), "settled, the restart goes");
}

#[test]
fn a_restart_lets_the_install_queue_empty_before_it_closes() {
    let mut bench = Bench::new(&Settings::default());
    let queued = ["b.cia", "c.cia"].map(|name| bench.state.begin_queued(name, 1));
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)));
    for waiting in queued {
        bench.later(UPDATE_RESTART_PAUSE * 4);
        assert!(!bench.frame(NO_INPUT, None), "installs still wait");
        assert!(!bench.state.is_closing(), "closing starts none of them");
        drop(waiting);
    }
    assert!(!bench.frame(NO_INPUT, None) && bench.state.is_closing());
    bench.later(RESTART_SETTLE);
    assert!(bench.frame(NO_INPUT, None), "nothing waits any more");
}

#[test]
fn a_restart_waits_for_work_that_a_long_job_held() {
    let mut bench = Bench::new(&Settings::default());
    let row = || bench.state.queue(Job::new(Kind::Install, Subject::Name("a.cia".into())), Reach::Anywhere);
    let (waiting, cancelled) = (row(), row());
    cancelled.transfer.cancel();
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)));
    bench.later(UPDATE_RESTART_PAUSE * 4);
    assert!(!bench.frame(NO_INPUT, None) && !bench.state.is_closing(), "it starts within a second");
    waiting.hand_over();
    assert!(!bench.frame(NO_INPUT, None) && bench.state.is_closing(), "a cancelled one holds nothing");
}

#[test]
fn an_install_queued_behind_a_closing_holds_no_restart() {
    let mut bench = Bench::new(&Settings::default());
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)));
    assert!(bench.state.is_closing());
    let _waiting = bench.state.begin_queued("b.cia", 1);
    bench.later(UPDATE_RESTART_PAUSE);
    assert!(bench.frame(NO_INPUT, None), "each waits for the other");
}

#[test]
fn a_closing_restart_serves_again_once_the_lid_shuts_or_text_is_typed() {
    let mut bench = Bench::new(&Settings::default());
    bench.work = SERVING_UNDER_LID;
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)) && bench.state.is_closing());
    bench.console.lid_open = false;
    assert!(!bench.frame(NO_INPUT, None));
    assert!(!bench.state.is_closing() && bench.has_logged(&Note::restart_waits_for_lid()));
    bench.later(UPDATE_RESTART_PAUSE * 4);
    assert!(!bench.frame(NO_INPUT, None) && !bench.state.is_closing(), "a page is refused for hours");
    bench.console.lid_open = true;
    assert!(!bench.frame(NO_INPUT, None) && !bench.frame(NO_INPUT, None));
    assert!(bench.state.is_closing(), "lit again, it closes");
    // Typed in the moment before it goes.
    bench.console.unsaved = "scale = 2";
    assert!(!bench.frame(NO_INPUT, None) && !bench.state.is_closing());
    bench.console.unsaved = "";
    assert!(!bench.frame(NO_INPUT, None) && bench.state.is_closing());
    bench.later(RESTART_SETTLE);
    assert!(bench.frame(NO_INPUT, None));
}

#[test]
fn a_restart_waits_for_an_uninstall_and_goes_after() {
    let mut bench = Bench::new(&Settings::default());
    let uninstall = bench.state.begin(Job::new(Kind::Uninstall, Subject::Title("Game".into())), 1, Reach::Anywhere);
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)));
    bench.later(UPDATE_RESTART_PAUSE);
    assert!(!bench.frame(NO_INPUT, None) && !bench.frame(NO_INPUT, None));
    assert!(!bench.state.is_closing(), "new work is still taken");
    let told = bench
        .state
        .with_log_since(0, |since| since.lines.filter(|line| line.note == Note::restart_waits_for_work()).count());
    assert_eq!(told, 1);
    drop(uninstall);
    assert!(!bench.frame(NO_INPUT, None) && bench.state.is_closing());
    bench.later(RESTART_SETTLE);
    assert!(bench.frame(NO_INPUT, None));
}
