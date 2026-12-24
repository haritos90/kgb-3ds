//! Text in its room: baselines, shortening, drawing.

use std::borrow::Cow;

use super::measure::TEXT_GAP;
use super::parts::Rect;
use crate::canvas::{Canvas, note_shortened};
use crate::font::{Cut, Face};
use crate::text::{Pen, Style, Text};

/// The widest log time; digits share one advance.
const TIME_SAMPLE: &str = "00:00:00";

/// Room a log line's time takes before its text.
pub(super) fn time_room() -> i32 {
    Text::Caption.width(TIME_SAMPLE) + TEXT_GAP
}

/// Ascent less descent, in whole pixels.
fn lift(face: &Face) -> i32 {
    face.ascent - (face.size_px * 2415 + 5000) / 10000
}

/// The CSS baseline of a line box starting at `y`.
pub(super) fn below(style: impl Style, y: i32) -> i32 {
    let face = style.face();
    y + (face.size_px * 115 + lift(face) * 100 + 100) / 200
}

/// Baseline of a line centred in `h` pixels below `y`.
pub(super) fn middle_baseline(style: impl Style, y: i32, h: i32) -> i32 {
    centred(style.face(), y, h)
}

fn centred(face: &Face, y: i32, h: i32) -> i32 {
    y + (h + lift(face) + 1) / 2
}

/// Shortens `text` to `max` pixels; empty when nothing fits.
pub(super) fn clip(style: impl Style, text: &str, max: i32, cut: Cut) -> Cow<'_, str> {
    clip_in(style.face(), text, max, cut)
}

fn clip_in<'a>(face: &Face, text: &'a str, max: i32, cut: Cut) -> Cow<'a, str> {
    if face.width(text) <= max {
        Cow::Borrowed(text)
    } else if max < face.width("…") {
        note_shortened(text, "");
        Cow::Borrowed("")
    } else {
        Cow::Owned(face.fit(text, max, cut))
    }
}

/// What a cut start leaves in front.
const CUT_MARK: &str = "…";

/// A path in its two inks: folders dim, name bright.
pub(super) struct PathParts<'a> {
    pub folders: Cow<'a, str>,
    pub name: Cow<'a, str>,
}

impl PathParts<'_> {
    fn width(&self, face: &Face) -> i32 {
        face.width(&self.folders) + face.width(&self.name)
    }

    pub(super) fn into_owned(self) -> PathParts<'static> {
        PathParts { folders: Cow::Owned(self.folders.into_owned()), name: Cow::Owned(self.name.into_owned()) }
    }
}

/// The path whole, else a cut mark and its tail.
pub(super) fn path_tail<'a>(style: impl Style, folders: &'a str, name: &'a str, max: i32) -> PathParts<'a> {
    let face = style.face();
    let whole = PathParts { folders: Cow::Borrowed(folders), name: Cow::Borrowed(name) };
    if whole.width(face) <= max {
        return whole;
    }
    let nothing = PathParts { folders: Cow::Borrowed(""), name: Cow::Borrowed("") };
    let shown = tail_start(face, folders, name, max).map_or(nothing, |start| tail_from(folders, name, start));
    // The name once the cut reaches it, else the folders.
    note_shortened(if shown.name.len() < name.len() { name } else { folders }, &shown.folders);
    shown
}

/// `path` whole, else a mark and its tail, as text.
pub(super) fn path_ending(style: impl Style, path: &str, max: i32) -> String {
    if style.face().width(path) <= max {
        return path.to_string();
    }
    // Parts round apart; the joined text may be wider.
    let shown = path_tail(style, "", path, max - 1);
    format!("{}{}", shown.folders, shown.name)
}

/// The byte where the longest fitting tail starts.
fn tail_start(face: &Face, folders: &str, name: &str, max: i32) -> Option<usize> {
    let starts = folders.char_indices().map(|(at, _)| at);
    let starts =
        starts.chain(name.char_indices().map(|(at, _)| folders.len() + at)).chain([folders.len() + name.len()]);
    let mut dim = String::new();
    // Characters join from the last until one would not fit.
    let mut fits = |start: usize| {
        dim.clear();
        dim.push_str(CUT_MARK);
        dim.push_str(folders.get(start..).unwrap_or_default());
        face.width(&dim) + face.width(&name[start.saturating_sub(folders.len())..]) <= max
    };
    starts.rev().take_while(|start| fits(*start)).last()
}

/// The tail from byte `start`, behind the cut mark.
fn tail_from<'a>(folders: &'a str, name: &'a str, start: usize) -> PathParts<'a> {
    match start.checked_sub(folders.len()) {
        Some(at) => PathParts { folders: Cow::Borrowed(CUT_MARK), name: Cow::Borrowed(&name[at..]) },
        None => {
            PathParts { folders: Cow::Owned(format!("{CUT_MARK}{}", &folders[start..])), name: Cow::Borrowed(name) }
        }
    }
}

/// A link's host by its end, `/`, then `name`.
pub(super) fn link_row(style: Text, host: &str, name: &str, max: i32) -> String {
    let tail = |room: i32| {
        let PathParts { folders, name } = path_tail(style, host, "", room);
        format!("{folders}{name}")
    };
    if name.is_empty() {
        return tail(max);
    }
    // The host keeps at least two thirds of the row.
    let named = format!("/{name}");
    let host = tail(max - style.width(&named).min(max / 3));
    let name = clip(style, name, max - style.width(&host) - style.width("/"), Cut::Middle);
    format!("{host}/{name}")
}

/// `text`, cut to half of `max` at most, then `tail`.
pub(super) fn clip_with_tail<'a>(style: impl Style, text: &'a str, tail: &'a str, max: i32, cut: Cut) -> Cow<'a, str> {
    tailed(style.face(), text, tail, max, cut)
}

fn tailed<'a>(face: &Face, text: &'a str, tail: &'a str, max: i32, cut: Cut) -> Cow<'a, str> {
    if tail.is_empty() {
        return clip_in(face, text, max, cut);
    }
    let whole = format!("{text} {tail}");
    if face.width(&whole) <= max {
        return Cow::Owned(whole);
    }
    let tail = format!(" {tail}");
    let head = clip_in(face, text, (max - face.width(&tail)).max(max / 2), Cut::End);
    let tail = clip_in(face, &tail, max - face.width(&head), Cut::End);
    Cow::Owned(format!("{head}{tail}"))
}

/// `text`, or `smaller` where `label` in `text` passes `max`.
pub(super) fn text_within(label: &str, max: i32, text: Text, smaller: Text) -> Text {
    if text.width(label) <= max { text } else { smaller }
}

/// Draws `s` within `max` pixels from `x`; returns the end.
pub(super) fn put(canvas: &mut Canvas, style: impl Style, x: i32, base: i32, max: i32, text: &str) -> i32 {
    put_cut(canvas, style, (x, base, max), text, Cut::End)
}

/// Like `put`, with `cut` choosing what a clip keeps.
pub(super) fn put_cut(
    canvas: &mut Canvas,
    style: impl Style,
    (x, base, max): (i32, i32, i32),
    text: &str,
    cut: Cut,
) -> i32 {
    let pen = style.pen(canvas.palette);
    canvas.text(pen, x, base, &clip_in(pen.face(), text, max, cut))
}

/// Draws `text` ending at `right`; returns the start.
pub(super) fn put_right(canvas: &mut Canvas, style: impl Style, right: i32, base: i32, max: i32, text: &str) -> i32 {
    put_right_in(canvas, style.pen(canvas.palette), right, base, max, text)
}

fn put_right_in(canvas: &mut Canvas, pen: Pen, right: i32, base: i32, max: i32, text: &str) -> i32 {
    canvas.text_right(pen, right, base, &clip_in(pen.face(), text, max, Cut::End))
}

/// Draws `text` in the middle of `rect`.
pub(super) fn put_mid(canvas: &mut Canvas, style: impl Style, rect: Rect, text: &str) {
    put_mid_in(canvas, style.pen(canvas.palette), rect, text);
}

fn put_mid_in(canvas: &mut Canvas, pen: Pen, rect: Rect, text: &str) {
    let face = pen.face();
    let text = clip_in(face, text, rect.w, Cut::End);
    canvas.text(pen, rect.x + (rect.w - face.width(&text)) / 2, centred(face, rect.y, rect.h), &text);
}

/// Narrows the widest of `widths` until all fit `room`.
pub(super) fn squeeze(widths: &mut [i32], room: i32) {
    while widths.iter().sum::<i32>() > room {
        let Some(widest) = widths.iter_mut().max_by_key(|w| **w).filter(|w| **w > 0) else { break };
        *widest -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::TITLE;

    /// What drawing `folders` then `name` takes, each alone.
    fn drawn_width(folders: &str, name: &str) -> i32 {
        Text::Body.width(folders) + Text::Body.width(name)
    }

    #[test]
    fn a_cut_path_is_the_mark_and_its_last_characters_and_one_more_would_not_fit() {
        let paths = [
            ("/DCIM/Trips/2026/Coast Weekend/", "Harbor Trip.mp4"),
            ("/", "A name far too long to share a line with anything else at all.bin"),
            ("/Музыка/Альбомы/Лунный сад/", "Прогулка по набережной.mp3"),
            ("", "Harbor Trip.mp4"),
        ];
        for (folders, name) in paths {
            let path = format!("{folders}{name}");
            let whole = drawn_width(folders, name);
            for max in 0..=whole {
                let shown = path_tail(Text::Body, folders, name, max);
                let text = format!("{}{}", shown.folders, shown.name);
                assert!(drawn_width(&shown.folders, &shown.name) <= max, "{text} in {max}");
                if max == whole {
                    assert_eq!(text, path);
                    continue;
                }
                let Some(tail) = text.strip_prefix(CUT_MARK) else {
                    assert!(text.is_empty() && Text::Body.width(CUT_MARK) > max, "{text:?} in {max}");
                    continue;
                };
                assert!(path.ends_with(tail), "{text} is no tail of {path}");
                let longer = &path[path[..path.len() - tail.len()].char_indices().last().map_or(0, |(at, _)| at)..];
                let (dim, bright) = longer.split_at(longer.len().saturating_sub(name.len()));
                let (dim, bright) =
                    if dim.is_empty() { (CUT_MARK.to_string(), longer) } else { (format!("{CUT_MARK}{dim}"), bright) };
                assert!(drawn_width(&dim, bright) > max, "one more character fits {max}: {dim}{bright}");
            }
        }
    }

    #[test]
    fn a_version_stays_whole_while_the_name_is_cut() {
        let (name, version) = ("The Harbor Lights: Lantern of Dusk 3D", "1.0.0 → 1.2.0");
        assert_eq!(clip_with_tail(Text::Title, name, version, 2000, Cut::Middle), format!("{name} {version}"));
        let max = 2 * TITLE.width(version) + 20;
        let cut = clip_with_tail(Text::Title, name, version, max, Cut::Middle);
        assert!(cut.starts_with("The Harb") && cut.ends_with(" 1.0.0 → 1.2.0") && cut.contains('…'), "{cut}");
        assert!(TITLE.width(&cut) <= max);
        // Without room for both, the name keeps half of it.
        for max in TITLE.width("The H…")..260 {
            let cut = clip_with_tail(Text::Title, name, version, max, Cut::Middle);
            let half = clip(Text::Title, name, max / 2, Cut::End);
            assert!(cut.starts_with(half.trim_end_matches('…')) && TITLE.width(&cut) <= max, "{cut} in {max}");
            assert!(cut.ends_with(version) || TITLE.width(version) > max / 2 - TITLE.width(" "), "{cut} in {max}");
        }
        // A name alone is cut in the middle.
        let alone = clip_with_tail(Text::Title, name, "", 120, Cut::Middle);
        assert!(alone.starts_with("The") && alone.ends_with("3D"), "{alone}");
    }
}
