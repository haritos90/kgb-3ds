//! Smooth Activity drawer transitions and entering Done motion.

#[cfg(test)]
mod tests;

use std::time::{Duration, Instant};

use server::state::Job;
use server::state::sections::{Row, Section, Sections};
use server::time::Formats;
use ui::model::{JobDetail, JobLine};
use ui::pace::Glide;
use ui::screens::{JOB_HEADING_HEIGHT, JOB_ROW_HEIGHT, JOBS_WINDOW};

use super::{id, rows};
use crate::period::{ACTIVE_HOLD, SLIDE, SLIDE_STEP};

/// Starting horizontal offset for entering Done rows.
const ENTER_SHIFT: i32 = -96;
/// Fixed inline slots for simultaneously entering Done rows.
const ENTERING_CAP: usize = 8;

/// Snapshot of the last active row before work ended.
struct LastActive {
    section: Section,
    job: Job,
    was_open: bool,
    lines: [JobLine; 2],
    full_height: i32,
}

/// Ended active job kept open briefly for rapid bursts.
pub(super) struct BurstHold {
    pub(super) section: Section,
    pub(super) line: JobLine,
    pub(super) number: u32,
    until: Instant,
}

/// Frozen active drawer sliding upward out of sight.
pub(super) struct Exiting {
    pub(super) lines: [JobLine; 2],
    pub(super) full_height: i32,
}

/// Inputs read once per frame to advance motion state.
pub(super) struct Snapshot<'a> {
    pub(super) sections: &'a Sections,
    pub(super) live_upper_height: i32,
    pub(super) open: Option<&'a JobDetail>,
    pub(super) selected_at: Option<usize>,
    pub(super) selected_done: Option<u32>,
    pub(super) has_options: bool,
    pub(super) offset: i32,
    pub(super) is_dragged: bool,
    pub(super) animate: bool,
    pub(super) now: Instant,
    pub(super) clock: (Formats, u64),
}

/// Tracks Active drawer glide, burst hold, and Done slide-in.
pub(super) struct Motion {
    is_primed: bool,
    snap_next: bool,
    upper_slides_from_top: bool,
    upper_height: Glide,
    done_push: Glide,
    last_active: Option<LastActive>,
    hold: Option<BurstHold>,
    exiting: Option<Exiting>,
    seen_done: u32,
    was_suppressed: Option<u32>,
    entering: [Option<(u32, Instant)>; ENTERING_CAP],
    entering_next: usize,
    built: Option<Instant>,
}

impl Motion {
    pub(super) fn new() -> Motion {
        Motion {
            is_primed: false,
            snap_next: false,
            upper_slides_from_top: false,
            upper_height: Glide::new(SLIDE, SLIDE_STEP),
            done_push: Glide::new(SLIDE, SLIDE_STEP),
            last_active: None,
            hold: None,
            exiting: None,
            seen_done: 0,
            was_suppressed: None,
            entering: [None; ENTERING_CAP],
            entering_next: 0,
            built: None,
        }
    }

    /// Resets all motion on entering or leaving Home.
    pub(super) fn reset(&mut self) {
        *self = Motion::new();
    }

    /// Commits any active hold or slide on user input.
    pub(super) fn commit(&mut self) {
        self.hold = None;
        self.exiting = None;
        self.upper_slides_from_top = false;
        self.entering = [None; ENTERING_CAP];
        self.entering_next = 0;
        self.snap_next = true;
    }

    /// Commits only an active burst hold on other input.
    pub(super) fn commit_hold(&mut self) {
        if self.hold.is_some() {
            self.commit();
        }
    }

    /// Current visible height of the upper band.
    pub(super) fn upper_shown(&self) -> i32 {
        self.upper_height.place().max(0)
    }

    /// Whether the upper band slides from the top edge.
    pub(super) fn upper_slides_from_top(&self) -> bool {
        self.upper_slides_from_top
    }

    /// Current vertical push offset for Done rows.
    pub(super) fn done_push(&self) -> i32 {
        self.done_push.place().min(0)
    }

    /// Currently held active row, if in burst hold.
    pub(super) fn held(&self) -> Option<&BurstHold> {
        self.hold.as_ref()
    }

    /// Currently exiting drawer lines, if collapsing upward.
    pub(super) fn exiting(&self) -> Option<&Exiting> {
        self.exiting.as_ref()
    }

    /// Finished row number currently suppressed from Done.
    pub(super) fn suppressed_done(&self) -> Option<u32> {
        self.hold.as_ref().map(|held| held.number)
    }

    /// Whether vertical bands are completely at rest.
    pub(super) fn is_band_still(&self, live_upper_height: i32) -> bool {
        self.hold.is_none()
            && self.exiting.is_none()
            && self.upper_shown() == live_upper_height
            && self.done_push() == 0
    }

    /// Horizontal slide-in offset for `number` as last built.
    pub(super) fn slide_x(&self, number: u32) -> i16 {
        let Some(now) = self.built else { return 0 };
        let Some((_, since)) = self.entering.iter().flatten().find(|(id, _)| *id == number) else { return 0 };
        let part = now.saturating_duration_since(*since).as_secs_f32() / SLIDE.as_secs_f32();
        if part >= 1.0 {
            return 0;
        }
        let eased = 1.0 - (1.0 - part).powi(3);
        (ENTER_SHIFT as f32 * (1.0 - eased)).round() as i16
    }

    /// Next animation step or hold deadline; none when settled.
    pub(super) fn until(&self) -> Option<Instant> {
        let entering =
            self.entering.iter().flatten().filter_map(|(_, since)| step_until(*since, self.built, SLIDE, SLIDE_STEP));
        let hold = self.hold.as_ref().map(|held| held.until);
        [self.upper_height.until(), self.done_push.until(), hold].into_iter().flatten().chain(entering).min()
    }

    /// Advances glides, hold state, and Done entrances; returns scroll shift.
    pub(super) fn prepare(&mut self, snap: &Snapshot<'_>) -> i32 {
        self.expire_entering(snap.now);
        if !self.is_primed || !snap.animate || self.snap_next {
            self.snap_to_live(snap);
            return 0;
        }
        let prev_upper_shown = self.upper_shown();
        let is_scrolled_past = snap.is_dragged && snap.offset > prev_upper_shown;
        self.update_upper(snap, prev_upper_shown, is_scrolled_past);
        let offset_delta = self.update_done(snap, prev_upper_shown, is_scrolled_past);
        self.built = Some(snap.now);
        offset_delta
    }

    fn snap_to_live(&mut self, snap: &Snapshot<'_>) {
        self.is_primed = true;
        self.snap_next = false;
        self.upper_slides_from_top = false;
        self.hold = None;
        self.exiting = None;
        self.entering = [None; ENTERING_CAP];
        self.entering_next = 0;
        self.upper_height.restart(snap.live_upper_height, snap.live_upper_height, snap.now);
        self.upper_height.build(snap.now);
        self.done_push.restart(0, 0, snap.now);
        self.done_push.build(snap.now);
        self.seen_done = snap.sections.done_top_number().unwrap_or(0);
        self.was_suppressed = None;
        self.last_active = capture_last_active(snap);
        self.built = Some(snap.now);
    }

    fn update_upper(&mut self, snap: &Snapshot<'_>, prev_upper_shown: i32, is_scrolled_past: bool) {
        if snap.sections.upper_lines() > 0 {
            let was_exiting = self.exiting.is_some();
            self.hold = None;
            self.exiting = None;
            if is_scrolled_past {
                self.upper_slides_from_top = false;
                self.upper_height.restart(snap.live_upper_height, snap.live_upper_height, snap.now);
            } else {
                if prev_upper_shown == 0 || was_exiting {
                    self.upper_slides_from_top = true;
                }
                self.upper_height.aim(snap.live_upper_height, snap.now);
            }
            self.upper_height.build(snap.now);
            if self.upper_shown() >= snap.live_upper_height {
                self.upper_slides_from_top = false;
            }
            self.last_active = capture_last_active(snap);
            return;
        }
        if let Some(last) = self.last_active.take() {
            self.begin_idle_upper(snap, last, is_scrolled_past);
            return;
        }
        if let Some(held) = &self.hold {
            let expired = snap.now >= held.until
                || snap.sections.finished_by_number(held.number).is_none()
                || snap.selected_done == Some(held.number)
                || snap.has_options
                || is_scrolled_past;
            if !expired {
                let target = JOB_HEADING_HEIGHT + held.line.height();
                self.upper_height.aim(target, snap.now);
                self.upper_height.build(snap.now);
                if self.upper_shown() >= target {
                    self.upper_slides_from_top = false;
                }
                return;
            }
            if let Some(held) = self.hold.take() {
                if is_scrolled_past || snap.has_options || snap.selected_done == Some(held.number) {
                    self.upper_slides_from_top = false;
                    self.upper_height.restart(0, 0, snap.now);
                } else {
                    let heading = JobLine::Section { name: rows::section_name(held.section), count: 1 };
                    let full_height = JOB_HEADING_HEIGHT + held.line.height();
                    let start = self.upper_shown().min(full_height);
                    self.exiting = Some(Exiting { lines: [heading, held.line], full_height });
                    self.upper_slides_from_top = true;
                    self.upper_height.restart(start, 0, snap.now);
                }
                self.upper_height.build(snap.now);
                if self.upper_shown() <= 0 {
                    self.exiting = None;
                    self.upper_slides_from_top = false;
                }
                return;
            }
        }
        if is_scrolled_past {
            self.exiting = None;
            self.upper_slides_from_top = false;
            self.upper_height.restart(0, 0, snap.now);
        } else {
            self.upper_height.aim(0, snap.now);
        }
        self.upper_height.build(snap.now);
        if self.upper_shown() <= 0 {
            self.exiting = None;
            self.upper_slides_from_top = false;
        }
    }

    fn begin_idle_upper(&mut self, snap: &Snapshot<'_>, last: LastActive, is_scrolled_past: bool) {
        let matched = snap.sections.finished_since(self.seen_done, &last.job);
        let can_hold =
            !snap.has_options && !is_scrolled_past && matched.is_some_and(|(num, ..)| snap.selected_done != Some(num));
        if can_hold && let Some((number, line_at, finished)) = matched {
            let row_id = snap.sections.mark(line_at).as_ref().map_or(0, id);
            let line = if last.was_open {
                JobLine::Open(Box::new(rows::detail(Row::Finished(finished), row_id, snap.clock)))
            } else {
                JobLine::Job(rows::row(Row::Finished(finished), row_id))
            };
            let target = JOB_HEADING_HEIGHT + line.height();
            self.hold = Some(BurstHold { section: last.section, line, number, until: snap.now + ACTIVE_HOLD });
            self.upper_height.aim(target, snap.now);
            self.upper_height.build(snap.now);
            if self.upper_shown() >= target {
                self.upper_slides_from_top = false;
            }
            return;
        }
        if is_scrolled_past || snap.has_options || snap.selected_done.is_some() {
            self.exiting = None;
            self.upper_slides_from_top = false;
            self.upper_height.restart(0, 0, snap.now);
        } else {
            let start = self.upper_shown().min(last.full_height);
            self.exiting = Some(Exiting { lines: last.lines, full_height: last.full_height });
            self.upper_slides_from_top = true;
            self.upper_height.restart(start, 0, snap.now);
        }
        self.upper_height.build(snap.now);
        if self.upper_shown() <= 0 {
            self.exiting = None;
            self.upper_slides_from_top = false;
        }
    }

    fn update_done(&mut self, snap: &Snapshot<'_>, prev_upper_shown: i32, is_scrolled_past: bool) -> i32 {
        let suppressed = self.suppressed_done();
        let prev_suppressed = std::mem::replace(&mut self.was_suppressed, suppressed);
        let mut revealed = [0u32; ENTERING_CAP];
        let mut revealed_stored = 0usize;
        let mut revealed_total = 0usize;
        let mut max_seen = self.seen_done;

        for num in snap.sections.done_numbers_above(self.seen_done) {
            if Some(num) != suppressed {
                max_seen = max_seen.max(num);
                revealed_total += 1;
                if revealed_stored < ENTERING_CAP {
                    revealed[revealed_stored] = num;
                    revealed_stored += 1;
                }
            }
        }
        if let Some(prev) = prev_suppressed
            && Some(prev) != suppressed
            && prev <= self.seen_done
            && snap.sections.finished_by_number(prev).is_some()
        {
            revealed_total += 1;
            if revealed_stored < ENTERING_CAP {
                revealed[revealed_stored] = prev;
                revealed_stored += 1;
            }
        }
        self.seen_done = max_seen;

        if is_scrolled_past {
            self.done_push.restart(0, 0, snap.now);
            self.done_push.build(snap.now);
            self.entering = [None; ENTERING_CAP];
            let du = self.upper_shown() - prev_upper_shown;
            let dd = (revealed_total as i32).saturating_mul(JOB_ROW_HEIGHT);
            return du + dd;
        }

        let upper_shown = self.upper_shown();
        let can_slide = !snap.is_dragged && snap.offset <= upper_shown;
        let selected_entered = snap.selected_done.is_some_and(|sel| revealed[..revealed_stored].contains(&sel));
        if can_slide && revealed_total > 0 {
            for &num in &revealed[..revealed_stored] {
                if snap.selected_done != Some(num) {
                    self.push_entering(num, snap.now);
                }
            }
            let visible_done = snap.sections.count(Section::Done).saturating_sub(usize::from(suppressed.is_some()));
            let had_older = visible_done > revealed_total;
            if had_older && snap.sections.unfinished_count() == 0 && !selected_entered {
                let current = self.done_push();
                let view = JOBS_WINDOW.rows as i32;
                let delta = (revealed_total as i32).saturating_mul(JOB_ROW_HEIGHT).min(view);
                self.done_push.restart((current - delta).max(-view), 0, snap.now);
            }
        }
        self.done_push.build(snap.now);
        0
    }

    fn expire_entering(&mut self, now: Instant) {
        for slot in &mut self.entering {
            if slot.is_some_and(|(_, since)| now.saturating_duration_since(since) >= SLIDE) {
                *slot = None;
            }
        }
    }

    fn push_entering(&mut self, number: u32, now: Instant) {
        if let Some(slot) = self.entering.iter_mut().find(|slot| slot.is_some_and(|(id, _)| id == number)) {
            *slot = Some((number, now));
            return;
        }
        if let Some(empty) = self.entering.iter_mut().find(|slot| slot.is_none()) {
            *empty = Some((number, now));
            return;
        }
        self.entering[self.entering_next] = Some((number, now));
        self.entering_next = (self.entering_next + 1) % ENTERING_CAP;
    }
}

/// Captures the leading active row for burst hold or collapse.
fn capture_last_active(snap: &Snapshot<'_>) -> Option<LastActive> {
    if snap.sections.upper_lines() < 2 {
        return None;
    }
    let Row::Transfer(transfer) = snap.sections.row_at(1)? else { return None };
    let server::state::sections::Line::Heading { section, .. } = snap.sections.line(0)? else {
        return None;
    };
    let heading = JobLine::Section { name: rows::section_name(section), count: 1 };
    let was_open = snap.selected_at == Some(1) && snap.open.is_some();
    let row_line = if was_open && let Some(open) = snap.open {
        JobLine::Open(Box::new(open.clone()))
    } else {
        let row_id = snap.sections.mark(1).as_ref().map_or(0, id);
        JobLine::Job(rows::row(Row::Transfer(transfer), row_id))
    };
    let full_height = JOB_HEADING_HEIGHT + row_line.height();
    Some(LastActive { section, job: transfer.job().clone(), was_open, lines: [heading, row_line], full_height })
}

/// Next `step` boundary after `built` within `time` of `since`.
fn step_until(since: Instant, built: Option<Instant>, time: Duration, step: Duration) -> Option<Instant> {
    let end = since + time;
    let Some(built) = built else { return Some(since) };
    if built >= end {
        return None;
    }
    let step = step.as_nanos().max(1);
    let steps = built.saturating_duration_since(since).as_nanos() / step + 1;
    let nanos = steps.saturating_mul(step).min(time.as_nanos());
    let offset = u64::try_from(nanos).map_or(time, Duration::from_nanos);
    Some(since + offset)
}
