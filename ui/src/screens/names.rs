//! A list of names cut to one line.

use super::writing::{clip, squeeze};
use super::{choose, grid, header, prompt, top, unlock};
use crate::font::Cut;
use crate::lang::{Label, Language, Locale};
use crate::text::Text;

/// Room for names in a prompt's heading.
pub const NAMES_ROOM: i32 = 260;
/// Parts measured apart can sum a pixel short.
const ROUNDING: i32 = 1;
/// Most rows a question says a file's new name in.
const NEW_NAME_ROWS: usize = 2;
/// The least room for it, and each step down.
const NEW_NAME_LEAST: i32 = 80;
const NEW_NAME_STEP: usize = 4;
/// Letters of a change that show it.
const CHANGE_LETTERS: usize = 2;
/// Room for each letter kept of the changed word.
const ROOM_PER_KEPT: i32 = 40;

/// Where files are named, each with its own room.
#[derive(Clone, Copy)]
pub enum NameRoom<'a> {
    /// A prompt's heading.
    Heading,
    /// The same, beside a title's icon.
    BesideIcon,
    /// The title over the keys to press.
    Keys,
    /// The value of a question's tick, after this label.
    Tick(&'a str),
    /// The value of a sheet's row.
    Row,
    /// A sheet's title, before this note.
    Title(&'a str),
    /// A sheet's note, across from its title.
    Note,
    /// The title of the top screen's notice.
    Notice,
}

impl NameRoom<'_> {
    /// The heading, narrower when `has_icon`.
    pub fn beside(has_icon: bool) -> Self {
        if has_icon { NameRoom::BesideIcon } else { NameRoom::Heading }
    }

    fn measure(self) -> (Text, i32) {
        match self {
            NameRoom::Heading => (Text::Body, NAMES_ROOM),
            NameRoom::BesideIcon => (Text::Body, NAMES_ROOM - choose::ICON_ROOM),
            NameRoom::Keys => (Text::Title, unlock::ROOM),
            NameRoom::Tick(label) => (Text::Compact, choose::value_room(choose::TICK_ROW, label)),
            NameRoom::Row => (Text::Compact, grid::VALUE_ROOM),
            NameRoom::Title(note) => (Text::Title, header::title_room(note)),
            NameRoom::Note => (Text::Caption, header::NOTE_ROOM),
            NameRoom::Notice => (top::NOTICE.title, top::NOTICE.room),
        }
    }
}

/// Whether `room` holds `text` whole.
pub fn holds(text: &str, room: NameRoom) -> bool {
    let (style, room) = room.measure();
    style.width(text) <= room
}

/// A file's name shortened in its middle, its ending kept.
pub fn file_name(name: &str, room: NameRoom) -> String {
    cut(name, room.measure())
}

/// `label` around files' names, the longest shortened first.
pub fn naming_files(label: Label, names: &[&str], room: NameRoom, language: Language) -> String {
    let (text, room) = room.measure();
    let own = text.width(&language.fill(label, &vec![""; names.len()])) + ROUNDING * names.len() as i32;
    let mut widths: Vec<i32> = names.iter().map(|name| text.width(name)).collect();
    squeeze(&mut widths, room - own);
    let shown = match (names, widths.as_slice()) {
        (&[first, second], &[before, after]) => apart([first, second], [(text, before), (text, after)]).to_vec(),
        _ => names.iter().zip(widths).map(|(name, width)| cut(name, (text, width))).collect(),
    };
    language.fill(label, &shown.iter().map(String::as_str).collect::<Vec<_>>())
}

/// Two files' names, cut so that their difference stays.
pub fn told_apart(names: [&str; 2], rooms: [NameRoom; 2]) -> [String; 2] {
    apart(names, rooms.map(NameRoom::measure))
}

/// A file's old name, then `say` of its new one.
pub fn renaming(names: [&str; 2], room: NameRoom, say: impl Fn(&str) -> String) -> [String; 2] {
    let old = room.measure();
    let said = |room: i32| {
        let [old, new] = apart(names, [old, (Text::Body, room)]);
        [old, say(&new)]
    };
    let widest = NEW_NAME_ROWS as i32 * prompt::ROOM;
    let mut fitting = (NEW_NAME_LEAST..=widest).rev().step_by(NEW_NAME_STEP).map(said);
    fitting.find(|[_, line]| prompt::is_whole(line, NEW_NAME_ROWS)).unwrap_or_else(|| said(widest))
}

/// Both names in their rooms, where they part in sight.
fn apart(names: [&str; 2], rooms: [(Text, i32); 2]) -> [String; 2] {
    let [first, second] = names;
    let start = shared(first.chars(), second.chars());
    let end = shared(first.chars().rev(), second.chars().rev()) + CHANGE_LETTERS;
    let shown = [cut(first, rooms[0]), cut(second, rooms[1])];
    let is_whole = |at: usize| shown[at] == names[at];
    let is_end_told = |at: usize| is_whole(at) || shared(names[at].chars().rev(), shown[at].chars().rev()) >= end;
    if first == second || (is_end_told(0) && is_end_told(1)) {
        return shown;
    }
    let same: usize = first.chars().take(start).map(char::len_utf8).sum();
    let shows_change = |at: usize| shared(names[at].chars(), shown[at].chars()) >= start + CHANGE_LETTERS;
    // A name that starts the other differs at its end.
    let is_start_told = |at: usize| is_whole(at) || names[at].len() == same || shows_change(at);
    [0, 1].map(|at| if is_start_told(at) { shown[at].clone() } else { cut_before(names[at], same, rooms[at]) })
}

/// `name` within `room`, cut before what follows its `same` bytes.
fn cut_before(name: &str, same: usize, (text, room): (Text, i32)) -> String {
    let kept = name[..same].chars().rev().take((room / ROOM_PER_KEPT).max(0) as usize);
    let kept: usize = kept.take_while(|letter| letter.is_alphanumeric()).map(char::len_utf8).sum();
    let (head, rest) = name.split_at(same - kept);
    let mut starts = head.char_indices().rev().map(|(end, _)| format!("{}…{rest}", &head[..end]));
    let whole = starts.find(|shown| text.face().holds(shown, room));
    whole.unwrap_or_else(|| cut(&format!("…{rest}"), (text, room)))
}

/// `name` within `room`, its middle left out.
fn cut(name: &str, (text, room): (Text, i32)) -> String {
    clip(text, name, room, Cut::Middle).into_owned()
}

/// How many letters both share before they part.
fn shared(first: impl Iterator<Item = char>, second: impl Iterator<Item = char>) -> usize {
    first.zip(second).take_while(|(first, second)| first == second).count()
}

/// Names for a prompt's heading; one alone keeps its ending.
pub fn listed_files(names: &[&str], locale: Locale) -> String {
    match names {
        [only] => file_name(only, NameRoom::Heading),
        _ => listed(names, locale),
    }
}

/// Names joined by commas; what does not fit is counted.
pub fn listed(names: &[&str], locale: Locale) -> String {
    listed_in(NAMES_ROOM, names, names.len(), locale)
}

/// The first `names` of `count` in one line.
pub fn listed_first(names: &[&str], count: usize, locale: Locale) -> String {
    listed_in(NAMES_ROOM, names, count, locale)
}

/// The line `label` naming `names`, the first of `count`.
pub fn naming(label: Label, names: &[&str], count: usize, locale: Locale) -> String {
    let line = |names: &str| locale.language.counted_with(label, count, &[names]);
    let room = label.px() - Text::Body.width(&line("")) - ROUNDING;
    match names {
        [only] if count == 1 => line(&Text::Value.face().fit(only, room, Cut::Middle)),
        _ => line(&listed_in(room, names, count, locale)),
    }
}

/// Every name, for as many rows as they take.
pub fn listed_all(names: &[&str], language: Language) -> String {
    let fit = |name: &&str| Text::Body.face().fit(name, NAMES_ROOM, Cut::Middle);
    language.join(Label::ListPair, &names.iter().map(fit).collect::<Vec<_>>())
}

/// The line `label` with every one of `names`.
pub fn naming_all(label: Label, names: &[&str], language: Language) -> String {
    language.counted_with(label, names.len(), &[&listed_all(names, language)])
}

/// The first names of `count` that `room` holds.
fn listed_in(room: i32, names: &[&str], count: usize, locale: Locale) -> String {
    let Locale { language, .. } = locale;
    let is_whole = names.len() == count;
    if names.is_empty() || (is_whole && (count < 2 || all_fit(room, names, language))) {
        return language.join(Label::ListPair, names);
    }
    // Room kept for the largest count left out.
    let room = room - ROUNDING - Text::Value.width(&more("", count - 1, locale));
    let mut shown = Text::Value.face().fit(names[0], room, Cut::Middle);
    let mut taken = 1;
    for name in &names[1..] {
        let longer = language.fill(Label::ListPair, &[&shown, name]);
        if Text::Value.width(&longer) > room {
            break;
        }
        shown = longer;
        taken += 1;
    }
    more(&shown, count - taken, locale)
}

/// Whether all names fit; measuring stops past the room.
fn all_fit(room: i32, names: &[&str], language: Language) -> bool {
    let mut line = String::new();
    names.iter().all(|name| {
        line = if line.is_empty() { (*name).to_string() } else { language.fill(Label::ListPair, &[&line, name]) };
        Text::Value.width(&line) <= room
    })
}

/// `shown`, then how many names were left out.
fn more(shown: &str, count: usize, Locale { language, marks }: Locale) -> String {
    match count {
        0 => shown.to_string(),
        _ => language.fill(Label::NamesAndMore, &[shown, &marks.count(count as u64)]),
    }
}
