//! The tables' line: who stops it, and when it starts.

use server::config::Check::{App as Own, Games, List};
use server::state::Transfer;
use server::storage::GAMES_INDEX_FILE;

use super::apart::{by_hand, check, full_site, games_hash, online, states};
use super::*;
use crate::homebrew::claim::Claim;
use crate::period::ANSWER_WAIT;
use crate::tests::{Pause, wait_until};

/// How each check's job ended, in the order of `Check::ALL`.
fn ends(app: &App) -> [Option<JobEnd>; 3] {
    Check::ALL.map(|check| {
        app.state.finished().into_iter().find_map(|finished| match finished {
            Finished::Job(ended) if ended.job.subject == Subject::Check(check) => Some(ended.end),
            _ => None,
        })
    })
}

/// Workers run apart, and `bench`'s site holds `url` back.
fn holding(bench: &Bench, url: &str) -> Pause {
    let (pause, url) = (Pause::default(), url.to_string());
    let gate = pause.clone();
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    *bench.fake.during.lock().unwrap() = Some(Arc::new(move |asked| {
        if asked == url {
            gate.pass();
        }
    }));
    pause
}

fn has_asked_tables(bench: &Bench) -> bool {
    bench.asked().iter().any(|url| *url == at(HASH_NAME) || *url == games_hash())
}

#[test]
fn a_cancel_or_a_closing_app_stops_the_tables_with_the_apps_check() {
    for name in ["cancelled", "closing"] {
        let bench = online(&format!("line-{name}"), &by_hand(), full_site(NEWER));
        let state = bench.app.state.clone();
        *bench.fake.during.lock().unwrap() = Some(Arc::new(move |url| {
            if url != LATEST_URL {
                return;
            }
            if name == "closing" {
                assert!(state.begin_closing());
            } else {
                assert_eq!(state.cancel_all(), 3, "one cancel for all three");
            }
        }));
        bench.app.check_updates();
        assert!(!has_asked_tables(&bench), "{name}: {:?}", bench.asked());
        let [_, list, games] = ends(&bench.app);
        // One that closing ended leaves no row.
        let told = (name == "cancelled").then_some(JobEnd::Cancelled);
        assert_eq!([list, games], [told.clone(), told], "{name}");
        assert_eq!(states(&bench.app)[1..], [const { CheckState::Idle }; 2], "{name}");
        assert!(!bench.app.homebrew.is_running() && bench.app.state.transfer_count() == 0);
    }
}

#[test]
fn checks_cut_short_by_closing_are_no_news_at_the_next_launch() {
    for has_ended in [false, true] {
        let mut bench = online(&format!("line-closed-{has_ended}"), &by_hand(), full_site(NEWER));
        let answer = holding(&bench, LATEST_URL);
        let held = answer.hold();
        bench.app.check_updates();
        wait_until(|| answer.is_reached(), "the app's check never asked");
        bench.app.shut_down();
        assert_eq!(bench.app.state.transfer_count(), 3, "closing waited for a check");
        if has_ended {
            drop(held);
            bench.fake.workers.settle();
            assert_eq!(bench.app.state.transfer_count(), 0);
            bench.app.keep_done();
        } else {
            bench.app.keep_done();
            drop(held);
            bench.fake.workers.settle();
        }
        let next = crate::tests::restarted(&bench, Vec::new());
        crate::done::restore(&next.app);
        assert_eq!(next.app.state.finished(), [], "ended before the list was kept: {has_ended}");
    }
}

#[test]
fn a_cancel_of_the_apps_check_alone_leaves_the_tables_their_turn() {
    let bench = online("line-one-cancelled", &by_hand(), full_site(NEWER));
    let state = bench.app.state.clone();
    *bench.fake.during.lock().unwrap() = Some(Arc::new(move |url| {
        if url == LATEST_URL {
            let is_own = |row: &&Arc<Transfer>| row.job().subject == Subject::Check(Own);
            let own = state.with_transfers(|list| list.iter().find(is_own).map(|row| row.id())).unwrap();
            assert!(state.cancel(own));
        }
    }));
    bench.app.check_updates();
    assert_eq!(ends(&bench.app), [Some(JobEnd::Cancelled), Some(JobEnd::Done), Some(JobEnd::Done)]);
}

#[test]
fn a_slow_answer_holds_the_tables_back_a_few_seconds_alone() {
    let bench = online("line-slow", &by_hand(), full_site(NEWER));
    let answer = holding(&bench, LATEST_URL);
    let held = answer.hold();
    let now = bench.app.state.now();
    bench.app.state.hold_clock(Some(now));
    bench.app.check_updates();
    wait_until(|| answer.is_reached(), "the app's check never asked");
    bench.app.tick_homebrew(true, now + ANSWER_WAIT.saturating_sub(Duration::from_millis(1)));
    assert_eq!(bench.fake.workers.running(), 1, "the tables still wait");
    bench.app.tick_homebrew(true, now + ANSWER_WAIT);
    wait_until(|| states(&bench.app)[1..] == [const { CheckState::Ok }; 2], "the tables never ran");
    assert_eq!(states(&bench.app)[0], CheckState::Running);
    drop(held);
    bench.fake.workers.settle();
    assert_eq!(states(&bench.app), [const { CheckState::Ok }; 3]);
    assert_eq!(bench.asked().iter().filter(|url| **url == at(HASH_NAME)).count(), 1, "checked once");
}

#[test]
fn the_tables_are_checked_while_the_release_still_downloads() {
    let hand = Settings { app_check: AppUpdates::Download, ..by_hand() };
    // On one thread, the tables come before the package.
    let in_turn = online("line-before-package", &hand, full_site(NEWER));
    in_turn.app.check_updates();
    let asked = in_turn.asked();
    let place = |url: &str| asked.iter().position(|asked| asked == url).unwrap_or_else(|| panic!("{url}: {asked:?}"));
    assert!([at(HASH_NAME), games_hash()].iter().all(|hash| place(hash) < place(&package_url(NEWER))), "{asked:?}");
    // On two, a slow package holds neither back.
    let bench = online("line-beside-package", &hand, full_site(NEWER));
    let package = holding(&bench, &package_url(NEWER));
    let held = package.hold();
    bench.app.check_updates();
    wait_until(|| package.is_reached(), "the package was never asked for");
    wait_until(|| states(&bench.app) == [const { CheckState::Ok }; 3], "the tables waited for the package");
    assert!(bench.app.homebrew.downloading().is_some() && bench.app.homebrew.ready().is_none());
    drop(held);
    bench.fake.workers.settle();
    assert!(bench.app.homebrew.ready().is_some());
}

#[test]
fn a_table_pressed_second_waits_for_the_running_tables_worker() {
    let bench = online("line-joined", &by_hand(), full_site(NEWER));
    let table = holding(&bench, &at(HASH_NAME));
    let held = table.hold();
    check(&bench.app, List);
    wait_until(|| table.is_reached(), "the table's check never asked");
    check(&bench.app, Games);
    assert_eq!(bench.fake.workers.running(), 1, "one worker for both tables");
    assert_eq!(states(&bench.app), [CheckState::Idle, CheckState::Running, CheckState::Running]);
    assert_eq!(bench.app.state.transfer_count(), 2, "both can be cancelled");
    drop(held);
    bench.fake.workers.settle();
    assert_eq!(states(&bench.app), [CheckState::Idle, CheckState::Ok, CheckState::Ok]);
    // The line is free again for the next press.
    check(&bench.app, List);
    bench.fake.workers.settle();
    assert_eq!(bench.asked().iter().filter(|url| **url == at(HASH_NAME)).count(), 2);
}

#[test]
fn a_table_cancelled_behind_the_running_one_never_starts() {
    let bench = online("line-waiting-cancelled", &by_hand(), full_site(NEWER));
    let table = holding(&bench, &at(HASH_NAME));
    let held = table.hold();
    check(&bench.app, List);
    wait_until(|| table.is_reached(), "the table's check never asked");
    check(&bench.app, Games);
    let is_waiting = |row: &&Arc<Transfer>| row.job().subject == Subject::Check(Games);
    let waiting = bench.app.state.with_transfers(|list| list.iter().find(is_waiting).map(|row| row.id())).unwrap();
    assert!(bench.app.state.cancel(waiting));
    assert_eq!(ends(&bench.app), [const { None }; 3], "the running one goes on");
    drop(held);
    bench.fake.workers.settle();
    assert_eq!(ends(&bench.app), [None, Some(JobEnd::Done), Some(JobEnd::Cancelled)]);
    assert_eq!(states(&bench.app), [CheckState::Idle, CheckState::Ok, CheckState::Idle]);
    assert!(!bench.asked().contains(&games_hash()), "{:?}", bench.asked());
    assert!(!bench.app.homebrew.is_running() && bench.app.state.transfer_count() == 0);
}

#[test]
fn tables_without_a_free_thread_fail_and_can_be_pressed_again() {
    let bench = online("line-refused", &by_hand(), full_site(NEWER));
    let fake = bench.fake.clone();
    *bench.fake.during.lock().unwrap() = Some(Arc::new(move |url| {
        if url == LATEST_URL {
            fake.is_full.store(true, Ordering::Relaxed);
        }
    }));
    bench.app.check_updates();
    let [own, list, games] = ends(&bench.app);
    assert_eq!(own, Some(JobEnd::Newer(NEWER.into())), "it had its thread already");
    assert!([list, games].iter().all(|end| matches!(end, Some(JobEnd::Failed(_)))), "{:?}", ends(&bench.app));
    assert!(states(&bench.app)[1..].iter().all(|state| matches!(state, CheckState::Failed(_))));
    assert_eq!(bench.toast().as_deref(), Some("Homebrew not checked: no thread free"));
    assert!(!bench.app.homebrew.is_running());
    bench.fake.during.lock().unwrap().take();
    bench.fake.is_full.store(false, Ordering::Relaxed);
    [List, Games].into_iter().for_each(|table| check(&bench.app, table));
    assert_eq!(states(&bench.app), [const { CheckState::Ok }; 3]);
}

#[test]
fn an_index_waits_until_no_check_or_download_runs() {
    let first = online("line-index", &by_hand(), full_site(NEWER));
    check(&first.app, Games);
    first.app.sd.remove_file(GAMES_INDEX_FILE).unwrap();
    let next = crate::tests::restarted(&first, Vec::new());
    let download = Claim::take(&next.app.homebrew, Own).unwrap();
    next.app.tick_homebrew(false, Instant::now());
    assert_eq!(ends(&next.app), [const { None }; 3]);
    drop(download);
    next.app.tick_homebrew(false, Instant::now());
    assert_eq!(ends(&next.app)[2], Some(JobEnd::Done));
}
