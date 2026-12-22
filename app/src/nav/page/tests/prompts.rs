//! What a page may answer, tick and cancel.

use super::*;

#[test]
fn a_page_cancels_no_job_only_the_console_may() {
    for kind in [Kind::Copy, Kind::Install] {
        let mut bench = on("page-cancel", Tab::Activity);
        let job = bench.app.state.begin(Job::new(kind, Subject::Name("sys".into())), 0, Reach::Console);
        for key in [Key::X, Key::A] {
            from_page(&mut bench, key);
        }
        if kind == Kind::Install {
            assert!(matches!(bench.nav.ask, Some(Ask::CancelJob { .. })), "an install asks first");
            bench.nav.ask_since = Instant::now().checked_sub(CONFIRM_GUARD).unwrap();
            from_page(&mut bench, Key::Y);
        }
        assert!(refused(&bench) && !job.transfer.is_cancelled(), "{kind:?}");
        for key in [Key::X, Key::A] {
            bench.press(key);
        }
        if kind == Kind::Install {
            crate::nav::tests::confirm(&mut bench);
        }
        assert!(job.transfer.is_cancelled(), "the console may: {kind:?}");
    }
}
