//! The top screen: status, the selected item's detail, hints.

use super::bar;
use super::card::{FACT_TITLE_TOP, GAUGE_WIDTH, fact, gauges, panel};
use super::files;
use super::key_line::{has_key_line, hints};
use super::measure::{
    CARD_PADDING, CARD_TEXT_LEFT, CARD_TEXT_RIGHT, CARD_TRACK, COLUMN_GAP, MARGIN, STATUS_HEIGHT, TEXT_GAP, TIGHT_GAP,
    TOP_CARD,
};
use super::notice::{self, Frame};
use super::parts::{Rect, rect};
use super::writing::{below, clip, middle_baseline, path_ending, put, put_mid, put_right, time_room};
use super::{LOG_ROWS, LOG_WINDOW, TOP};
use crate::canvas::{Canvas, note_dropped};
use crate::font::Cut;
use crate::lang::Label;
use crate::model::{DebugInfo, Held, LogLine, LogLines, Notice, Pair, Panel, SettingHelp, Speed, Top, TopScreen};
use crate::slide::Rows;
use crate::text::Text;

/// A notice: its title, lines and bar.
const NOTICE: Frame = Frame {
    title: Text::Display,
    title_top: 66,
    lines_top: 108,
    middle: TOP.0 / 2,
    room: 360,
    bar: rect(40, 164, 320, bar::THICK),
};
/// A setting: its padding and the tops of its lines.
const SETTING_PADDING: i32 = 14;
const SETTING_LEFT: i32 = TOP_CARD.x + SETTING_PADDING;
const SETTING_ROOM: i32 = TOP_CARD.w - 2 * SETTING_PADDING;
const GROUP_TOP: i32 = 36;
const NAME_TOP: i32 = 58;
const DEFAULT_TOP: i32 = 85;
const PREVIEW_TOP: i32 = 107;
/// A smaller preview centres in this height.
const PREVIEW_HEIGHT: i32 = 28;
/// A setting's `Last` line, under its value.
const LAST_TOP: i32 = 143;
/// A note's first line top, and its line count.
const NOTE_TOP: i32 = 146;
const NOTE_LINES: usize = 4;
/// A longer note starts higher, in the card's spare room.
const NOTE_SPARE: i32 = 7;
/// Under a `Last` line a note starts here.
const NOTE_AFTER_LAST_TOP: i32 = 160;
/// The card's padding under a note.
const NOTE_FOOT: i32 = 6;
/// The log's lines: the first baseline, where part lines clip.
const LOG_BASELINE: i32 = 39;
const LOG_AREA: Rect = rect(CARD_TEXT_LEFT, 29, 368, LOG_ROWS as i32 * LOG_WINDOW.pitch);
/// Glyphs may reach this far past their line's place.
const LOG_OVERHANG: i32 = 3;
/// System: four cards of four readings, two by two.
const SYSTEM_CARDS: usize = 4;
const SYSTEM_ROWS: usize = 4;
const SYSTEM_PITCH: i32 = 98;
/// Debug: the speed tests, then the transfer facts.
const SPEED_CARD: Rect = rect(MARGIN, TOP_CARD.y, TOP_CARD.w, 92);
const SPEED_TESTS: usize = 2;
const TEST_LABEL_TOP: i32 = 57;
const TEST_VALUE_TOP: i32 = 71;
const TEST_LABEL_ROOM: i32 = 160;
const TEST_VALUE_ROOM: i32 = 110;
const TEST_UNIT_ROOM: i32 = 50;
const TEST_GAP: i32 = 22;
const TRANSFER_CARD: Rect = rect(MARGIN, 122, TOP_CARD.w, 94);
const TRANSFER_TITLE_TOP: i32 = 132;
const TRANSFER_FACTS: usize = 6;
const TRANSFER_COLUMNS: i32 = 3;
/// Column pitch, in tenths of a pixel.
const TRANSFER_PITCH_TENTHS: i32 = 1247;
const TRANSFER_TOP: i32 = 149;
const TRANSFER_ROW_PITCH: i32 = 30;
const TRANSFER_ROOM: i32 = 110;
const TRANSFER_DROP: i32 = 14;

pub fn draw_top(canvas: &mut Canvas, top_screen: &TopScreen) {
    canvas.holding(top_screen.held.map(Held::Key), |canvas| whole(canvas, top_screen));
}

/// Pictures and the camera cover the status bar.
pub fn has_status_bar(top_screen: &TopScreen) -> bool {
    !matches!(top_screen.body, Top::Picture(_) | Top::Scan(_))
}

/// Rows a tab slide keeps: the bar both pictures show.
pub fn slide_kept_top(was_barred: bool, top_screen: &TopScreen) -> Rows {
    if was_barred && has_status_bar(top_screen) { Rows { top: 0, bottom: STATUS_HEIGHT } } else { Rows::NONE }
}

/// The body, the status bar and the key line.
fn whole(canvas: &mut Canvas, top_screen: &TopScreen) {
    let colors = canvas.palette;
    // A picture of the whole screen leaves nothing to clear.
    let is_covered = match &top_screen.body {
        Top::Picture(rows) => rows.len() >= (TOP.0 * TOP.1) as usize,
        Top::Scan(_) => true,
        _ => false,
    };
    if !is_covered {
        canvas.clear(colors.surface);
    }
    match &top_screen.body {
        Top::Picture(rows) => return picture(canvas, rows, top_screen),
        Top::Scan(viewfinder) => return super::scan::top(canvas, viewfinder),
        Top::Home(h) => super::home_top::draw(canvas, h),
        Top::System(panels) => system(canvas, panels),
        Top::Setting(setting_help) => setting(canvas, setting_help),
        Top::Code(timer) => super::code::draw(canvas, *timer),
        Top::Debug(debug_info) => debug(canvas, debug_info),
        Top::Log(log_lines) => log(canvas, log_lines),
        Top::Notice(n) => notice(canvas, n),
        Top::Reader(n) => super::reader::top(canvas, n),
        Top::Files(file_list) => files::list(canvas, file_list),
        Top::Titles(title_list) => super::title_list::draw(canvas, title_list),
        Top::Store(store_list) => super::store_list::draw(canvas, store_list),
        Top::AddedStore(added_list) => super::store_list::added(canvas, added_list),
        Top::Tickets(ticket_list) => super::ticket_list::draw(canvas, ticket_list),
        Top::Text(text_page) => super::pager::text(canvas, text_page),
        Top::Properties(rows) => super::pager::properties(canvas, rows),
        Top::Dump(page) => super::pager::dump(canvas, page),
        Top::Jobs(job_list) => super::job_list::draw(canvas, job_list),
        Top::Facts(facts) => super::diag::facts(canvas, facts),
        Top::Monitor(monitor) => super::diag::monitor(canvas, monitor),
        Top::Pad(pad) => super::diag::pad_top(canvas, pad),
        Top::Readings(readings) => super::clocks::readings(canvas, readings),
        Top::Setup(setup_question) => super::setup::top(canvas, setup_question),
        Top::FontTest => super::font_test::draw(canvas),
        Top::Editor(page) => super::editor::draw(canvas, page),
        Top::Playing(playing) => super::playing::top(canvas, playing),
    }
    super::status_bar::draw(canvas, &top_screen.status);
    if let Top::Editor(page) = &top_screen.body {
        super::editor::vim_line(canvas, page);
    }
    if has_key_line(&top_screen.body) {
        hints(canvas, &top_screen.hints, (top_screen.has_tabs, top_screen.screenshot));
    }
}

/// A picture shows nothing else; a window leaves the line.
fn picture(canvas: &mut Canvas, rows: &[u16], top_screen: &TopScreen) {
    canvas.blit(0, 0, TOP.0, rows);
    if rows.len() < (TOP.0 * TOP.1) as usize {
        hints(canvas, &top_screen.hints, (top_screen.has_tabs, top_screen.screenshot));
    }
}

/// A message alone; its buttons are on the other screen.
fn notice(canvas: &mut Canvas, n: &Notice) {
    panel(canvas, TOP_CARD);
    notice::texts(canvas, n, &NOTICE);
}

/// A log line: time muted, text in its kind's colour.
pub(super) fn log_line(canvas: &mut Canvas, y: i32, right: i32, line: &LogLine) {
    let colors = canvas.palette;
    let left = CARD_TEXT_LEFT;
    let x = if line.time.is_empty() { left } else { left + time_room() };
    canvas.text(Text::Caption, left, y, &line.time);
    let text = line.text(canvas.language);
    // Cut in the middle: the outcome is at the end.
    canvas.text(Text::Detail.inked(colors.tone(line.tone)), x, y, &clip(Text::Caption, &text, right - x, Cut::Middle));
}

/// The whole log, scrolled in pixels; part lines clip.
fn log(canvas: &mut Canvas, log: &LogLines) {
    panel(canvas, TOP_CARD);
    if log.lines.rows.is_empty() {
        put_mid(canvas, Text::Empty, TOP_CARD, canvas.label(Label::EmptyNoLogLines));
    }
    log_lines(canvas, log, LOG_AREA);
    log_thumb(canvas, log);
}

/// How far the log has scrolled, in pixels.
fn log_offset(log_lines: &LogLines) -> i32 {
    log_lines.lines.first as i32 * LOG_WINDOW.pitch + log_lines.shift
}

/// The lines whose place meets `strip`, clipped to it.
fn log_lines(canvas: &mut Canvas, log_lines: &LogLines, strip: Rect) {
    let pitch = LOG_WINDOW.pitch;
    let place = |i: usize| LOG_AREA.y + i as i32 * pitch - log_lines.shift;
    let meets = |i: &usize| place(*i) < strip.bottom() + LOG_OVERHANG && place(*i) + pitch + LOG_OVERHANG > strip.y;
    canvas.clipped(strip.x, strip.y, strip.w, strip.h, |canvas| {
        for (i, line) in log_lines.lines.rows.iter().enumerate().take(LOG_ROWS + 1).filter(|(i, _)| meets(i)) {
            log_line(canvas, LOG_BASELINE + i as i32 * pitch - log_lines.shift, CARD_TEXT_RIGHT, line);
        }
    });
}

fn log_thumb(canvas: &mut Canvas, log_lines: &LogLines) {
    let total = log_lines.lines.total;
    bar::card_thumb(
        canvas,
        CARD_TRACK,
        (LOG_ROWS, total),
        (i64::from(log_offset(log_lines)), i64::from(LOG_WINDOW.end(total))),
    );
}

/// Moves the log's pixels; draws only lines scrolled in.
pub(super) fn redraw_log(canvas: &mut Canvas, before: &LogLines, after: &LogLines) -> bool {
    let by = log_offset(after) - log_offset(before);
    let is_full = |log_lines: &LogLines| log_lines.lines.rows.len() == LOG_ROWS + usize::from(log_lines.shift > 0);
    let is_shift = by != 0 && by.abs() < LOG_AREA.h && is_full(before) && is_full(after);
    if !is_shift || !is_same_overlap(before, after) {
        return false;
    }
    let area = LOG_AREA;
    canvas.shift_up(area.x, area.y, area.w, area.h, by);
    let strip = if by > 0 { rect(area.x, area.bottom() - by, area.w, by) } else { rect(area.x, area.y, area.w, -by) };
    let panel_ink = canvas.palette.panel;
    canvas.rect(strip.x, strip.y, strip.w, strip.h, panel_ink);
    log_lines(canvas, after, strip);
    canvas.rect(CARD_TRACK.x, CARD_TRACK.y, CARD_TRACK.w, CARD_TRACK.h, panel_ink);
    log_thumb(canvas, after);
    true
}

/// Whether lines in both views are the same lines.
fn is_same_overlap(before: &LogLines, after: &LogLines) -> bool {
    let (before_lines, after_lines) = (&before.lines, &after.lines);
    let from = before_lines.first.max(after_lines.first);
    let to = (before_lines.first + before_lines.rows.len()).min(after_lines.first + after_lines.rows.len());
    (from..to).all(|i| before_lines.rows[i - before_lines.first] == after_lines.rows[i - after_lines.first])
}
/// Where the `i`th System card lies, two by two.
fn system_card(i: usize) -> Rect {
    let (column, row) = (i as i32 % 2, i as i32 / 2);
    rect(MARGIN + column * (GAUGE_WIDTH + MARGIN), TOP_CARD.y + row * SYSTEM_PITCH, GAUGE_WIDTH, SYSTEM_PITCH)
}

/// Four groups of readings, two by two.
fn system(canvas: &mut Canvas, panels: &[Panel]) {
    for (i, panel) in panels.iter().take(SYSTEM_CARDS).enumerate() {
        let card = system_card(i);
        gauges(canvas, card.x, card.y, panel, SYSTEM_ROWS);
    }
}

/// System cards drawn alone; none when their number changed.
pub(super) fn changed_cards(before: &[Panel], after: &[Panel]) -> Option<Vec<Rect>> {
    let changed = before
        .iter()
        .zip(after)
        .take(SYSTEM_CARDS)
        .enumerate()
        .filter(|(_, (old_panel, new_panel))| old_panel != new_panel);
    (before.len() == after.len()).then(|| changed.map(|(i, _)| system_card(i)).collect())
}

fn setting(canvas: &mut Canvas, setting_help: &SettingHelp) {
    panel(canvas, TOP_CARD);
    put(canvas, Text::Caption, SETTING_LEFT, below(Text::Caption, GROUP_TOP), SETTING_ROOM, &setting_help.group);
    put(canvas, Text::Title, SETTING_LEFT, below(Text::Title, NAME_TOP), SETTING_ROOM, &setting_help.name);
    if let Some(needs) = &setting_help.needs {
        labelled(canvas, DEFAULT_TOP, Label::SettingRequires, needs);
    } else if let Some(default) = &setting_help.default {
        labelled(canvas, DEFAULT_TOP, Label::SettingDefault, default);
    }
    if Text::Display.width(&setting_help.preview) <= SETTING_ROOM {
        canvas.text(Text::Display, SETTING_LEFT, below(Text::Display, PREVIEW_TOP), &setting_help.preview);
    } else {
        let base = middle_baseline(Text::Title, PREVIEW_TOP, PREVIEW_HEIGHT);
        let preview = &setting_help.preview;
        let shown =
            if setting_help.is_path { path_ending(Text::Title, preview, SETTING_ROOM) } else { preview.clone() };
        put(canvas, Text::Title, SETTING_LEFT, base, SETTING_ROOM, &shown);
    }
    // The values are chips on the touch screen.
    if let Some(last) = &setting_help.last {
        labelled(canvas, LAST_TOP, Label::SettingLast, last);
    }
    if let Some(note) = &setting_help.note {
        setting_note(canvas, note, setting_help.last.is_some());
    }
}

/// A note's lines; any past the card's foot are dropped.
fn setting_note(canvas: &mut Canvas, note: &str, is_under_last: bool) {
    let face = Text::Caption.face();
    let lines = face.wrap(note, SETTING_ROOM);
    let first = match (is_under_last, lines.len() > NOTE_LINES) {
        (true, _) => NOTE_AFTER_LAST_TOP,
        (false, true) => NOTE_TOP - NOTE_SPARE,
        (false, false) => NOTE_TOP,
    };
    for (i, line) in lines.iter().enumerate() {
        let top = first + i as i32 * face.line;
        if top + face.line <= TOP_CARD.bottom() - NOTE_FOOT {
            put(canvas, Text::Caption, SETTING_LEFT, below(Text::Caption, top), SETTING_ROOM, line);
        } else {
            note_dropped(face, SETTING_LEFT, below(Text::Caption, top), line);
        }
    }
}

/// A muted label and its value on one card line.
fn labelled(canvas: &mut Canvas, top: i32, label: Label, value: &str) {
    let x = canvas.text(Text::Caption, SETTING_LEFT, below(Text::Caption, top), canvas.label(label)) + TEXT_GAP;
    put(canvas, Text::Detail, x, below(Text::Caption, top), SETTING_LEFT + SETTING_ROOM - x, value);
}

fn debug(canvas: &mut Canvas, debug_info: &DebugInfo) {
    let colors = canvas.palette;
    let (left, right) = (TOP_CARD.x + CARD_PADDING, TOP_CARD.right() - CARD_PADDING);
    panel(canvas, SPEED_CARD);
    let title = below(Text::Caption, FACT_TITLE_TOP);
    let x = canvas.text(Text::Caption, left, title, canvas.label(Label::DebugSpeedTest));
    put_right(canvas, Text::Caption, right, title, right - COLUMN_GAP - x, &debug_info.note);
    let mut x = left;
    for Speed { label, value, unit } in debug_info.tests.iter().take(SPEED_TESTS) {
        let label = put(canvas, Text::Caption, x, below(Text::Caption, TEST_LABEL_TOP), TEST_LABEL_ROOM, label);
        let base = below(Text::Display, TEST_VALUE_TOP);
        let value = put(canvas, Text::Display, x, base, TEST_VALUE_ROOM, value);
        let unit = put(canvas, Text::Caption, value + TIGHT_GAP, base, TEST_UNIT_ROOM, unit);
        x = label.max(unit) + TEST_GAP;
    }

    panel(canvas, TRANSFER_CARD);
    canvas.text(Text::Caption, left, below(Text::Caption, TRANSFER_TITLE_TOP), canvas.label(Label::DebugTransfer));
    // Rows packed to stay inside the card.
    for (i, Pair { label, value }) in debug_info.facts.iter().take(TRANSFER_FACTS).enumerate() {
        let (column, row) = (i as i32 % TRANSFER_COLUMNS, i as i32 / TRANSFER_COLUMNS);
        let at = (left + column * TRANSFER_PITCH_TENTHS / 10, TRANSFER_TOP + row * TRANSFER_ROW_PITCH, TRANSFER_ROOM);
        fact(canvas, at, TRANSFER_DROP, (label, value), colors.text);
    }
}
