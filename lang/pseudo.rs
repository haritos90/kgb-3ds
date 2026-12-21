//! A pseudo-language: English made longer and accented, for tests.

use crate::table::{self, FORM_MARK, Table};

/// Its code; no setting offers it.
pub const CODE: &str = "pseudo";
/// How much longer than English each text runs, in letters.
pub const LONGER_PERCENT: usize = 40;
/// Letters and accented ones every face holds.
const ACCENTS: [(char, char); 16] = [
    ('a', 'á'),
    ('c', 'ç'),
    ('e', 'é'),
    ('i', 'í'),
    ('n', 'ñ'),
    ('o', 'ó'),
    ('u', 'ú'),
    ('y', 'ý'),
    ('A', 'Á'),
    ('C', 'Ç'),
    ('E', 'É'),
    ('I', 'Í'),
    ('N', 'Ñ'),
    ('O', 'Ó'),
    ('U', 'Ú'),
    ('Y', 'Ý'),
];
/// What lengthens a text, in turn.
const PADDING: [char; 5] = ['à', 'ë', 'ï', 'õ', 'ü'];

/// `table` with the pseudo-language after its columns.
pub fn added(mut table: Table) -> Table {
    let rule = table.plurals.as_ref().and_then(|rules| rules.first().cloned());
    if let (Some(rules), Some(rule)) = (table.plurals.as_mut(), rule) {
        rules.push(rule);
    }
    table.codes.push(CODE.into());
    table.rows.iter_mut().for_each(|row| {
        let longer = text(&row.texts[0]);
        row.texts.push(longer);
    });
    table
}

/// `english` accented and lengthened; its gaps and forms kept.
pub fn text(english: &str) -> String {
    table::forms(english).map(form).collect::<Vec<_>>().join(&FORM_MARK.to_string())
}

fn form(english: &str) -> String {
    let (mut out, mut letters, mut is_gap) = (String::new(), 0, false);
    for character in english.chars() {
        let accented = ACCENTS
            .iter()
            .find(|(plain, _)| *plain == character && !is_gap)
            .map_or(character, |(_, accented)| *accented);
        letters += usize::from(character.is_alphabetic() && !is_gap);
        is_gap = match character {
            '{' => true,
            '}' => false,
            _ => is_gap,
        };
        out.push(accented);
    }
    out.extend(PADDING.iter().cycle().take((letters * LONGER_PERCENT).div_ceil(100)));
    out
}
