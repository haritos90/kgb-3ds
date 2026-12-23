//! Activity's list on the top screen: running, queued, finished.

use std::borrow::Cow;

use super::bar;
use super::ink;
use super::job_parts::{bar_ink, kind_label, kind_look, tag_column};
use super::measure::{COLUMN_GAP, HINT_BAR, LIST_RIGHT, LIST_TOP, LIST_TRACK, MARGIN, STRIP};
use super::parts::{part, rect};
use super::pill::{self, Look, TAG_HEIGHT};
use super::redraw::Part;
use super::select::{self, Band};
use super::title_list::{SECTION_HEIGHT, section};
use super::top_list::{Note, Pills, SUMMARY_WIDTH, empty, strip};
use super::writing::{PathParts, below, clip_with_tail, middle_baseline, path_tail, put, put_right};
use super::{JOB_LIST_ROWS, TOP, size};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::Label;
use crate::model::{Focus, JobLine, JobList, JobRow, Kind, RowSize, Tone};
use crate::text::Text;

const ROW_HEIGHT: i32 = 27;
const TAG_LEFT: i32 = MARGIN;
/// The most the status column's note, size and time take.
const NOTE_WIDTH: i32 = 110;
const SIZE_WIDTH: i32 = 140;
const WHEN_WIDTH: i32 = 172;
/// Between a finished row's size and its ending.
const JOIN: &str = " · ";
const BAR_HEIGHT: i32 = bar::THIN;
/// Name and bar offsets in a row.
const NAME_TOP: i32 = 3;
const BAR_TOP: i32 = 22;
/// A waiting job: name a pixel higher, note below.
const WAITING_NAME_RISE: i32 = 1;
const WAITING_NOTE_TOP: i32 = 15;

/// Where every shown row's parts sit.
struct Columns {
    tag: i32,
    /// Names and bars start here; the status column follows.
    name: i32,
}

/// The size under the note; empty when none.
fn size_text(canvas: &Canvas, job: &JobRow) -> String {
    let locale = canvas.locale();
    let done = size(job.done, locale);
    match job.size {
        RowSize::Whole if job.total > 0 => size(job.total, locale),
        RowSize::Progress if job.total > 0 => {
            let both = canvas.language.fill(Label::AmountOf, &[&done, &size(job.total, locale)]);
            if Text::Detail.width(&both) <= SIZE_WIDTH { both } else { done }
        }
        RowSize::Progress if job.done > 0 => done,
        RowSize::None | RowSize::Whole | RowSize::Progress => String::new(),
    }
}

/// Draws size beside note; returns their start.
fn sized_note(canvas: &mut Canvas, base: i32, (note, note_ink): (&str, u32), sized: &str) -> i32 {
    let muted = canvas.palette.muted_text;
    match (note.is_empty(), sized.is_empty()) {
        (false, false) => {
            let note_left = put_right(canvas, Text::Detail.inked(note_ink), LIST_RIGHT, base, NOTE_WIDTH, note);
            put_right(canvas, Text::Detail.inked(muted), note_left, base, SIZE_WIDTH, &format!("{sized}{JOIN}"))
        }
        (false, true) => put_right(canvas, Text::Detail.inked(note_ink), LIST_RIGHT, base, NOTE_WIDTH, note),
        (true, false) => put_right(canvas, Text::Detail.inked(muted), LIST_RIGHT, base, SIZE_WIDTH, sized),
        (true, true) => LIST_RIGHT,
    }
}

/// Draws note, size and time; returns their start.
fn status(canvas: &mut Canvas, y: i32, job: &JobRow) -> i32 {
    let colors = canvas.palette;
    let note = if job.kind == Kind::Queued { "" } else { job.note.as_str() };
    let sized = size_text(canvas, job);
    let (note_ink, muted) = (colors.tone(job.tone), colors.muted_text);
    let top_base = below(Text::Detail, y + NAME_TOP);
    let bottom_base = below(Text::Detail, y + WAITING_NOTE_TOP);
    let middle = middle_baseline(Text::Detail, y, ROW_HEIGHT);
    if !job.when.is_empty() {
        if note.is_empty() && sized.is_empty() {
            return put_right(canvas, Text::Detail.inked(muted), LIST_RIGHT, middle, WHEN_WIDTH, &job.when);
        }
        let top = sized_note(canvas, top_base, (note, note_ink), &sized);
        let bottom = put_right(canvas, Text::Detail.inked(muted), LIST_RIGHT, bottom_base, WHEN_WIDTH, &job.when);
        return top.min(bottom);
    }
    let line = |canvas: &mut Canvas, ink: u32, base: i32, max: i32, text: &str| {
        put_right(canvas, Text::Detail.inked(ink), LIST_RIGHT, base, max, text)
    };
    match (note.is_empty(), sized.is_empty()) {
        (false, false) => {
            let top = line(canvas, note_ink, top_base, NOTE_WIDTH, note);
            top.min(line(canvas, muted, bottom_base, SIZE_WIDTH, &sized))
        }
        (false, true) => line(canvas, note_ink, middle, NOTE_WIDTH, note),
        (true, false) => line(canvas, muted, middle, SIZE_WIDTH, &sized),
        (true, true) => LIST_RIGHT,
    }
}

fn columns(canvas: &Canvas) -> Columns {
    let tag = tag_column(canvas.language);
    Columns { tag, name: TAG_LEFT + tag + COLUMN_GAP }
}

/// Paths show their end; other texts are middle-cut.
fn row_text(job: &JobRow, room: i32) -> PathParts<'_> {
    if job.folder.is_empty() {
        let name = clip_with_tail(Text::Body, &job.name, &job.version, room, Cut::Middle);
        return PathParts { folders: Cow::Borrowed(""), name };
    }
    if job.version.is_empty() {
        return path_tail(Text::Body, &job.folder, &job.name, room);
    }
    path_tail(Text::Body, &job.folder, &format!("{} {}", job.name, job.version), room).into_owned()
}

fn row(canvas: &mut Canvas, y: i32, job: &JobRow, at: &Columns) {
    let colors = canvas.palette;
    let look = kind_look(canvas, job.kind);
    let pill = rect(TAG_LEFT, y + (ROW_HEIGHT - TAG_HEIGHT) / 2, at.tag, TAG_HEIGHT);
    pill::draw(canvas, pill, canvas.label(kind_label(job.kind)), Look::small(Text::Detail.inked(look.ink), look.fill));
    let waiting = job.kind == Kind::Queued;
    let status = status(canvas, y, job);
    // Text and bar share the room before the status.
    let x = at.name;
    let room = (status - COLUMN_GAP - x).max(0);
    let text = row_text(job, room);
    let write = |canvas: &mut Canvas, baseline: i32| {
        let name_x = canvas.text(Text::Body.inked(colors.muted_text), x, baseline, &text.folders);
        canvas.text(Text::Body, name_x, baseline, &text.name);
    };
    if waiting {
        write(canvas, below(Text::Body, y - WAITING_NAME_RISE));
        put(
            canvas,
            Text::Detail.inked(colors.tone(job.tone)),
            x,
            below(Text::Detail, y + WAITING_NOTE_TOP),
            room,
            &job.note,
        );
    } else if job.total > 0 {
        write(canvas, below(Text::Body, y + NAME_TOP));
        let track = rect(x, y + BAR_TOP, room, BAR_HEIGHT);
        bar::progress(canvas, track, part(job.done, job.total), bar_ink(colors, job.tone, job.kind));
    } else {
        write(canvas, middle_baseline(Text::Body, y, ROW_HEIGHT));
    }
}

/// The strip and the rows, each drawn alone when changed.
pub(super) const PARTS: [Part<JobList>; 2] = [
    Part { area: STRIP, is_same: is_same_strip, draw: strip_part },
    Part {
        area: rect(0, LIST_TOP, TOP.0, HINT_BAR.y - LIST_TOP),
        is_same: |before, after| before.rows == after.rows,
        draw: rows,
    },
];

pub(super) fn draw(canvas: &mut Canvas, job_list: &JobList) {
    PARTS.iter().for_each(|part| (part.draw)(canvas, job_list));
}

/// Whether the rows alone differ.
pub(super) fn is_same_frame(before: &JobList, after: &JobList) -> bool {
    before.empty == after.empty
}

fn is_same_strip(before: &JobList, after: &JobList) -> bool {
    (&before.summary, &before.when_done) == (&after.summary, &after.when_done)
}

fn strip_part(canvas: &mut Canvas, job_list: &JobList) {
    let (text, tone) = if job_list.when_done.is_empty() {
        (job_list.summary.as_str(), Tone::Muted)
    } else {
        (job_list.when_done.as_str(), Tone::Warn)
    };
    let note = Note { text, tone, slot: SUMMARY_WIDTH, search: "" };
    let title = canvas.label(Label::StripActivity);
    strip(canvas, ink::ACTIVITY, title, &Pills { list: &[], shift: 0 }, &note, Focus::None);
}

fn rows(canvas: &mut Canvas, job_list: &JobList) {
    let lines = &job_list.rows.rows[..job_list.rows.rows.len().min(JOB_LIST_ROWS)];
    if lines.is_empty() {
        empty(canvas, ROW_HEIGHT, JOB_LIST_ROWS, &job_list.empty);
    }
    let at = columns(canvas);
    let mut y = LIST_TOP;
    for (i, line) in lines.iter().enumerate() {
        y += match line {
            JobLine::Section { name, count } => {
                section(canvas, y, name, *count);
                SECTION_HEIGHT
            }
            JobLine::Job(job) => {
                let is_selected = job_list.rows.cursor == Some(i);
                let band = is_selected.then_some(Band::Raised);
                select::band(canvas, (y, ROW_HEIGHT), band, |canvas| row(canvas, y, job, &at));
                ROW_HEIGHT
            }
        };
    }
    bar::list_thumb(canvas, LIST_TRACK, lines.len(), &job_list.rows);
}

#[cfg(test)]
mod tests {
    use server::time::{DateFormat, Formats, TimeFormat, each_month, format_recent};

    use super::*;
    use crate::lang::Language;

    /// 00:59:59, 12:59:59 and 23:59:59: widest of each half day.
    const LATE: [u64; 3] = [3599, 12 * 3600 + 3599, 23 * 3600 + 3599];

    #[test]
    fn every_completion_time_fits_the_when_slot() {
        for language in Language::ALL.into_iter().chain([Language::PSEUDO]) {
            for day in each_month() {
                for offset in LATE {
                    let at = day + offset;
                    for date in DateFormat::ALL {
                        for time in TimeFormat::ALL {
                            let formats = Formats { date, time };
                            for now in [at, at + server::time::DAY_SECONDS] {
                                let shown = format_recent(at, now, formats, language);
                                assert!(
                                    Text::Detail.width(&shown) <= WHEN_WIDTH,
                                    "{language:?} {shown}: {} > {WHEN_WIDTH}",
                                    Text::Detail.width(&shown)
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
