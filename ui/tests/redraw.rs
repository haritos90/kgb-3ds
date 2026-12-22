//! Parts drawn alone match a full draw.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failure here stops the run")]

#[path = "redraw/playing.rs"]
mod playing;
mod support;

use std::sync::Arc;

use support::*;
use ui::Canvas;
use ui::model::controls::screenshot;
use ui::model::{
    Bottom, BottomScreen, Flowing, Home, JobDetail, JobLine, List, PinClock, Prompt, Serve, ShotScreen, StatusMarks,
    StoreCheck, TitleLine, Tone, Top, TopScreen,
};
use ui::palette::{Theme, ThemePalette};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_top, redraw_bottom, redraw_top};

const THEMES: [Theme; Theme::ALL.len()] = Theme::ALL;

/// Whether `next` drew in parts, checked against a full draw.
#[track_caller]
fn top_in_parts(shown: &TopScreen, next: &TopScreen) -> bool {
    let mut is_partial = Vec::new();
    for theme in THEMES {
        let mut canvas = Canvas::new(TOP.0, TOP.1);
        canvas.set_palette(theme.palette());
        draw_top(&mut canvas, shown);
        is_partial.push(redraw_top(&mut canvas, shown, next));
        if is_partial[0] {
            let mut full = Canvas::new(TOP.0, TOP.1);
            full.set_palette(theme.palette());
            draw_top(&mut full, next);
            assert!(canvas.pixels() == full.pixels(), "{theme:?}: parts differ from a full draw");
        }
    }
    assert!(is_partial.iter().all(|partial| *partial == is_partial[0]));
    is_partial[0]
}

/// Whether `next` drew in parts, checked against a full draw.
#[track_caller]
fn bottom_in_parts(shown: &BottomScreen, next: &BottomScreen) -> bool {
    let mut is_partial = Vec::new();
    for theme in THEMES {
        let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
        canvas.set_palette(theme.palette());
        draw_bottom(&mut canvas, shown);
        is_partial.push(redraw_bottom(&mut canvas, shown, next));
        if is_partial[0] {
            let mut full = Canvas::new(BOTTOM.0, BOTTOM.1);
            full.set_palette(theme.palette());
            draw_bottom(&mut full, next);
            assert!(canvas.pixels() == full.pixels(), "{theme:?}: parts differ from a full draw");
        }
    }
    assert!(is_partial.iter().all(|partial| *partial == is_partial[0]));
    is_partial[0]
}

#[expect(clippy::panic, reason = "test helper fails the test")]
fn with_home(screen: &TopScreen, change: impl FnOnce(&mut Home)) -> TopScreen {
    let mut next = screen.clone();
    let Top::Home(home) = &mut next.body else { panic!("not Home") };
    change(home);
    next
}

#[test]
fn home_facts_log_and_server_card_draw_alone() {
    let shown = sample_top("home");
    let tick = |home: &mut Home| home.facts[0].value = "1:02:14".into();
    assert!(top_in_parts(&shown, &with_home(&shown, tick)));
    let received = |home: &mut Home| home.facts[2].value = "1023.9 MB".into();
    assert!(top_in_parts(&shown, &with_home(&shown, received)));
    assert!(top_in_parts(&shown, &with_home(&shown, |home| home.facts.clear())));
    let logged = |home: &mut Home| home.log = home.log.iter().chain(&home.log[..1]).cloned().collect();
    assert!(top_in_parts(&shown, &with_home(&shown, logged)));
    let stopped = |home: &mut Home| (home.serve, home.note, home.pin) = (Serve::Off, "Stopped".into(), None);
    assert!(top_in_parts(&shown, &with_home(&shown, stopped)));
    for (from, to) in [("home", "home-widest"), ("home-widest", "home"), ("home", "home-types"), ("home", "home-off")] {
        assert!(top_in_parts(&sample_top(from), &sample_top(to)), "{from} to {to}");
    }
}

#[test]
fn home_nand_pin_draws_in_parts_and_layout_switch_draws_whole() {
    let both = sample_top("home-both-pins");
    let rotated = with_home(&both, |home| home.nand_pin = Some("975310".into()));
    assert!(top_in_parts(&both, &rotated));
    let ending = |home: &mut Home| home.nand_clock = Some(PinClock { left: 4, period: 30 });
    assert!(top_in_parts(&both, &with_home(&both, ending)));
    let none_yet = |home: &mut Home| (home.nand_pin, home.nand_clock) = (Some("--".into()), None);
    assert!(top_in_parts(&both, &with_home(&both, none_yet)));
    let page_off = with_home(&both, |home| (home.pin, home.clock) = (None, None));
    assert!(top_in_parts(&both, &page_off));
    let tick = with_home(&both, |home| home.facts[0].value = "1:02:14".into());
    assert!(top_in_parts(&both, &tick));
    let logged = with_home(&both, |home| home.log = home.log.iter().chain(&home.log[..1]).cloned().collect());
    assert!(top_in_parts(&both, &logged));
    let plain = sample_top("home");
    assert!(!top_in_parts(&plain, &both));
    assert!(!top_in_parts(&both, &plain));
}

#[test]
fn the_status_bar_and_hints_draw_alone() {
    let shown = sample_top("home");
    let mut next = with_home(&shown, |home| home.facts[0].value = "1:03:00".into());
    next.status.clock = "14:06".into();
    assert!(top_in_parts(&shown, &next));
    for name in ["settings", "system", "log", "debug", "titles-list", "browse"] {
        let shown = sample_top(name);
        let mut next = shown.clone();
        (next.status.clock, next.status.battery, next.status.is_charging) = ("23:59".into(), Some(9), true);
        (next.status.wifi, next.status.has_nand_access) = (1, true);
        assert!(top_in_parts(&shown, &next), "{name}");
        let no_tabs =
            TopScreen { has_tabs: false, screenshot: Some(screenshot::X_Y), hints: Vec::new(), ..shown.clone() };
        assert!(top_in_parts(&shown, &no_tabs), "{name}");
    }
}

#[test]
fn a_picture_stays_while_the_bar_changes() {
    let shown = sample_top("picture");
    let mut next = shown.clone();
    next.status.clock = "23:59".into();
    let mut canvas = top(&shown);
    let before = canvas.pixels().to_vec();
    assert!(redraw_top(&mut canvas, &shown, &next));
    assert!(canvas.pixels() == before.as_slice(), "the picture was drawn again");
    assert!(!top_in_parts(&shown, &sample_top("home")));
}

#[test]
fn a_picture_of_both_screens_draws_again_only_when_it_changes() {
    let (top, bottom) = (sample_top("picture-screens"), sample("picture-screens"));
    let mut later = top.clone();
    later.status.clock = "23:59".into();
    assert!(top_in_parts(&top, &later));
    assert!(bottom_in_parts(&bottom, &bottom.clone()));
    let Bottom::Shot(shot) = &bottom.body else { panic!("not a picture's bottom screen") };
    let other: Arc<[u16]> = shot.rows.iter().rev().copied().collect();
    let next = BottomScreen { body: Bottom::Shot(ShotScreen { rows: other }), ..bottom.clone() };
    for (from, to) in [(&bottom, &next), (&bottom, &sample("picture-screens-fitted"))] {
        assert!(!bottom_in_parts(from, to) && !bottom_in_parts(to, from));
    }
    assert!(!top_in_parts(&top, &sample_top("picture-screens-fitted")));
}

#[test]
fn other_changes_draw_the_top_screen_whole() {
    for (from, to) in [("home", "settings"), ("settings", "debug"), ("log", "log-empty")] {
        assert!(!top_in_parts(&sample_top(from), &sample_top(to)), "{from} to {to}");
    }
}

#[test]
fn the_devices_table_draws_alone() {
    let names = ["home", "home-names", "home-names-long", "home-router", "home-one", "home-three", "home-five"];
    for (from, to) in names.iter().zip(names.iter().cycle().skip(1)) {
        assert!(bottom_in_parts(&sample(from), &sample(to)), "{from} to {to}");
    }
    let shown = sample("home-three");
    let with = |change: fn(&mut ui::model::HomeControls)| {
        let mut next = shown.clone();
        let Bottom::Home(home) = &mut next.body else { panic!("not Home") };
        change(home);
        next
    };
    assert!(bottom_in_parts(&shown, &with(|home| home.devices[0].received = "2.0 GB".into())));
    assert!(bottom_in_parts(&shown, &with(|home| home.devices[1].is_active = false)));
    assert!(!bottom_in_parts(&shown, &with(|home| home.detail = "Port 8080".into())));
}

#[test]
fn a_new_tone_of_the_detail_line_draws_the_card_whole() {
    let shown = sample("home");
    let mut next = shown.clone();
    let Bottom::Home(home) = &mut next.body else { panic!("not Home") };
    home.detail_tone = Tone::Warn;
    assert!(!bottom_in_parts(&shown, &next));
}

#[expect(clippy::panic, reason = "test helper fails the test")]
fn with_job(screen: &BottomScreen, change: impl FnOnce(&mut JobDetail)) -> BottomScreen {
    let mut next = screen.clone();
    let Bottom::JobPanel(panel) = &mut next.body else { panic!("not a job panel") };
    change(panel.item.as_mut().expect("a job"));
    next
}

#[test]
fn a_running_job_draws_its_card_and_graph_alone() {
    let progress = |job: &mut JobDetail| {
        (job.done, job.rate, job.elapsed, job.left) =
            (job.done + job.total / 7, job.rate / 2 + 1, job.elapsed + 1, None);
        job.history.push(job.peak / 3);
    };
    for name in ["jobs-panel", "jobs-panel-scan", "jobs-panel-check", "jobs-panel-uninstall", "jobs-panel-install-long"]
    {
        let shown = sample(name);
        let next = with_job(&shown, progress);
        assert!(bottom_in_parts(&shown, &next), "{name}");
        let flowing = BottomScreen { flow: Some(Flowing::jobs(3)), ..with_job(&next, progress) };
        assert!(bottom_in_parts(&shown, &flowing), "{name}");
        assert!(bottom_in_parts(&shown, &with_job(&shown, |job| job.done += 1)), "{name}");
        let renamed = with_job(&shown, |job| job.name.push_str(" II"));
        assert!(!bottom_in_parts(&shown, &renamed), "{name}");
    }
    let listing = sample("activity-when-done-list");
    assert!(!bottom_in_parts(&listing, &with_job(&listing, progress)));
}

#[test]
fn the_activity_list_draws_its_strip_and_rows_alone() {
    let names = ["jobs-list-checks", "jobs-list-uninstall", "activity-when-done-set"];
    for (from, to) in names.iter().zip(names.iter().cycle().skip(1)) {
        assert!(top_in_parts(&sample_top(from), &sample_top(to)), "{from} to {to}");
    }
    let shown = sample_top("jobs-list-checks");
    let mut next = shown.clone();
    let Top::Jobs(jobs) = &mut next.body else { panic!("not Activity") };
    jobs.summary = "9.9 MB/s in all".into();
    let [JobLine::Job(scan), JobLine::Job(check)] = &mut jobs.rows.rows[1..3] else { panic!("two running rows") };
    scan.done += 1;
    check.note = "100% · 0:01".into();
    assert!(top_in_parts(&shown, &next));
    // One list: finished rows and none redraw in parts too.
    for name in ["jobs-list-checks-done", "jobs-list-empty", "activity-all"] {
        assert!(top_in_parts(&shown, &sample_top(name)), "{name}");
    }
}

/// The list moved its cursor `by` rows, the window kept.
fn stepped<T>(list: &mut List<T>, by: usize) {
    list.cursor = list.cursor.map(|at| at + by);
}

#[test]
fn a_cursor_step_draws_rows_alone_in_every_top_list() {
    let files = sample_top("browse");
    let mut next = files.clone();
    let Top::Files(file_list) = &mut next.body else { panic!("not Files") };
    stepped(&mut file_list.rows, 1);
    assert!(top_in_parts(&files, &next));
    let titles = sample_top("titles-list");
    let mut next = titles.clone();
    let Top::Titles(title_list) = &mut next.body else { panic!("not Titles") };
    let at = title_list.rows.cursor.unwrap();
    let to =
        (at + 1..title_list.rows.rows.len()).find(|i| matches!(title_list.rows.rows[*i], TitleLine::Title(_))).unwrap();
    stepped(&mut title_list.rows, to - at);
    assert!(top_in_parts(&titles, &next));
    for name in ["store-list", "store-games-list", "store-games-later"] {
        let store = sample_top(name);
        let mut next = store.clone();
        let Top::Store(store_list) = &mut next.body else { panic!("not the Store") };
        stepped(&mut store_list.rows, 1);
        assert!(top_in_parts(&store, &next), "{name}");
        // A new check changes the strip's note: drawn whole.
        let Top::Store(store_list) = &mut next.body else { panic!("not the Store") };
        store_list.check = StoreCheck::Failed;
        assert!(!top_in_parts(&store, &next), "{name}");
    }
    let tickets = sample_top("titles-tickets-many");
    let mut next = tickets.clone();
    let Top::Tickets(ticket_list) = &mut next.body else { panic!("not Tickets") };
    stepped(&mut ticket_list.rows, 1);
    assert!(top_in_parts(&tickets, &next));
    // A first mark turns every row's band: drawn whole.
    let mut plain = files.clone();
    let Top::Files(file_list) = &mut plain.body else { panic!("not Files") };
    file_list.rows.rows.iter_mut().for_each(|entry| entry.is_marked = false);
    let mut marked = plain.clone();
    let Top::Files(file_list) = &mut marked.body else { panic!("not Files") };
    file_list.rows.rows[0].is_marked = true;
    assert!(!top_in_parts(&plain, &marked));
}

#[test]
fn a_system_card_draws_alone() {
    let shown = sample_top("system");
    let mut next = shown.clone();
    let Top::System(panels) = &mut next.body else { panic!("not System") };
    panels[0].rows[4].value = "1:02:15".into();
    assert!(top_in_parts(&shown, &next));
}

#[test]
fn under_a_prompt_the_page_waits_and_the_card_draws_alone() {
    let shown = sample("browse-ask-extract");
    let page = BottomScreen { flow: Some(Flowing::jobs(3)), ..shown.clone() };
    let mut canvas = bottom(&shown);
    let before = canvas.written();
    assert!(redraw_bottom(&mut canvas, &shown, &page));
    assert_eq!(canvas.written(), before);
    let prompt = shown.prompt.as_deref().unwrap();
    let moved = BottomScreen {
        prompt: Some(Arc::new(Prompt { cursor: prompt.cursor + 1, ..prompt.clone() })),
        ..shown.clone()
    };
    assert!(bottom_in_parts(&shown, &moved));
}

#[test]
fn status_marks_draw_alone_and_match_a_full_draw() {
    let mut base = sample_top("home");
    base.status.marks = Some(StatusMarks::from_percents(Some(42), Some(63)));
    let steps = [
        StatusMarks::from_percents(Some(69), Some(63)),
        StatusMarks::from_percents(Some(70), Some(63)),
        StatusMarks::from_percents(Some(70), Some(89)),
        StatusMarks::from_percents(Some(70), Some(90)),
        StatusMarks::from_percents(Some(95), Some(15)),
        StatusMarks::from_percents(None, Some(15)),
        StatusMarks::from_percents(None, None),
    ];
    let mut shown = base;
    let mut canvas = top(&shown);
    let body_snapshot = top(&shown);
    for marks in steps {
        let mut next = shown.clone();
        next.status.marks = Some(marks);
        assert!(top_in_parts(&shown, &next), "{marks:?}");
        let before = canvas.written();
        assert!(redraw_top(&mut canvas, &shown, &next));
        assert!(canvas.written() - before < (TOP.0 * TOP.1) as u64 / 4);
        assert_same(&body_snapshot, &canvas, (0, 18, TOP.0, TOP.1 - 18));
        shown = next;
    }
    // Same mark bucket writes zero pixels on redraw.
    let same = shown.clone();
    let before = canvas.written();
    assert!(redraw_top(&mut canvas, &shown, &same));
    assert_eq!(canvas.written(), before);
}

#[test]
fn unchanged_mark_buckets_do_not_dirty_the_status_model() {
    let mut first = sample_top("home");
    first.status.marks = Some(StatusMarks::from_percents(Some(41), Some(62)));
    let mut same = first.clone();
    same.status.marks = Some(StatusMarks::from_percents(Some(49), Some(68)));
    assert_eq!(first.status, same.status);
    let mut warned = first.clone();
    warned.status.marks = Some(StatusMarks::from_percents(Some(69), Some(62)));
    let mut crossed = first.clone();
    crossed.status.marks = Some(StatusMarks::from_percents(Some(70), Some(62)));
    assert_ne!(warned.status, crossed.status);
}

#[test]
fn enabling_and_disabling_marks_draw_once_and_restore_the_date() {
    let off = sample_top("home");
    let mut on = off.clone();
    on.status.marks = Some(StatusMarks::from_percents(Some(42), Some(63)));
    assert!(top_in_parts(&off, &on));
    assert!(top_in_parts(&on, &off));
}

#[test]
fn file_list_busy_and_row_enrichment_redraw_in_parts_across_all_themes() {
    let base = sample_top("music-list");
    let mut busy = base.clone();
    let Top::Files(list) = &mut busy.body else { panic!("not Files") };
    list.is_busy = true;
    list.rows.rows[0].meta = "…".into();
    list.rows.rows[1].meta = "…".into();

    let mut batch = busy.clone();
    let Top::Files(list) = &mut batch.body else { panic!("not Files") };
    list.rows.rows[0].meta = "42… songs".into();
    list.rows.rows[1].meta = "3:42".into();
    list.summary = "42 songs".into();

    let mut done = batch.clone();
    let Top::Files(list) = &mut done.body else { panic!("not Files") };
    list.is_busy = false;
    list.rows.rows[0].meta = "821 songs".into();
    list.summary = "821 songs".into();

    assert!(top_in_parts(&base, &busy));
    assert!(top_in_parts(&busy, &batch));
    assert!(top_in_parts(&batch, &done));
}

#[test]
fn empty_file_list_busy_transition_forces_full_redraw() {
    let mut busy = sample_top("music-artists");
    let Top::Files(list) = &mut busy.body else { panic!("not Files") };
    list.rows.rows.clear();
    list.rows.cursor = None;
    list.rows.total = 0;
    list.is_busy = true;
    list.summary = "Reading…".into();

    let mut idle = busy.clone();
    let Top::Files(list) = &mut idle.body else { panic!("not Files") };
    list.is_busy = false;
    list.summary = "0 artists".into();

    assert!(!top_in_parts(&busy, &idle), "empty Loading to Folder needs full redraw");
    assert!(!top_in_parts(&idle, &busy), "empty Folder to Loading needs full redraw");
    for theme in THEMES {
        let mut canvas = Canvas::new(TOP.0, TOP.1);
        canvas.set_palette(theme.palette());
        draw_top(&mut canvas, &busy);
        assert!(!redraw_top(&mut canvas, &busy, &idle));
        draw_top(&mut canvas, &idle);
        let mut full = Canvas::new(TOP.0, TOP.1);
        full.set_palette(theme.palette());
        draw_top(&mut full, &idle);
        assert!(canvas.pixels() == full.pixels(), "{theme:?}: empty busy redraw mismatch");
    }
}
