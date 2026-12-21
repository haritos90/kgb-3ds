//! An idle second builds no screen and writes no pixel.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use std::time::{Duration, Instant};

use support::*;
use ui::Canvas;
use ui::model::{Bottom, BottomScreen, Home, Top, TopScreen};
use ui::pace::{Frames, Pace, Stamp};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_top, redraw_bottom, redraw_top};

/// The console's frame, and its passes in a lit second.
const FRAME: Duration = Duration::from_millis(100);
const PASSES: u32 = 60;
/// Each tab's usual screens: top, then bottom.
const TABS: [(&str, &str); 5] = [
    ("home", "home"),
    ("jobs-list", "jobs-panel"),
    ("titles-list", "titles-panel"),
    ("browse", "browse-panel"),
    ("system", "system"),
];

/// Both screens as shown, drawn as the console draws them.
struct Shown {
    top: Canvas,
    bottom: Canvas,
    models: (TopScreen, BottomScreen),
}

impl Shown {
    fn new(top: TopScreen, bottom: BottomScreen) -> Shown {
        let (mut top_canvas, mut bottom_canvas) = (Canvas::new(TOP.0, TOP.1), Canvas::new(BOTTOM.0, BOTTOM.1));
        draw_top(&mut top_canvas, &top);
        draw_bottom(&mut bottom_canvas, &bottom);
        Shown { top: top_canvas, bottom: bottom_canvas, models: (top, bottom) }
    }

    fn written(&self) -> u64 {
        self.top.written() + self.bottom.written()
    }

    /// Shows the next screens; draws only the screens that differ.
    fn show(&mut self, top: TopScreen, bottom: BottomScreen) {
        if self.models.0 != top && !redraw_top(&mut self.top, &self.models.0, &top) {
            draw_top(&mut self.top, &top);
        }
        if self.models.1 != bottom && !redraw_bottom(&mut self.bottom, &self.models.1, &bottom) {
            draw_bottom(&mut self.bottom, &bottom);
        }
        self.models = (top, bottom);
    }
}

/// What a second costs: screens built, pixels written.
#[derive(Debug, PartialEq, Eq)]
struct Cost {
    builds: usize,
    pixels: u64,
}

/// A lit second of passes; each due pass builds `screens`.
fn second(shown: &mut Shown, pace: impl Fn(u32) -> Pace, screens: impl Fn(u32) -> (TopScreen, BottomScreen)) -> Cost {
    let start = Instant::now();
    let mut frames = Frames::new(FRAME, start);
    assert!(frames.is_due(pace(0), false, start));
    let before = shown.written();
    let step = Duration::from_secs(1) / PASSES;
    let built: Vec<u32> = (1..=PASSES).filter(|pass| frames.is_due(pace(*pass), false, start + step * *pass)).collect();
    built.iter().for_each(|pass| {
        let (top, bottom) = screens(*pass);
        shown.show(top, bottom);
    });
    Cost { builds: built.len(), pixels: shown.written() - before }
}

fn tab(names: (&str, &str)) -> (TopScreen, BottomScreen) {
    (sample_top(names.0), sample(names.1))
}

/// Home a second later: its uptime moved on.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn ticked(top: &TopScreen) -> TopScreen {
    let mut next = top.clone();
    let Top::Home(home) = &mut next.body else { panic!("not Home") };
    let Home { facts, .. } = home;
    facts[0].value = "1:02:15".into();
    next
}

#[test]
fn an_idle_second_builds_and_writes_nothing_on_any_tab() {
    for names in TABS {
        let (top, bottom) = tab(names);
        let mut shown = Shown::new(top.clone(), bottom.clone());
        let still = Pace::still(Stamp::default().with(7));
        let cost = second(&mut shown, |_| still, |_| (top.clone(), bottom.clone()));
        assert_eq!(cost, Cost { builds: 0, pixels: 0 }, "{names:?}");
    }
}

#[test]
fn screens_built_again_unchanged_write_nothing() {
    for (name, top) in samples::tops() {
        let mut canvas = support::top(&top);
        let before = canvas.written();
        assert!(redraw_top(&mut canvas, &top, &top.clone()), "{name}");
        assert_eq!(canvas.written(), before, "{name}");
    }
    for (name, bottom) in samples::bottoms() {
        let mut canvas = support::bottom(&bottom);
        let before = canvas.written();
        assert!(redraw_bottom(&mut canvas, &bottom, &bottom.clone()), "{name}");
        assert_eq!(canvas.written(), before, "{name}");
    }
}

#[test]
fn a_ticking_uptime_builds_once_and_writes_its_fact() {
    let (top, bottom) = tab(TABS[0]);
    let next = ticked(&top);
    let mut shown = Shown::new(top.clone(), bottom.clone());
    let pace = |pass: u32| Pace::still(Stamp::default().with(u64::from(pass >= PASSES / 2)));
    let cost = second(&mut shown, pace, |_| (next.clone(), bottom.clone()));
    let whole = support::top(&next);
    assert_eq!(cost.builds, 1);
    assert!(cost.pixels * 5 < whole.written(), "{cost:?} of {}", whole.written());
    assert!(shown.top.pixels() == whole.pixels(), "parts differ from a whole draw");
}

#[test]
fn moving_screens_build_once_a_frame() {
    for names in TABS {
        let (top, bottom) = tab(names);
        let mut shown = Shown::new(top.clone(), bottom.clone());
        let cost = second(&mut shown, |_| Pace::Moving, |_| (top.clone(), bottom.clone()));
        assert_eq!(cost, Cost { builds: 8, pixels: 0 }, "{names:?}");
    }
}

/// What redrawing `next` over `shown` writes, against a whole draw.
fn redrawn(shown: &TopScreen, next: &TopScreen) -> (u64, u64) {
    let mut canvas = top(shown);
    let before = canvas.written();
    assert!(redraw_top(&mut canvas, shown, next));
    (canvas.written() - before, top(next).written())
}

#[test]
fn a_cursor_step_or_a_card_writes_a_small_part() {
    for name in ["browse", "titles-tickets-many", "system"] {
        let shown = sample_top(name);
        let mut next = shown.clone();
        match &mut next.body {
            Top::Files(file_list) => file_list.rows.cursor = file_list.rows.cursor.map(|at| at + 1),
            Top::Tickets(ticket_list) => ticket_list.rows.cursor = ticket_list.rows.cursor.map(|at| at + 1),
            Top::System(panels) => panels[0].rows[4].value = "1:02:15".into(),
            _ => panic!("{name} is not a list"),
        }
        let (part, whole) = redrawn(&shown, &next);
        assert!(part * 4 < whole, "{name}: {part} of {whole}");
    }
}

#[test]
fn a_byte_count_leaves_the_job_graph_alone() {
    let shown = sample("jobs-panel");
    let moved = |is_sampled: bool| {
        let mut next = shown.clone();
        let Bottom::JobPanel(panel) = &mut next.body else { panic!("not a job panel") };
        let job = panel.item.as_mut().unwrap();
        job.done += 1;
        if is_sampled {
            job.history.push(job.peak / 2);
        }
        next
    };
    let written = |next: &BottomScreen| {
        let mut canvas = bottom(&shown);
        let before = canvas.written();
        assert!(redraw_bottom(&mut canvas, &shown, next));
        canvas.written() - before
    };
    assert!(written(&moved(false)) < written(&moved(true)));
}
