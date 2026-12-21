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
    let Locale { language, .. } = locale;
    if names.len() < 2 || all_fit(names, language) {
        return language.join(Label::ListPair, names);
    }
    // Room kept for the largest count left out.
    let room = NAMES_ROOM - ROUNDING - Text::Value.width(&more("", names.len() - 1, locale));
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
    more(&shown, names.len() - taken, locale)
}

/// Whether all names fit; measuring stops past the room.
fn all_fit(names: &[&str], language: Language) -> bool {
    let mut line = String::new();
    names.iter().all(|name| {
        line = if line.is_empty() { (*name).to_string() } else { language.fill(Label::ListPair, &[&line, name]) };
        Text::Value.width(&line) <= NAMES_ROOM
    })
}

/// `shown`, then how many names were left out.
fn more(shown: &str, count: usize, Locale { language, marks }: Locale) -> String {
    match count {
        0 => shown.to_string(),
        _ => language.fill(Label::NamesAndMore, &[shown, &marks.count(count as u64)]),
    }
}
