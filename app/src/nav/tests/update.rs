//! The screens while an installed update waits to restart.

use std::sync::atomic::Ordering;

use server::state::{Active, Job, Kind, Reach, Subject};
use ui::model::{Key, Tab, Top};

use super::on;
use crate::platform::UpdateStage;
use crate::tests::Bench;

fn stage(bench: &Bench, stage: UpdateStage) {
    bench.fake.update_stage.store(stage as u8, Ordering::Relaxed);
}

fn installing(bench: &Bench, name: &str) -> Active {
    bench.app.state.begin(Job::new(Kind::Install, Subject::Name(name.into())), 1, Reach::Anywhere)
}

/// Whether the update has both screens.
fn is_covered(bench: &mut Bench) -> bool {
    matches!(bench.screens().0.body, Top::Notice(_))
}

#[test]
fn an_installed_update_gives_the_screens_back_while_other_work_holds_it() {
    let mut bench = on("update-held", Tab::Activity);
    let own = installing(&bench, "kgb.cia");
    stage(&bench, UpdateStage::Updating);
    assert!(is_covered(&mut bench));
    stage(&bench, UpdateStage::Updated);
    assert!(is_covered(&mut bench), "its own row is still being recorded");
    // The next one may ask, or be cancelled.
    let next = bench.app.state.begin_queued("next.cia", 1);
    drop(own);
    assert!(!is_covered(&mut bench), "a question would wait unseen");
    bench.press(Key::R);
    assert_ne!(bench.nav.tab, Tab::Activity, "keys act");
    drop(next);
    assert!(is_covered(&mut bench), "now it restarts");
}
