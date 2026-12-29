//! The jobs on the touch screen: running, queued and finished.

use std::borrow::Cow;
use std::ops::Range;

use super::bar;
use super::heading;
use super::job_parts::{bar_ink, figures, kind_color, kind_label, label_look, tag_column, tag_text};
use super::measure::{COLUMN_GAP, MARGIN, TEXT_GAP};
use super::parts::{Rect, part, rect};
use super::pill;
use super::prompt::wrap;
use super::rows::Scroller;
use super::select::{self, Lit};
use super::title_list::items;
use super::writing::{PathParts, clip_with_tail, middle_baseline, path_tail, put, put_mid, put_right, squeeze};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::model::{JobDetail, JobLine, JobList, JobRow, Line, Stage, Touch, Window};
use crate::text::Text;

/// The list, and the thumb right of it.
pub(super) const LIST: Rect = rect(MARGIN, 34, 300, 131);
const TRACK: Rect = rect(313, LIST.y, 3, LIST.h);
/// How the list scrolls: pixel by pixel.
pub const JOBS_WINDOW: Window = Window { rows: LIST.h as usize, pitch: 1 };

/// Heights of a heading and a closed row.
pub const JOB_HEADING_HEIGHT: i32 = 11;
pub const JOB_ROW_HEIGHT: i32 = 20;
/// An open row: its line, any bar, words, then figures.
const LINE_TOP: i32 = 2;
const LINE_HEIGHT: i32 = 16;
const OPEN_HEAD: i32 = LINE_TOP + LINE_HEIGHT;
const BAR_TOP: i32 = 2;
const BAR_ROOM: i32 = 7;
const WORD_HEIGHT: i32 = 12;
const FIGURES_HEIGHT: i32 = 11;
const OPEN_FOOT: i32 = FIGURES_HEIGHT + 2;
/// A row's contents, inside its lit face.
const LEFT: i32 = LIST.x + COLUMN_GAP;
const WIDTH: i32 = LIST.w - 2 * COLUMN_GAP;
const TAG_HEIGHT: i32 = 15;
/// The most a heading's count and a row's note take.
const COUNT_ROOM: i32 = 100;
const NOTE_ROOM: i32 = 110;

/// `lines` broken into rows an open job has room for.
pub fn job_words(lines: &[Line]) -> Vec<Line> {
    let mut words = Vec::new();
    for line in lines {
        words.extend(wrap(Text::Detail, &line.text, WIDTH).into_iter().map(|row| Line::new(row, line.tone)));
    }
    words
}

impl JobLine {
    /// The pixels it takes of the list.
    pub fn height(&self) -> i32 {
        match self {
            JobLine::Section { .. } => JOB_HEADING_HEIGHT,
            JobLine::Job(_) => JOB_ROW_HEIGHT,
            JobLine::Open(detail) => detail.height(),
        }
    }
}

impl JobDetail {
    /// The pixels it takes of the list, opened.
    pub fn height(&self) -> i32 {
        let bar = if self.has_bar() { BAR_ROOM } else { 0 };
        OPEN_HEAD + bar + self.words.len() as i32 * WORD_HEIGHT + OPEN_FOOT
    }
}

/// The lines in `room` pixels, and the first's hidden pixels.
pub fn jobs_in_room(heights: &[i32], offset: i32, room: i32) -> (Range<usize>, i32) {
    let ends = heights.iter().scan(0, |end, height| {
        *end += height;
        Some(*end)
    });
    let ends: Vec<i32> = ends.collect();
    let first = ends.partition_point(|end| *end <= offset);
    let last = ends.partition_point(|end| *end < offset + room);
    let above = if first == 0 { 0 } else { ends[first - 1] };
    (first..(last + 1).min(ends.len()).max(first), offset - above)
}

/// The lines in view, and the first one's hidden pixels.
pub fn jobs_in_view(heights: &[i32], offset: i32) -> (Range<usize>, i32) {
    jobs_in_room(heights, offset, LIST.h)
}

/// Every line and its area, before the list cuts it.
fn placed(list: &JobList) -> impl Iterator<Item = (Rect, &JobLine)> {
    list.lines.iter().scan(LIST.y - list.shift, |y, line| {
        let area = rect(LIST.x, *y, LIST.w, line.height());
        *y += area.h;
        Some((area, line))
    })
}

/// Clips and starting rows for the upper and lower bands.
struct Bands {
    upper_count: usize,
    upper_clip: Rect,
    upper_y: i32,
    lower_clip: Rect,
    lower_y: i32,
    done_push: i32,
    is_exiting: bool,
}

impl Bands {
    fn of(list: &JobList) -> Bands {
        let motion = list.motion;
        if !motion.is_active() {
            return Bands {
                upper_count: 0,
                upper_clip: rect(LIST.x, LIST.y, LIST.w, 0),
                upper_y: LIST.y,
                lower_clip: LIST,
                lower_y: LIST.y - list.shift,
                done_push: 0,
                is_exiting: false,
            };
        }
        let upper_count = motion.upper_lines.min(list.lines.len());
        let upper_on_screen = (motion.upper_shown - list.offset).clamp(0, LIST.h);
        let upper_clip = rect(LIST.x, LIST.y, LIST.w, upper_on_screen);
        let upper_shift = if motion.upper_slides_from_top || motion.is_exiting {
            (motion.upper_shown - motion.upper_full).min(0)
        } else {
            0
        };
        let upper_y = LIST.y - list.offset + upper_shift;
        let lower_top = LIST.y + upper_on_screen;
        let lower_clip = rect(LIST.x, lower_top, LIST.w, LIST.bottom() - lower_top);
        let lower_y = lower_top - list.shift;
        Bands {
            upper_count,
            upper_clip,
            upper_y,
            lower_clip,
            lower_y,
            done_push: motion.done_push,
            is_exiting: motion.is_exiting,
        }
    }
}

fn draw_line(canvas: &mut Canvas, area: Rect, line: &JobLine, tag: i32) {
    match line {
        JobLine::Section { name, count } => section(canvas, area, name, *count),
        JobLine::Job(job) => {
            row(canvas, rect(LEFT + i32::from(job.slide_x), area.y, WIDTH, area.h), job, (tag, Text::Detail));
        }
        JobLine::Open(detail) => {
            // The Options button lights for the row's key.
            select::lit(canvas, (area, Some(Lit::Row)), false, |canvas| open(canvas, area, detail, tag));
        }
    }
}

fn draw_run(canvas: &mut Canvas, clip: Rect, mut y: i32, lines: &[JobLine], tag: i32) {
    if clip.h <= 0 || lines.is_empty() {
        return;
    }
    canvas.clipped(clip.x, clip.y, clip.w, clip.h, |canvas| {
        for line in lines {
            let area = rect(LIST.x, y, LIST.w, line.height());
            y += area.h;
            if area.bottom() > clip.y && area.y < clip.bottom() {
                draw_line(canvas, area, line, tag);
            }
        }
    });
}

pub(super) fn draw(canvas: &mut Canvas, list: &JobList) {
    if list.lines.is_empty() {
        return put_mid(canvas, Text::Empty, LIST, &list.empty);
    }
    let tag = tag_column(canvas.language);
    let bands = Bands::of(list);
    let (upper, lower) = list.lines.split_at(bands.upper_count);
    draw_run(canvas, bands.upper_clip, bands.upper_y, upper, tag);
    if bands.done_push < 0
        && let Some((head @ JobLine::Section { .. }, rest)) = lower.split_first()
    {
        draw_run(canvas, bands.lower_clip, bands.lower_y, std::slice::from_ref(head), tag);
        let rows_top = (bands.lower_y + JOB_HEADING_HEIGHT).max(bands.lower_clip.y);
        let rows_clip = rect(LIST.x, rows_top, LIST.w, (LIST.bottom() - rows_top).max(0));
        draw_run(canvas, rows_clip, bands.lower_y + JOB_HEADING_HEIGHT + bands.done_push, rest, tag);
    } else {
        draw_run(canvas, bands.lower_clip, bands.lower_y + bands.done_push, lower, tag);
    }
    let end = i64::from(JOBS_WINDOW.end(list.height as usize));
    bar::card_thumb(canvas, TRACK, (JOBS_WINDOW.rows, list.height as usize), (i64::from(list.offset), end));
}

fn section(canvas: &mut Canvas, area: Rect, name: &str, count: usize) {
    let text = items(count, canvas.locale());
    heading::noted(canvas, (rect(LEFT, area.y, WIDTH, area.h), COUNT_ROOM), name, &text);
}

/// Paths show their end; other texts are middle-cut.
fn row_text(job: &JobRow, room: i32) -> PathParts<'_> {
    if job.folder.is_empty() {
        let name = clip_with_tail(Text::Read12, &job.name, &job.version, room, Cut::Middle);
        return PathParts { folders: Cow::Borrowed(""), name };
    }
    if job.version.is_empty() {
        return path_tail(Text::Read12, &job.folder, &job.name, room);
    }
    path_tail(Text::Read12, &job.folder, &format!("{} {}", job.name, job.version), room).into_owned()
}

/// Kind, name, then the note in `note` type.
fn row(canvas: &mut Canvas, area: Rect, job: &JobRow, (tag, note): (i32, Text)) {
    let colors = canvas.palette;
    let label = canvas.label(kind_label(job.kind));
    let face = rect(area.x, area.y + (area.h - TAG_HEIGHT) / 2, tag, TAG_HEIGHT);
    let look = label_look(canvas, tag_text(label), kind_color(colors, job.kind));
    pill::draw(canvas, face, label, look);
    let end = if job.is_over {
        let w = (note.width(&job.note) + pill::TAG_PADDING).min(NOTE_ROOM);
        let look = label_look(canvas, note, colors.tone(job.tone));
        pill::draw(canvas, rect(area.right() - w, face.y, w, TAG_HEIGHT), &job.note, look);
        area.right() - w
    } else {
        let base = middle_baseline(note, area.y, area.h);
        put_right(canvas, note.inked(colors.tone(job.tone)), area.right(), base, NOTE_ROOM, &job.note)
    };
    let x = face.right() + TEXT_GAP;
    let text = row_text(job, (end - COLUMN_GAP - x).max(0));
    let base = middle_baseline(Text::Read12, area.y, area.h);
    let x = canvas.text(Text::Read12.inked(colors.muted_text), x, base, &text.folders);
    canvas.text(Text::Read12, x, base, &text.name);
}

/// The selected job: its row, bar, words and figures.
fn open(canvas: &mut Canvas, area: Rect, detail: &JobDetail, tag: i32) {
    let colors = canvas.palette;
    row(canvas, rect(LEFT, area.y + LINE_TOP, WIDTH, LINE_HEIGHT), &detail.row, (tag, Text::Compact));
    let mut y = area.y + OPEN_HEAD;
    if detail.has_bar() {
        let track = rect(LEFT, y + BAR_TOP, WIDTH, bar::THIN);
        let is_unmeasured = detail.stage == Stage::Over && detail.total == 0;
        let share = match detail.share {
            Some(share) => f32::from(share) / 100.0,
            None if is_unmeasured => 1.0,
            None => part(detail.done, detail.total),
        };
        bar::progress(canvas, track, share, bar_ink(colors, detail.row.tone, detail.row.kind));
        y += BAR_ROOM;
    }
    for word in &detail.words {
        let pen = Text::Detail.inked(colors.tone(word.tone));
        put(canvas, pen, LEFT, middle_baseline(pen, y, WORD_HEIGHT), WIDTH, &word.text);
        y += WORD_HEIGHT;
    }
    let (texts, face) = figures(canvas.locale(), detail, WIDTH);
    let mut widths: Vec<i32> = texts.iter().map(|text| face.width(text)).collect();
    let gaps = texts.len().saturating_sub(1).max(1) as i32;
    squeeze(&mut widths, WIDTH - gaps * TEXT_GAP);
    let spare = (WIDTH - widths.iter().sum::<i32>()) / gaps;
    let (mut x, base) = (LEFT, middle_baseline(Text::Caption, y, FIGURES_HEIGHT));
    let pen = face.inked(colors.muted_text);
    for (at, (text, w)) in texts.iter().zip(&widths).enumerate() {
        // The last one ends where the row does.
        let x_at = if at > 0 && at + 1 == texts.len() { LEFT + WIDTH - w } else { x };
        put(canvas, pen, x_at, base, *w, text);
        x += w + spare;
    }
}

fn hit_run(clip: Rect, mut y: i32, lines: &[JobLine], x: i32, py: i32) -> Option<Touch> {
    if clip.h <= 0 || !clip.has(x, py) {
        return None;
    }
    for line in lines {
        let h = line.height();
        let area = rect(LIST.x, y, LIST.w, h);
        y += h;
        if let Some(job) = line.job() {
            let shifted = rect(area.x + i32::from(job.slide_x), area.y, area.w, area.h);
            if shifted.has(x, py) {
                return Some(Touch::Row(job.id));
            }
        } else if area.has(x, py) {
            return None;
        }
    }
    None
}

/// The job under a tap, by its id.
pub(super) fn hit(list: &JobList, x: i32, y: i32) -> Option<Touch> {
    if !LIST.has(x, y) {
        return None;
    }
    let bands = Bands::of(list);
    let (upper, lower) = list.lines.split_at(bands.upper_count);
    if bands.upper_clip.has(x, y) {
        return (!bands.is_exiting).then(|| hit_run(bands.upper_clip, bands.upper_y, upper, x, y)).flatten();
    }
    if bands.done_push < 0
        && let Some((JobLine::Section { .. }, rest)) = lower.split_first()
    {
        let rows_top = (bands.lower_y + JOB_HEADING_HEIGHT).max(bands.lower_clip.y);
        let rows_clip = rect(LIST.x, rows_top, LIST.w, (LIST.bottom() - rows_top).max(0));
        return hit_run(rows_clip, bands.lower_y + JOB_HEADING_HEIGHT + bands.done_push, rest, x, y);
    }
    hit_run(bands.lower_clip, bands.lower_y + bands.done_push, lower, x, y)
}

/// The list a finger drags, when longer than its room.
pub(super) fn scroller(list: &JobList) -> Option<Scroller> {
    Scroller::elsewhere(JOBS_WINDOW, list.offset, list.height as usize, LIST)
}

/// Where the list differs: single lines while none moved.
pub(super) fn changed(before: &JobList, after: &JobList) -> Vec<Rect> {
    let whole = rect(LIST.x, LIST.y, TRACK.right() - LIST.x, LIST.h);
    if before == after {
        return Vec::new();
    }
    let is_moved = (before.shift, before.offset, before.height, before.motion)
        != (after.shift, after.offset, after.height, after.motion);
    if is_moved || before.lines.len() != after.lines.len() || before.lines.is_empty() || after.motion.is_active() {
        return vec![whole];
    }
    let mut areas = Vec::new();
    for ((stood, before), (area, after)) in placed(before).zip(placed(after)) {
        if stood != area {
            return vec![whole];
        }
        areas.extend(if before == after { None } else { cut(area) });
    }
    areas
}

/// The part of `area` the list shows.
fn cut(area: Rect) -> Option<Rect> {
    let (top, bottom) = (area.y.max(LIST.y), area.bottom().min(LIST.bottom()));
    (top < bottom).then_some(rect(area.x, top, area.w, bottom - top))
}
