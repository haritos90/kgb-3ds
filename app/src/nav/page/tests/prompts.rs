//! What a page may answer, tick and cancel.

use server::storage::Unpack;

use super::*;
use crate::nav::files::clash::Clash;
use crate::nav::files::counting::Counting;
use crate::nav::tests::{answer, pass_guard};
use crate::tests::{Fake, OWN, package, wait_until};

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
        let mut bench = on("page-cancel", Tab::Home);
        let job = bench.app.state.begin(Job::new(kind, Subject::Name("sys".into())), 0, Reach::Console);
        for key in [Key::A, Key::A] {
            pass_guard(&mut bench);
            from_page(&mut bench, key);
        }
        if kind == Kind::Install {
            assert!(matches!(bench.nav.ask, Some(Ask::CancelJob { .. })), "an install asks first");
            pass_guard(&mut bench);
            from_page(&mut bench, Key::Y);
        }
        assert!(refused(&bench) && !job.transfer.is_cancelled(), "{kind:?}");
        for key in [Key::A, Key::A] {
            answer(&mut bench, key);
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

/// `package` under another title.
fn of_another_title() -> Vec<u8> {
    let mut other = package();
    other[0x21D3] ^= 1;
    other
}

/// A console that may replace itself, a package at hand.
fn replaceable(name: &str) -> Bench {
    let bench = Bench::on_console(name, &answered(), Fake::installed(OWN, Vec::new()));
    bench.app.sd.write_all("/game.cia", &package()).unwrap();
    bench
}

/// The title installed last, once the queue is empty.
fn installed(bench: &Bench) -> Vec<u8> {
    wait_until(|| !bench.app.state.is_installing(), "the install never ended");
    bench.fake.host.installed.locked().clone()
}

fn has_logged(bench: &Bench, line: &str) -> bool {
    let locale = ui::Language::DEFAULT.locale();
    bench.app.state.with_log_since(0, |mut fresh| fresh.lines.any(|logged| logged.text(locale) == line))
}

#[test]
fn a_page_installs_no_package_of_the_app_itself() {
    let mut bench = replaceable("page-own-package");
    bench.app.sd.write_all("/other.cia", &of_another_title()).unwrap();
    let mut several = installing(false);
    if let Ask::Install { paths, .. } = &mut several {
        paths.insert(0, "/other.cia".into());
    }
    asked(&mut bench, several);
    from_page(&mut bench, Key::Y);
    assert!(installed(&bench) == of_another_title(), "other titles are a page's too");
    assert!(has_logged(&bench, "INSTALL game.cia: KGB package not signed"));
    asked(&mut bench, installing(false));
    bench.press(Key::Y);
    assert!(installed(&bench) == package(), "the console may");
}

#[test]
fn a_package_swapped_behind_a_long_job_does_not_become_the_app() {
    for (name, before, is_taken) in [("swapped", of_another_title(), false), ("same", package(), true)] {
        let mut bench = replaceable(&format!("own-waits-{name}"));
        bench.app.sd.write_all("/game.cia", &before).unwrap();
        let long = bench.app.state.begin(Job::new(Kind::Delete, Subject::Name("films".into())), 0, Reach::Anywhere);
        long.transfer.set_long(true);
        asked(&mut bench, installing(false));
        bench.press(Key::Y);
        bench.app.sd.write_all("/game.cia", &package()).unwrap();
        drop(long);
        bench.nav.files.pump(&bench.app);
        assert_eq!(installed(&bench) == package(), is_taken, "{name}");
        assert_eq!(has_logged(&bench, "INSTALL game.cia: package is not the signed release"), !is_taken, "{name}");
    }
}

#[test]
fn a_page_opens_the_test_crash_but_crashes_nothing() {
    let mut bench = on("page-test-crash", Tab::System);
    asked(&mut bench, Ask::TestCrash);
    for key in [Key::A, Key::Y] {
        assert!(matches!(from_page(&mut bench, key), Flow::Stay) && refused(&bench), "{key:?}");
        assert!(matches!(bench.nav.ask, Some(Ask::TestCrash)), "{key:?}");
    }
    from_page(&mut bench, Key::B);
    assert!(bench.nav.ask.is_none() && !refused(&bench), "Cancel is the page's");
}
