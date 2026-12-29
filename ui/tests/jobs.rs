//! The first tab's jobs and the buttons round them.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::canvas::record;
use ui::model::*;
use ui::screens::{BOTTOM, JOB_HEADING_HEIGHT, JOB_ROW_HEIGHT, JOBS_WINDOW, Point, Press, draw_bottom};

/// The list, between the two rows of buttons.
const LIST: Area = (8, 34, 300, 131);
/// A column of the open row, left of its label.
const FACE_X: i32 = 13;
/// Lines through the server's buttons, and the job's.
const SERVER_Y: i32 = 15;
const JOB_Y: i32 = 180;
/// The job's row, right of When done.
const SUMMARY: Area = (166, 168, 154, 22);
/// Where the server's buttons end.
const RIGHT: i32 = 312;

#[expect(clippy::panic, reason = "test helper fails the test")]
fn jobs(screen: &BottomScreen) -> &JobList {
    let Bottom::Home(tab) = &screen.body else { panic!("not the first tab") };
    &tab.jobs
}

/// Every sample of the first tab with nothing over it.
fn tabs() -> Vec<(&'static str, BottomScreen)> {
    let is_bare = |screen: &BottomScreen| {
        screen.prompt.is_none() && matches!(&screen.body, Bottom::Home(tab) if tab.picker.is_none())
    };
    samples::bottoms().into_iter().filter(|(_, screen)| is_bare(screen)).collect()
}

/// Each line, and the pixel rows it covers.
fn placed(list: &JobList) -> Vec<(std::ops::Range<i32>, &JobLine)> {
    let mut y = LIST.1 - list.shift;
    let area = |line| {
        let top = y;
        y += JobLine::height(line);
        (top.max(LIST.1)..y.min(LIST.1 + LIST.3), line)
    };
    list.lines.iter().map(area).collect()
}

/// The texts a screen draws, in order.
fn texts(screen: &BottomScreen) -> Vec<String> {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    record::start();
    draw_bottom(&mut canvas, screen);
    record::finish_with_texts().1.into_iter().map(|drawn| drawn.text).collect()
}

#[test]
fn headings_name_their_section_and_count_its_jobs() {
    let drawn = texts(&sample("home-installing"));
    // A heading writes its count, then its name.
    for pair in [["1 item", "Active"], ["1 item", "Queued"], ["2 items", "Done"]] {
        assert!(drawn.windows(2).any(|two| two == pair), "{pair:?} in {drawn:?}");
    }
    let drawn = texts(&sample("home"));
    assert!(!drawn.contains(&"Active".into()) && !drawn.contains(&"Queued".into()), "{drawn:?}");
}

#[test]
fn the_open_job_alone_stands_on_the_selected_face() {
    let mut seen = 0;
    for (name, screen) in tabs().into_iter().filter(|(_, screen)| screen.held.is_none()) {
        if jobs(&screen).motion.is_active() {
            continue;
        }
        let canvas = bottom(&screen);
        let lit: Vec<i32> =
            (LIST.1..LIST.1 + LIST.3).filter(|y| canvas.pixel(FACE_X, *y) == packed(SELECTED)).collect();
        let open = placed(jobs(&screen)).into_iter().find(|(_, line)| matches!(line, JobLine::Open(_)));
        let Some((rows, _)) = open else {
            assert!(lit.is_empty(), "{name}: a face with no job open");
            continue;
        };
        assert_eq!(lit, rows.collect::<Vec<_>>(), "{name}");
        seen += 1;
    }
    assert!(seen >= 15, "{seen} samples with an open job");
}

#[test]
fn every_row_answers_with_its_own_job_and_a_heading_with_nothing() {
    for (name, screen) in tabs() {
        if jobs(&screen).motion.is_active() {
            continue;
        }
        for (rows, line) in placed(jobs(&screen)) {
            let wanted = line.job().map(|job| Touch::Row(job.id));
            for y in rows {
                for x in [LIST.0, 160, LIST.0 + LIST.2 - 1] {
                    assert_eq!(touch(&screen, x, y), wanted, "{name} at {x},{y}");
                }
            }
        }
    }
}

#[test]
fn no_job_shares_its_number_with_another_or_with_a_place_in_a_list() {
    for (name, screen) in tabs() {
        let mut ids: Vec<usize> = jobs(&screen).lines.iter().filter_map(JobLine::job).map(|job| job.id).collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert!(ids.len() == count && ids.iter().all(|id| *id > 1 << 30), "{name}: {ids:?}");
    }
}

#[test]
fn a_finger_lifted_after_the_list_moved_acts_on_no_other_job() {
    let shown = sample("home-installing");
    let (rows, line) = placed(jobs(&shown)).into_iter().rfind(|(_, line)| line.job().is_some()).unwrap();
    let (at, id) = (Point { x: 160, y: rows.start + 5 }, line.job().unwrap().id);
    let locale = samples::texts::language().locale();
    let lifted = |after: &BottomScreen| {
        let mut press = Press::default();
        press.follow(Some(&shown), locale, Some(at));
        press.follow(Some(after), locale, None)
    };
    assert_eq!(lifted(&shown), Some(Touch::Row(id)));
    // The first job ended: every line below went up.
    let mut moved = shown.clone();
    let Bottom::Home(tab) = &mut moved.body else { panic!("not the first tab") };
    tab.jobs.lines.drain(..2);
    assert!(touch(&moved, at.x, at.y) != Some(Touch::Row(id)), "nothing moved");
    assert_eq!(lifted(&moved), None);
}

#[test]
fn the_servers_buttons_answer_while_they_can_act() {
    let row = |name: &str| sweep(&sample(name), SERVER_Y);
    let all = [Key::B, Key::Y, Key::X, Key::Select, Key::Start].map(Touch::Key);
    assert_eq!(row("home"), all);
    // No code without a server; no link without Wi-Fi.
    assert_eq!(row("home-off"), [Key::B, Key::Y, Key::Select, Key::Start].map(Touch::Key));
    assert_eq!(row("home-offline"), [Key::B, Key::Select, Key::Start].map(Touch::Key));
}

#[test]
fn options_and_when_done_answer_only_with_something_to_act_on() {
    let row = |name: &str| sweep(&sample(name), JOB_Y);
    assert_eq!(row("home-installing"), [Touch::Key(Key::A), Touch::WhenDone]);
    assert_eq!(row("home-done"), [Touch::Key(Key::A)], "nothing runs");
    assert_eq!(row("home-empty"), []);
}

#[test]
fn the_time_left_ends_where_the_servers_buttons_do() {
    for (name, screen) in tabs() {
        let canvas = bottom(&screen);
        let (x, y, w, h) = SUMMARY;
        let is_inked = |x: &i32| pixels(&canvas, (*x, y, 1, h)).iter().any(|pixel| *pixel != packed(BG));
        let last = (x..x + w).rfind(is_inked).expect("a summary");
        // A letter's own side may leave a pixel.
        assert!((RIGHT - 2..RIGHT).contains(&last), "{name}: ink ends at {last}");
    }
}

/// Every touch the Options answer, top to bottom, tabs aside.
fn answers(screen: &BottomScreen) -> Vec<Touch> {
    let found = (0..BOTTOM.1).flat_map(|y| sweep(screen, y)).filter(|touch| !matches!(touch, Touch::Tab(_)));
    found.fold(Vec::new(), |mut seen, touch| {
        if !seen.contains(&touch) {
            seen.push(touch);
        }
        seen
    })
}

#[test]
fn the_options_keep_seven_cells_and_answer_where_they_apply() {
    let expected: [(&str, &[usize]); 4] = [
        ("home-options", &[0, 1, 6]),
        ("home-options-over", &[1, 6]),
        ("undo-options", &[2, 3]),
        ("update-ready-options", &[4]),
    ];
    for (name, cells) in expected {
        let rows = cells.iter().map(|cell| Touch::Row(*cell));
        assert_eq!(answers(&sample(name)), [Touch::Key(Key::B)].into_iter().chain(rows).collect::<Vec<_>>(), "{name}");
        let drawn = texts(&sample(name));
        for label in ["Cancel", "Cancel all", "Undo", "Delete forever", "Install", "Resume", "When done"] {
            assert!(drawn.contains(&label.into()), "{name}: {label} in {drawn:?}");
        }
    }
}

#[test]
fn an_empty_list_says_so_and_ends_scroll_no_further() {
    let empty = sample("home-empty");
    assert!(texts(&empty).contains(&jobs(&empty).empty));
    let end = sample("home-kinds-end");
    let list = jobs(&end);
    assert_eq!(list.offset, list.height - LIST.3);
    let last = placed(list).pop().unwrap();
    assert!(last.0.end == LIST.1 + LIST.3 && last.1.job().is_some());
    assert_eq!(JOBS_WINDOW.rows as i32, LIST.3);
}

#[test]
fn closed_rows_and_headings_keep_one_height_each() {
    for (name, screen) in tabs() {
        for line in &jobs(&screen).lines {
            match line {
                JobLine::Section { .. } => assert_eq!(line.height(), JOB_HEADING_HEIGHT, "{name}"),
                JobLine::Job(_) => assert_eq!(line.height(), JOB_ROW_HEIGHT, "{name}"),
                JobLine::Open(_) => {
                    assert!((JOB_ROW_HEIGHT..=LIST.3).contains(&line.height()), "{name}: taller than the list");
                }
            }
        }
    }
}

#[test]
fn sliding_bands_clip_strictly_inside_list_and_hit_test_visually() {
    let screen = sample("home-sliding");
    let list = jobs(&screen);
    let motion = list.motion;
    assert!(motion.is_active() && motion.upper_shown < motion.upper_full && motion.done_push < 0);
    let canvas = bottom(&screen);
    // Pixels left of the list stay untouched despite slide_x.
    assert_plain(&canvas, (0, LIST.1, LIST.0, LIST.3), BG);
    // Open face stays clipped inside the upper band.
    let lit: Vec<i32> = (LIST.1..LIST.1 + LIST.3).filter(|y| canvas.pixel(FACE_X, *y) == packed(SELECTED)).collect();
    assert!(!lit.is_empty() && lit.iter().all(|y| *y < LIST.1 + motion.upper_shown), "{lit:?}");
    // Open row hits active job; Done heading hits nothing.
    let active_id = list.lines[1].job().unwrap().id;
    let entering_id = list.lines[3].job().unwrap().id;
    assert_eq!(touch(&screen, 160, LIST.1 + motion.upper_shown - 4), Some(Touch::Row(active_id)));
    assert_eq!(touch(&screen, 160, LIST.1 + motion.upper_shown + 4), None);
    // Shifted entering row answers inside its visible horizontal span.
    let entering_y = LIST.1 + motion.upper_shown + JOB_HEADING_HEIGHT + 4;
    assert_eq!(touch(&screen, 100, entering_y), Some(Touch::Row(entering_id)));
    assert_eq!(touch(&screen, LIST.0 + LIST.2 - 10, entering_y), None);
    // Exiting upper band ignores taps.
    let mut exiting = screen.clone();
    if let Bottom::Home(tab) = &mut exiting.body {
        tab.jobs.motion.is_exiting = true;
    }
    assert_eq!(touch(&exiting, 160, LIST.1 + motion.upper_shown - 4), None);
}

#[test]
fn upper_band_resizes_keep_active_anchored_without_void_or_top_clip() {
    let base = sample("home-installing");
    let settled_canvas = bottom(&base);
    let head_box = (LIST.0, LIST.1, LIST.2, JOB_HEADING_HEIGHT);
    let base_list = jobs(&base);
    let active_h = base_list.lines[0].height() + base_list.lines[1].height();
    let active_id = base_list.lines[1].job().unwrap().id;
    let queued_h = base_list.lines[2].height() + base_list.lines[3].height();
    let full_h = active_h + queued_h;

    // Shrinking queue leaves Active anchored at top without blank void.
    let mut shrinking = base.clone();
    if let Bottom::Home(tab) = &mut shrinking.body {
        tab.jobs.lines.drain(2..4);
        tab.jobs.motion = JobMotion {
            upper_lines: 2,
            upper_shown: full_h - 14,
            upper_full: active_h,
            done_push: 0,
            upper_slides_from_top: false,
            is_exiting: false,
        };
    }
    let shrink_canvas = bottom(&shrinking);
    assert_same(&shrink_canvas, &settled_canvas, head_box);
    let lit: Vec<i32> =
        (LIST.1..LIST.1 + LIST.3).filter(|y| shrink_canvas.pixel(FACE_X, *y) == packed(SELECTED)).collect();
    assert_eq!(lit.first().copied(), Some(LIST.1 + JOB_HEADING_HEIGHT));
    assert_eq!(touch(&shrinking, 160, LIST.1 + JOB_HEADING_HEIGHT + 4), Some(Touch::Row(active_id)));
    assert_eq!(touch(&shrinking, 160, LIST.1 + active_h + 4), None);
    let done_id = jobs(&shrinking).lines[3].job().unwrap().id;
    assert_eq!(touch(&shrinking, 160, LIST.1 + full_h - 14 + JOB_HEADING_HEIGHT + 4), Some(Touch::Row(done_id)));

    // Growing queue anchors Active and clips Queued at bottom.
    let mut growing = base.clone();
    if let Bottom::Home(tab) = &mut growing.body {
        tab.jobs.motion = JobMotion {
            upper_lines: 4,
            upper_shown: active_h + 12,
            upper_full: full_h,
            done_push: 0,
            upper_slides_from_top: false,
            is_exiting: false,
        };
    }
    let grow_canvas = bottom(&growing);
    assert_same(&grow_canvas, &settled_canvas, head_box);
    let lit: Vec<i32> =
        (LIST.1..LIST.1 + LIST.3).filter(|y| grow_canvas.pixel(FACE_X, *y) == packed(SELECTED)).collect();
    assert_eq!(lit, (LIST.1 + JOB_HEADING_HEIGHT..LIST.1 + active_h).collect::<Vec<_>>());
    assert_eq!(touch(&growing, 160, LIST.1 + JOB_HEADING_HEIGHT + 4), Some(Touch::Row(active_id)));
    let queued_id = base_list.lines[3].job().unwrap().id;
    assert_eq!(touch(&growing, 160, LIST.1 + active_h + JOB_HEADING_HEIGHT), Some(Touch::Row(queued_id)));

    // Single failed card expansion keeps Active heading anchored at top.
    let mut failed_expand = sample("home-lost");
    let failed_settled = bottom(&failed_expand);
    if let Bottom::Home(tab) = &mut failed_expand.body {
        let full = tab.jobs.lines[0].height() + tab.jobs.lines[1].height();
        tab.jobs.motion = JobMotion {
            upper_lines: 2,
            upper_shown: full - 20,
            upper_full: full,
            done_push: 0,
            upper_slides_from_top: false,
            is_exiting: false,
        };
    }
    assert_same(&bottom(&failed_expand), &failed_settled, head_box);

    // Defensive clamp prevents blank void even if top-slide overshoots.
    let mut clamped = shrinking;
    if let Bottom::Home(tab) = &mut clamped.body {
        tab.jobs.motion.upper_slides_from_top = true;
    }
    assert_same(&bottom(&clamped), &settled_canvas, head_box);
}
