//! What a page may answer, tick and cancel.

use server::storage::Unpack;

use super::*;
use crate::nav::files::clash::Clash;
use crate::nav::files::counting::Counting;

fn installing(deletes_source: bool) -> Ask {
    let (paths, counts) = (vec!["/game.cia".into()], Counting::default());
    Ask::Install { paths, deletes_source, charge: None, skipped: Vec::new(), older: None, counts }
}

fn unpacking(deletes_after: bool) -> Ask {
    let how = Unpack { deletes_after, ..Unpack::default() };
    Ask::Extract { path: "/pack.zip".into(), contents: None, free: None, how }
}

/// A paste onto a taken name, with no undo space.
fn pasting(keeps_both: bool) -> Ask {
    let mut clash = Clash::for_hint_test();
    (clash.is_lost, clash.keeps_both) = (true, keeps_both);
    Ask::Clash(clash)
}

/// Whether the open prompt's answer loses something.
fn is_armed(bench: &Bench) -> bool {
    match &bench.nav.ask {
        Some(Ask::Install { deletes_source, .. }) => *deletes_source,
        Some(Ask::Extract { how, .. }) => how.deletes_after,
        Some(Ask::Clash(clash)) => clash.loses_old(),
        _ => panic!("no such prompt"),
    }
}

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

#[test]
fn a_page_answers_no_prompt_that_loses_something_for_good() {
    let mut bench = on("page-loses", Tab::Home);
    for (name, ask) in [
        ("install", installing(true)),
        ("extract", unpacking(true)),
        ("replace", pasting(false)),
        ("pending", Ask::Pending(1)),
    ] {
        asked(&mut bench, ask);
        assert!(matches!(from_page(&mut bench, Key::Y), Flow::Stay), "{name}");
        assert!(refused(&bench) && bench.nav.ask.is_some(), "still asking: {name}");
    }
    for (name, ask, key) in [
        ("install", installing(false), Key::Y),
        ("extract", unpacking(false), Key::Y),
        ("keep both", pasting(true), Key::Y),
        ("skip", pasting(false), Key::X),
    ] {
        asked(&mut bench, ask);
        from_page(&mut bench, key);
        assert!(!refused(&bench) && bench.nav.ask.is_none(), "loses nothing: {name}");
    }
}

#[test]
fn a_page_sets_no_tick_that_makes_an_answer_lose_something() {
    let mut bench = on("page-ticks", Tab::Home);
    for (name, row, ask) in [
        ("install", 0, installing as fn(bool) -> Ask),
        ("extract", 1, unpacking),
        ("replace", 0, |is_armed| pasting(!is_armed)),
    ] {
        asked(&mut bench, ask(false));
        tapped_from_page(&mut bench, Touch::Row(row));
        assert!(refused(&bench) && !is_armed(&bench), "tapped: {name}");
        bench.nav.ask_row = row;
        for key in [Key::A, Key::Select] {
            from_page(&mut bench, key);
            assert!(!is_armed(&bench), "{key:?}: {name}");
        }
        assert!(refused(&bench), "{name}");
        bench.tap(Touch::Row(row));
        assert!(is_armed(&bench), "the console may: {name}");
    }
    asked(&mut bench, unpacking(false));
    tapped_from_page(&mut bench, Touch::Row(0));
    let is_beside = matches!(&bench.nav.ask, Some(Ask::Extract { how, .. }) if !how.is_into_folder);
    assert!(!refused(&bench) && is_beside, "a tick that loses nothing is a page's too");
    asked(&mut bench, pasting(false));
    tapped_from_page(&mut bench, Touch::Row(0));
    assert!(!refused(&bench) && !is_armed(&bench), "nor does keeping both");
}

#[test]
fn a_page_moves_onto_no_tick_and_sets_it_in_one_press() {
    let mut bench = on("page-tick-step", Tab::Home);
    asked(&mut bench, unpacking(false));
    let both = Keys::new(Buttons::A | Buttons::DOWN, Buttons::DOWN, Buttons::DOWN, (Buttons::empty(), 0), None);
    bench.keys(&both.by(Source::Page));
    assert!(refused(&bench) && !is_armed(&bench), "Down and A together");
}
