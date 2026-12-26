//! A list of names cut to one line.

use super::writing::{clip, squeeze};
use super::{choose, header, top, unlock};
use crate::font::Cut;
use crate::lang::{Label, Language, Locale};
use crate::text::Text;

/// Room for names in a prompt's heading.
pub const NAMES_ROOM: i32 = 260;
/// Parts measured apart can sum a pixel short.
const ROUNDING: i32 = 1;

/// Where files are named, each with its own room.
#[derive(Clone, Copy)]
pub enum NameRoom<'a> {
    /// A prompt's heading.
    Heading,
    /// The same, beside a title's icon.
    BesideIcon,
    /// The title over the keys to press.
    Keys,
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
            NameRoom::Title(note) => (Text::Title, header::title_room(note)),
            NameRoom::Note => (Text::Caption, header::NOTE_ROOM),
            NameRoom::Notice => (top::NOTICE.title, top::NOTICE.room),
        }
    }
}

/// A file's name shortened in its middle, its ending kept.
pub fn file_name(name: &str, room: NameRoom) -> String {
    let (text, room) = room.measure();
    clip(text, name, room, Cut::Middle).into_owned()
}

/// `label` around files' names, the longest shortened first.
pub fn naming_files(label: Label, names: &[&str], room: NameRoom, language: Language) -> String {
    let (text, room) = room.measure();
    let own = text.width(&language.fill(label, &vec![""; names.len()])) + ROUNDING * names.len() as i32;
    let mut widths: Vec<i32> = names.iter().map(|name| text.width(name)).collect();
    squeeze(&mut widths, room - own);
    let shown: Vec<_> = names.iter().zip(widths).map(|(name, width)| clip(text, name, width, Cut::Middle)).collect();
    language.fill(label, &shown.iter().map(AsRef::as_ref).collect::<Vec<_>>())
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
