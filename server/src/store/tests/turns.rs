//! Runs in the queue: order, questions, cancels and progress.

use std::sync::atomic::AtomicBool;

use super::*;
use crate::archive::members::tests::zip;
use crate::state::{JobEnd, Kind, StepKind};

/// A question that passes steps over on a No.
fn prompt<'a>(count: &'a [&'a str; 6]) -> Line<'a> {
    ("promptMessage", count)
}

const FIRST: Line<'static> = ("mkdir", &["directory", "/first"]);
const SECOND: Line<'static> = ("mkdir", &["directory", "/second"]);
const THIRD: Line<'static> = ("mkdir", &["directory", "/third"]);

fn store_ask(text: &str) -> Ask {
    Ask::Store { text: text.into(), name: Some("n3ds".into()) }
}

#[test]
fn several_apps_queue_and_run_in_order() {
    let rig = rig("queue");
    let hold = rig.installer.hold().unwrap();
    let first = rig.start(order("One", "a", &[FIRST]));
    let second = rig.start(order("Two", "b", &[SECOND]));
    let waiting = Look { phase: Phase::Waiting, step: 0, steps: 1, done: 0, total: 0 };
    assert_eq!((first.look(), second.look()), (waiting.clone(), waiting));
    let names: Vec<String> = rig.store.runs().iter().map(|run| format!("{} {}", run.app, run.script)).collect();
    assert_eq!(names, ["One a", "Two b"]);
    assert!(rig.state.transfers().iter().all(|row| row.job().kind == Kind::Queued));
    drop(hold);
    assert_eq!((rig.end(&first), rig.end(&second)), (Ok(()), Ok(())));
    let ended: Vec<String> = rig.state.finished_installs().iter().map(|row| row.name.clone()).collect();
    assert_eq!(ended, ["One", "Two"]);
    // The next order drops the ended ones.
    let third = rig.start(order("Three", "c", &[THIRD]));
    assert_eq!(rig.store.runs().len(), 1);
    rig.end(&third).unwrap();
}

#[test]
fn a_file_that_came_while_the_run_waited_is_asked_about() {
    let rig = rig("queue-late-file");
    rig.serve("/a", b"list");
    let hold = rig.installer.hold().unwrap();
    let to: Line<'_> = ("downloadFile", &["file", "https://example.com/a", "output", "/roms/list.txt"]);
    let follow = rig.start(order("One", "a", &[to]));
    rig.put("roms/list.txt", "mine");
    drop(hold);
    let Ask::Theirs(asked) = answer(&follow, false) else { panic!("another question") };
    assert_eq!((asked.count, asked.first[0].path.as_str(), &asked.first[0].holder), (1, "/roms/list.txt", &None));
    assert_eq!((rig.end(&follow), rig.card()), (Err(Fault::cancelled()), vec!["roms/list.txt=mine".into()]));
}

#[test]
fn an_added_stores_order_comes_only_through_the_list_of_stores() {
    let rig = rig("order-origin");
    let added = Order { origin: Origin::Added("1".into()), ..order("One", "a", &[FIRST]) };
    assert_eq!(rig.store.install(added, None).err(), Some(Failure::FileChanged.into()));
    assert!(rig.store.runs().is_empty());
    rig.end(&rig.store.install(order("One", "a", &[FIRST]), None).unwrap()).unwrap();
}

#[test]
fn a_run_cancelled_while_it_waits_does_nothing() {
    let rig = rig("cancel-queued");
    let hold = rig.installer.hold().unwrap();
    let by_handle = rig.start(order("One", "a", &[FIRST]));
    let by_row = rig.start(order("Two", "b", &[SECOND]));
    let kept = rig.start(order("Three", "c", &[THIRD]));
    by_handle.cancel();
    rig.state.transfers()[1].cancel();
    drop(hold);
    assert_eq!((rig.end(&by_handle), rig.end(&by_row)), (Err(Fault::cancelled()), Err(Fault::cancelled())));
    assert_eq!((rig.end(&kept), rig.card()), (Ok(()), vec!["third/".into()]));
    // A cancel after the end changes nothing.
    kept.cancel();
    assert_eq!(kept.look().phase, Phase::Ended(Ok(())));
}

#[test]
fn a_cancel_on_one_of_two_rows_of_a_name_stops_that_order_alone() {
    let rig = rig("own-row");
    let hold = rig.installer.hold().unwrap();
    let (first, second) = (rig.state.announce("One"), rig.state.announce("One"));
    let rows = rig.state.transfers();
    // The row listed last is queued first.
    let late = rig.store.install(order("One", "b", &[SECOND]), Some(second)).unwrap();
    let early = rig.store.install(order("One", "a", &[FIRST]), Some(first)).unwrap();
    rows[0].cancel();
    drop(hold);
    assert_eq!((rig.end(&early), rig.end(&late)), (Err(Fault::cancelled()), Ok(())));
    assert_eq!(rig.card(), ["second/"]);
}

#[test]
fn a_queue_that_stops_ends_its_runs_as_cancelled() {
    let rig = rig("stop");
    let hold = rig.installer.hold().unwrap();
    let waiting = rig.start(order("One", "a", &[FIRST]));
    rig.installer.stop();
    drop(hold);
    wait("the end", || waiting.is_ended());
    assert_eq!(waiting.look().phase, Phase::Ended(Err(Fault::cancelled())));
    assert_eq!(rig.store.install(order("Two", "b", &[SECOND]), None).err(), Some(Fault::closing()));
}

#[test]
fn a_no_passes_over_steps_or_ends_the_script() {
    let rig = rig("prompt");
    let one = prompt(&["message", "Go on?", "count", "1", "name", "n3ds"]);
    let run = |lines: &[Line<'_>], is_yes: bool| {
        std::fs::remove_dir_all(rig.root.join("first")).ok();
        std::fs::remove_dir_all(rig.root.join("second")).ok();
        let follow = rig.start(order("Sample", "a", lines));
        assert_eq!(answer(&follow, is_yes), store_ask("Go on?"));
        rig.end(&follow).unwrap();
        rig.card()
    };
    assert_eq!(run(&[one, FIRST, SECOND], true), ["first/", "second/"]);
    assert_eq!(run(&[one, FIRST, SECOND], false), ["second/"]);
    let ends = prompt(&["message", "Go on?", "count", "0", "name", "n3ds"]);
    assert_eq!(run(&[ends, FIRST, SECOND], true), ["first/", "second/"]);
    assert_eq!(run(&[ends, FIRST, SECOND], false), [""; 0]);
    let past = prompt(&["message", "Go on?", "count", "9", "name", "n3ds"]);
    assert_eq!(run(&[past, FIRST, SECOND], false), [""; 0]);
}

#[test]
fn a_skip_jumps_over_its_steps() {
    let rig = rig("skip");
    rig.run(&[("skip", &["count", "1"]), FIRST, SECOND, ("skip", &["count", "7"]), THIRD]).unwrap();
    assert_eq!(rig.card(), ["second/"]);
}

#[test]
fn an_answer_meets_only_its_own_question() {
    let rig = rig("answers");
    let ask = prompt(&["message", "Go on?", "count", "0", "name", "n3ds"]);
    let follow = rig.start(order("Sample", "a", &[ask, ask]));
    let first = question(&follow);
    assert!(!follow.answer(first.number + 1, true) && follow.answer(first.number, true));
    assert!(!follow.answer(first.number, true), "a second tap answers nothing");
    wait("the next question", || matches!(follow.look().phase, Phase::Asking(_)));
    let second = question(&follow);
    assert!(second.number != first.number && !follow.answer(first.number, false));
    assert!(follow.answer(second.number, true));
    assert_eq!(rig.end(&follow), Ok(()));
    assert!(!follow.answer(second.number, true));
}

#[test]
fn the_state_tells_of_a_run_that_waits_for_an_answer() {
    let rig = rig("asking");
    let told = || (rig.state.is_asking(), rig.state.is_only_asking());
    assert_eq!(told(), (false, false));
    let ask = prompt(&["message", "Go on?", "count", "0", "name", "n3ds"]);
    let asking = rig.start(order("One", "a", &[ask, FIRST]));
    let number = question(&asking).number;
    let behind = rig.start(order("Two", "b", &[SECOND]));
    assert_eq!(told(), (true, true), "what waits for its turn writes nothing");
    let upload = rig.state.begin(Kind::Upload.into(), 1, Reach::Anywhere);
    assert_eq!(told(), (true, false));
    upload.end(JobEnd::Done);
    assert!(asking.answer(number, true));
    assert_eq!((rig.end(&asking), rig.end(&behind), told()), (Ok(()), Ok(()), (false, false)));
}

#[test]
fn a_question_ends_with_a_cancel_or_a_stop() {
    let ask = prompt(&["message", "Go on?", "count", "0", "name", "n3ds"]);
    let rig = rig("ask-cancel");
    let by_handle = rig.start(order("Sample", "a", &[ask, FIRST]));
    question(&by_handle);
    by_handle.cancel();
    assert_eq!(rig.end(&by_handle), Err(Fault::cancelled()));
    let by_row = rig.start(order("Sample", "a", &[ask, FIRST]));
    question(&by_row);
    rig.state.transfers()[0].cancel();
    assert_eq!(rig.end(&by_row), Err(Fault::cancelled()));
    let stopped = rig.start(order("Sample", "a", &[ask, FIRST]));
    question(&stopped);
    rig.installer.stop();
    wait("the end", || stopped.is_ended());
    assert_eq!((stopped.look().phase, rig.card().len()), (Phase::Ended(Err(Fault::cancelled())), 0));
}

#[test]
fn folders_to_remove_are_asked_about_once() {
    let rig = rig("rmdir");
    for file in ["luma/titles/1/a", "luma/titles/1/b/c", "luma/titles/2/a", "luma/titles/4/a"] {
        rig.put(file, "x");
    }
    let of = |path: &'static str| -> Line<'static> { ("rmdir", Box::leak(Box::new(["directory", path]))) };
    let lines = [of("/luma/titles/1"), of("/luma/titles/3"), of("/luma/titles/2"), of("/luma/titles/1"), FIRST];
    let asked = Ask::Remove(listed(&["/luma/titles/1", "/luma/titles/2"]));
    let follow = rig.start(order("Sample", "a", &lines));
    assert_eq!(answer(&follow, false), asked);
    assert_eq!(rig.end(&follow), Ok(()), "a No goes on with the next step");
    assert_eq!(rig.card().len(), 5);
    let follow = rig.start(order("Sample", "a", &lines));
    assert_eq!(answer(&follow, true), asked);
    assert_eq!(rig.end(&follow), Ok(()));
    assert_eq!(rig.card(), ["first/", "luma/titles/4/a=x"]);
    assert_eq!(rig.undone().concat().len(), 2, "both folders are in the undo space");
    // Nothing there, nothing asked.
    assert_eq!(rig.run(&lines), Ok(()));
    rig.put("file", "x");
    assert_eq!(rig.run(&[of("/file")]), Ok(()));
}

#[test]
fn a_look_tells_the_step_and_its_bytes() {
    let rig = rig("progress");
    let go = Arc::new(AtomicBool::new(false));
    rig.serve("/a", &vec![1; 5000]);
    rig.system.sites.serve(&format!("{SITE}/b"), Site::Paused { bytes: vec![2; 150_000], at: 90_000, go: go.clone() });
    let follow = rig.start(order(
        "Sample",
        "a",
        &[
            ("downloadFile", &["file", "https://example.com/a", "output", "/a"]),
            ("downloadFile", &["file", "https://example.com/b", "output", "/b"]),
            FIRST,
        ],
    ));
    wait("the second download", || follow.look().step == 2 && follow.look().total > 0);
    let look = follow.look();
    assert_eq!((look.step, look.steps, look.total), (2, 3, 150_000), "each step counts its own bytes");
    let row = rig.state.transfers()[0].clone();
    assert!(look.done < 150_000 && row.moved() >= 5000, "the row keeps the bytes of both");
    // Two downloads: the second begins at half.
    assert!(row.step() == Some(StepKind::Download) && row.share() >= Some(50), "{:?}", row.share());
    assert!(row.share() < Some(100) && !row.has_more_steps());
    go.store(true, Ordering::Release);
    rig.end(&follow).unwrap();
    assert_eq!(rig.state.finished_installs()[0].size, 155_000, "the ended row tells of both");
}

#[test]
fn the_row_says_each_step_in_turn_and_waits_without_a_time() {
    let rig = rig("steps");
    rig.serve("/a.zip", &zip(&[("one/a", &[1; 4000]), ("two/b", &[2; 4000])]));
    let ask = prompt(&["message", "Go on?", "count", "0", "name", "n3ds"]);
    let unpack = |fields: &'static [&'static str; 6]| -> Line<'static> { ("extractFile", fields) };
    let follow = rig.start(order(
        "Sample",
        "a",
        &[
            ask,
            ("downloadFile", &["file", "https://example.com/a.zip", "output", "/a.zip"]),
            ask,
            unpack(&["file", "/a.zip", "input", "^one", "output", "/one"]),
            FIRST,
            unpack(&["file", "/a.zip", "input", "^two", "output", "/two"]),
            ask,
        ],
    ));
    let mut told = Vec::new();
    for _ in 0..3 {
        let number = question(&follow).number;
        let row = follow.row().unwrap();
        told.push((row.is_asking(), row.step(), row.share(), row.has_more_steps()));
        assert_eq!((row.step_left().seconds, row.whole_left()), (None, None), "a person decides");
        assert!(follow.answer(number, true));
    }
    let (download, unpacked) = (Some(StepKind::Download), Some(StepKind::Unpack));
    let asked = [(true, download, None, true), (true, download, Some(99), true), (true, unpacked, Some(99), false)];
    assert_eq!(told, asked);
    rig.end(&follow).unwrap();
}

#[test]
fn an_order_that_panics_as_it_is_queued_can_be_given_again() {
    let is_broken = Arc::new(AtomicBool::new(true));
    let broken = is_broken.clone();
    let at = move |op: Op| {
        let is_note = matches!(op, Op::Stat(path) | Op::Open(path) if path == STORE_FILE);
        assert!(!(is_note && broken.swap(false, Ordering::Relaxed)), "the note's reading breaks");
        None
    };
    let rig = rig_at("panics", Box::new(at));
    let install = || rig.store.install(order("One", "a", &[FIRST]), None);
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(install)).is_err());
    assert!(rig.store.runs().iter().all(|run| run.is_ended()) && !is_broken.load(Ordering::Relaxed));
    rig.end(&install().unwrap()).unwrap();
}

#[test]
fn a_run_under_way_is_not_started_twice() {
    let rig = rig("twice");
    let hold = rig.installer.hold().unwrap();
    let first = rig.start(order("One", "a", &[FIRST]));
    let again = rig.store.install(order("One", "a", &[FIRST]), None);
    assert_eq!(again.err(), Some(Failure::AlreadyRunning.into()));
    let other = rig.start(order("One", "b", &[SECOND]));
    assert_eq!((rig.state.transfers().len(), rig.store.runs().len()), (2, 2));
    drop(hold);
    assert_eq!((rig.end(&first), rig.end(&other)), (Ok(()), Ok(())));
    rig.end(&rig.start(order("One", "a", &[THIRD]))).unwrap();
}
