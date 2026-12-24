use std::sync::Arc;
use std::time::Duration;

use server::config::Settings;
use server::state::{Active, Job, Kind, Reach, Subject};

use super::*;

const SECOND: Duration = Duration::from_secs(1);

fn begin(state: &Arc<State>, name: &str) -> Active {
    state.begin(Job::new(Kind::Copy, Subject::Name(name.into())), 1 << 20, Reach::Anywhere)
}

#[test]
fn each_second_adds_what_every_job_moved_in_it() {
    let state = Arc::new(State::new(Settings::default()));
    let mut speed = Speed::new();
    let start = speed.at;
    let (one, two) = (begin(&state, "one"), begin(&state, "two"));
    one.transfer.add_done(1000);
    two.transfer.add_done(500);
    speed.sample(&state, start + SECOND);
    one.transfer.add_done(200);
    speed.sample(&state, start + SECOND * 2);
    // A press asks again within the same second.
    one.transfer.add_done(50);
    speed.sample(&state, start + SECOND * 2 + Duration::from_millis(100));
    speed.sample(&state, start + SECOND * 3);
    drop((one, two));
    speed.sample(&state, start + SECOND * 4);
    let shown = speed.shown(&state, &Rates::default());
    assert_eq!((shown.history, shown.now, shown.peak), (vec![1500, 200, 50, 0], 0, 1500));
}

#[test]
fn bytes_kept_from_before_and_counted_items_are_no_speed() {
    let state = Arc::new(State::new(Settings::default()));
    let mut speed = Speed::new();
    let start = speed.at;
    let resumed = state.begin_resumed("app.cia", 9000, 4000);
    let delete = begin(&state, "old");
    delete.transfer.set_counts_items(true);
    delete.transfer.add_done(3);
    speed.sample(&state, start + SECOND);
    resumed.transfer.add_done(100);
    speed.sample(&state, start + SECOND * 2);
    assert_eq!(speed.shown(&state, &Rates::default()).history, [0, 100]);
}

#[test]
fn the_last_minute_is_kept_and_no_more() {
    let state = Arc::new(State::new(Settings::default()));
    let mut speed = Speed::new();
    let start = speed.at;
    let job = begin(&state, "one");
    for second in 1..=HISTORY_SAMPLES as u32 + 5 {
        job.transfer.add_done(u64::from(second));
        speed.sample(&state, start + SECOND * second);
    }
    let shown = speed.shown(&state, &Rates::default());
    assert_eq!((shown.history.len(), shown.history[0], shown.peak), (HISTORY_SAMPLES, 6, 65));
}
