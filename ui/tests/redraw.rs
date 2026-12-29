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
    Bottom, BottomScreen, Flowing, Home, HomeControls, JobDetail, JobLine, List, PinClock, Prompt, Serve, ShotScreen,
    StatusMarks, StoreCheck, TitleLine, Top, TopScreen,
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
fn every_part_of_the_server_draws_alone() {
    let shown = sample_top("home");
    let changes: [fn(&mut Home); 9] = [
        |home| home.facts[4].value = "1:02:14".into(),
        |home| home.facts.clear(),
        |home| (home.serve, home.note, home.pin) = (Serve::Off, "Stopped".into(), None),
        |home| home.nand_pin = Some("975310".into()),
        |home| home.nand_clock = Some(PinClock { left: 4, period: 30 }),
        |home| (home.nand_pin, home.nand_clock) = (Some("--".into()), None),
        |home| home.devices[0].received = "2.0 GB".into(),
        |home| home.speed.history.push(1 << 20),
        |home| home.values[0].fact.value = "4:11".into(),
    ];
    for (at, change) in changes.into_iter().enumerate() {
        assert!(top_in_parts(&shown, &with_home(&shown, change)), "change {at}");
    }
}

#[test]
fn every_state_of_the_server_draws_in_parts_over_any_other() {
    let names = ["home", "home-widest", "home-off", "home-offline", "home-nand-off", "home-pin-off", "home-both-off"];
    let names = names.into_iter().chain(["home-no-device", "home-five", "home-sign-in", "home-installing"]);
    let names: Vec<&str> = names.collect();
    for (from, to) in names.iter().zip(names.iter().cycle().skip(1)) {
        assert!(top_in_parts(&sample_top(from), &sample_top(to)), "{from} to {to}");
    }
}

#[test]
fn the_status_bar_and_hints_draw_alone() {
    let shown = sample_top("home");
    let mut next = with_home(&shown, |home| home.facts[4].value = "1:03:00".into());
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

#[expect(clippy::panic, reason = "test helper fails the test")]
fn with_tab(screen: &BottomScreen, change: impl FnOnce(&mut HomeControls)) -> BottomScreen {
    let mut next = screen.clone();
    let Bottom::Home(tab) = &mut next.body else { panic!("not the first tab") };
    change(tab);
    next
}

/// The open job of `tab`.
fn open(tab: &mut HomeControls) -> &mut JobDetail {
    let mut lines = tab.jobs.lines.iter_mut();
    lines.find_map(|line| if let JobLine::Open(job) = line { Some(&mut **job) } else { None }).expect("an open job")
}

#[test]
fn a_running_job_and_the_buttons_draw_alone() {
    for name in ["home-installing", "home-scan", "home-figures", "home-long"] {
        let shown = sample(name);
        let changes: [fn(&mut HomeControls); 6] = [
            |tab| open(tab).done += 1,
            |tab| (open(tab).elapsed, open(tab).left, open(tab).row.note) = (77, None, "42%".into()),
            |tab| open(tab).row.name.push_str(" II"),
            |tab| tab.summary = "0:01 left in all".into(),
            |tab| tab.is_serving = false,
            |tab| (tab.when_done.value, tab.when_done.is_set) = ("Exit".into(), true),
        ];
        for (at, change) in changes.into_iter().enumerate() {
            let next = with_tab(&shown, change);
            assert!(bottom_in_parts(&shown, &next), "{name}: change {at}");
            let flowing = BottomScreen { flow: Some(Flowing::jobs(13)), ..next };
            assert!(bottom_in_parts(&shown, &flowing), "{name}: change {at} on a beat");
        }
    }
}

#[test]
fn a_list_that_moved_grew_or_emptied_draws_in_parts() {
    let names = [
        "home-installing",
        "home-sliding",
        "home-waiting",
        "home-failed",
        "home-kinds",
        "home-kinds-end",
        "home-empty",
    ];
    for (from, to) in names.iter().zip(names.iter().cycle().skip(1)) {
        assert!(bottom_in_parts(&sample(from), &sample(to)), "{from} to {to}");
    }
}

#[test]
fn values_over_the_first_tab_draw_whole() {
    let listing = sample("when-done-list");
    assert!(!bottom_in_parts(&listing, &with_tab(&listing, |tab| tab.summary = "0:01 left in all".into())));
}

#[test]
fn activity_motion_steps_draw_in_parts_and_match_full_draw() {
    let base = sample("home-sliding");
    let settled = with_tab(&base, |tab| {
        if let Some(JobLine::Job(row)) = tab.jobs.lines.get_mut(3) {
            row.slide_x = 0;
        }
        tab.jobs.motion = ui::model::JobMotion::default();
    });
    let mid_left = with_tab(&settled, |tab| {
        if let Some(JobLine::Job(row)) = tab.jobs.lines.get_mut(3) {
            row.slide_x = -36;
        }
    });
    let exiting = with_tab(&base, |tab| {
        tab.jobs.motion.upper_shown = 14;
        tab.jobs.motion.done_push = -4;
        tab.jobs.motion.is_exiting = true;
    });
    let resized = with_tab(&base, |tab| {
        tab.jobs.motion.upper_shown = tab.jobs.motion.upper_full + 14;
        tab.jobs.motion.upper_slides_from_top = false;
        tab.jobs.motion.done_push = 0;
    });
    for (from, to) in [
        (&base, &exiting),
        (&exiting, &settled),
        (&settled, &mid_left),
        (&mid_left, &settled),
        (&base, &resized),
        (&resized, &settled),
    ] {
        assert!(bottom_in_parts(from, to));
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
