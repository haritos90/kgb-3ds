//! Debug facts read from the console's logs and codes.

use lang::{Label, Language};

use crate::version::Version;

/// Stands in for a code no list names.
const NO_NAME: &str = "--";
pub const MODELS: [&str; 6] = ["CTR", "SPR", "KTR", "FTR", "RED", "JAN"];
/// The console's system languages, by their code.
pub const LANGUAGES: [Label; 12] = [
    Label::DiagLanguageJapanese,
    Label::DiagLanguageEnglish,
    Label::DiagLanguageFrench,
    Label::DiagLanguageGerman,
    Label::DiagLanguageItalian,
    Label::DiagLanguageSpanish,
    Label::DiagLanguageSimplifiedChinese,
    Label::DiagLanguageKorean,
    Label::DiagLanguageDutch,
    Label::DiagLanguagePortuguese,
    Label::DiagLanguageRussian,
    Label::DiagLanguageTraditionalChinese,
];
/// Sound output modes, by their code.
pub const SOUND: [Label; 3] = [Label::DiagSoundMono, Label::DiagSoundStereo, Label::DiagSoundSurround];

/// The entry of a list, or a dash.
pub fn name(list: &[&str], index: u8) -> String {
    list.get(index as usize).copied().unwrap_or(NO_NAME).to_string()
}

/// A list's row in `language`, or a dash.
pub fn word(list: &[Label], index: u8, language: Language) -> String {
    list.get(index as usize).map_or(NO_NAME, |label| language.text(*label)).to_string()
}

pub fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    let length = text[from..].find(end)?;
    Some(&text[from..from + length])
}

/// The system version a console shipped with.
pub fn initial_version(log: &str) -> Option<String> {
    let cup = between(log, "cup:", " preInstall:").or_else(|| between(log, "cup:", ","))?;
    let nup = between(log, "nup:", " cup:")?;
    Some(format!("{}-{}", cup.trim(), nup.trim()).chars().take(10).collect())
}

/// The date a console was made, from its inspection log.
pub fn made(log: &str) -> Option<String> {
    let date: String = between(log, "CommentUpdated=", "\n")?.trim().chars().take(10).collect();
    (!date.is_empty()).then_some(date)
}

/// The digit printed after a serial number on the console.
pub fn check_digit(serial: &str) -> u32 {
    let (mut odd, mut even) = (0, 0);
    for (i, digit) in serial.chars().filter_map(|character| character.to_digit(10)).enumerate() {
        if i % 2 == 0 {
            odd += digit;
        } else {
            even += digit;
        }
    }
    (10 - (3 * even + odd) % 10) % 10
}

/// A screen's panel from its vendor code: JDI or Sharp.
pub fn panel(vendor: u8) -> &'static str {
    match vendor {
        0x1 => "IPS",
        0xC => "TN",
        _ => "--",
    }
}

/// A version word as major, minor and revision.
pub fn version(word: u32) -> String {
    let Version { major, minor, micro } = Version::of_system(word);
    format!("{major}.{minor}-{micro}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_give_the_first_version_and_the_date() {
        let product =
            "0001 2014/10/01 12:00:00 nup:20J cup:9.0.0 preInstall:RJ0\n0002 nup:99J cup:1.0.0 preInstall:X\n";
        assert_eq!(initial_version(product).as_deref(), Some("9.0.0-20J"));
        assert_eq!(initial_version("nup:20E cup:9.2.0,more").as_deref(), Some("9.2.0-20E"));
        assert_eq!(initial_version("nothing here"), None);
        assert_eq!(initial_version("cup:9.0.0 preInstall:"), None);
        assert_eq!(made("Model=X\nCommentUpdated=2014/10/01 09:30\nNext=1\n").as_deref(), Some("2014/10/01"));
        assert_eq!(made("CommentUpdated=\n"), None);
        assert_eq!(made("no date"), None);
    }

    #[test]
    fn names_digits_and_panels() {
        assert_eq!(name(&crate::region::CODES, 0), "JPN");
        assert_eq!(name(&crate::region::CODES, 7), "--");
        assert_eq!(name(&MODELS, 4), "RED");
        let words = [1, 6, 12].map(|code| word(&LANGUAGES, code, Language::DEFAULT));
        assert_eq!(words, ["English", "Simplified Chinese", "--"]);
        assert_eq!(word(&SOUND, 2, Language::DEFAULT), "Surround");
        // 3·20 + 16 = 76, four short of 80.
        assert_eq!(check_digit("QW12345678"), 4);
        assert_eq!(check_digit("YE00000000"), 0);
        assert_eq!(check_digit(""), 0);
        assert_eq!((panel(1), panel(0xC), panel(0)), ("IPS", "TN", "--"));
        assert_eq!(version(0x0239_0000), "2.57-0");
    }
}
