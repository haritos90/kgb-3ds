//! What the jobs say of added stores, and touch alone.

use ui::model::{JobLine, Tab};

use super::placing::{placed, question};
use super::*;

/// The latest job's line, note, and words once open.
fn latest(bench: &mut Bench) -> (String, Vec<String>) {
    bench.tap(Touch::Tab(Tab::Home));
    bench.press(Key::Down);
    let Bottom::Home(home) = bench.screens().1.body else { panic!("not the first tab") };
    bench.tap(Touch::Tab(Tab::Store));
    let open =
        home.jobs.lines.into_iter().find_map(|line| if let JobLine::Open(job) = line { Some(job) } else { None });
    let job = open.expect("the job, open");
    let told = [job.row.note].into_iter().chain(job.words.into_iter().map(|line| line.text));
    (format!("{}{} {}", job.row.folder, job.row.name, job.row.version), told.collect())
}

#[test]
fn the_list_of_jobs_names_adds_checks_and_installs() {
    let mut bench = stocked("added-listed");
    serve(&bench, LINK, "<html>");
    add(&mut bench, &format!("{LINK}?key=hidden"));
    add(&mut bench, LINK);
    let why = ["Fail", "Not a store file", "Check the link"].map(String::from);
    assert_eq!(latest(&mut bench), ("apps.example.com/shelf.unistore ".into(), why.to_vec()));
    serve(&bench, LINK, shelf(SHELF, 1, &[sold("Moth Radio")]));
    serve(&bench, &format!("{FILES}/moth-radio.3dsx"), "Moth Radio");
    option(&mut bench, "Check now");
    settle(&mut bench);
    settle(&mut bench);
    let (name, told) = latest(&mut bench);
    // A file fetched ends with its size, and nothing more.
    assert!(name == "apps.example.com/shelf.unistore " && told.len() == 1 && told[0].ends_with(" B"), "{told:?}");
    run(&mut bench, "Install");
    finish(&mut bench);
    assert_eq!(latest(&mut bench).0, "Installed Moth Radio 1.0.0");
    serve(&bench, LINK, "<html>");
    option(&mut bench, "Check now");
    settle(&mut bench);
    assert_eq!(latest(&mut bench), (format!("{SHELF} "), why.to_vec()));
    let locale = Language::DEFAULT.locale();
    let text = |fresh: server::state::LogSince<'_>| fresh.lines.map(|line| line.text(locale)).collect::<Vec<_>>();
    let log = bench.app.state.with_log_since(0, text);
    assert!(!log.iter().any(|line| line.contains("hidden")), "{log:?}");
}

/// Taps the open menu's row `label`, scrolled to.
fn tap_row(bench: &mut Bench, label: &str) {
    if !pairs(&menu(bench)).iter().any(|(name, _)| *name == label) {
        bench.tap(Touch::Scroll(i32::MAX));
    }
    let menu = menu(bench);
    let at = menu.rows.rows.iter().position(|row| row.name == label).expect(label);
    bench.tap(Touch::Row(at));
}

/// Waits for a question, then taps its button `key`.
fn tap_answer(bench: &mut Bench, key: Key) {
    prompt(bench);
    std::thread::sleep(crate::period::CONFIRM_GUARD);
    bench.tap(Touch::Key(key));
}

#[test]
fn touch_alone_adds_a_store_uses_it_and_removes_it() {
    let mut bench = placed("added-touch", &[], &[]);
    serve(&bench, LINK, shelf(SHELF, 1, &[sold("Moth Radio")]));
    serve(&bench, &format!("{FILES}/moth-radio.3dsx"), "Moth Radio");
    bench.tap(Touch::Key(Key::Y));
    bench.tap(Touch::Row(0));
    tap_row(&mut bench, "Add a store");
    tap_answer(&mut bench, Key::Y);
    bench.nav.typed(&bench.app, Some(LINK.into()));
    tap_answer(&mut bench, Key::Y);
    settle(&mut bench);
    assert_eq!(stands(&mut bench), [("Moth Radio".into(), Standing::Absent)]);
    bench.tap(Touch::Key(Key::A));
    tap_row(&mut bench, "Install");
    question(&mut bench);
    tap_answer(&mut bench, Key::Y);
    finish(&mut bench);
    bench.tap(Touch::Filter(1));
    assert_eq!(stands(&mut bench), [("Moth Radio".into(), Standing::Installed)]);
    bench.tap(Touch::Filter(2));
    assert!(rows(&mut bench).is_empty(), "no update");
    bench.tap(Touch::Filter(0));
    assert_eq!(rows(&mut bench).len(), 1);
    for (label, title) in [("Remove", "Remove?"), ("Remove this store", "Remove this store?")] {
        bench.tap(Touch::Key(Key::A));
        tap_row(&mut bench, label);
        assert_eq!(prompt(&mut bench).title, title);
        tap_answer(&mut bench, Key::Y);
        finish(&mut bench);
    }
    settle(&mut bench);
    assert!(bench.app.stores.list().is_empty() && matches!(bench.screens().0.body, Top::Store(_)));
}
