//! A list of names cut to one line.

use crate::font::Cut;
use crate::lang::{Label, Language, Locale};
use crate::text::Text;

/// Room for names in a prompt's heading.
pub const NAMES_ROOM: i32 = 260;
/// Parts measured apart can sum a pixel short.
const ROUNDING: i32 = 1;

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
