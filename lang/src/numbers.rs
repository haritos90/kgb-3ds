//! Numbers written with a language's marks or the chosen ones.

use super::generated::{Label, Language};

/// Digits a group mark sets apart.
const GROUP_DIGITS: usize = 3;
const POINT: &str = ".";
const COMMA: &str = ",";
/// A no-break space: faces draw it, numbers never wrap there.
const SPACE: &str = "\u{a0}";
const APOSTROPHE: &str = "\u{2019}";
const NOTHING: &str = "";
/// More decimals would not fit `steps`.
const MOST_PLACES: usize = 3;
/// The bits of its mantissa that a float stores.
const MANTISSA_BITS: u32 = 52;
/// The one above them, left out.
const HIDDEN_BIT: u64 = 1 << MANTISSA_BITS;
/// The stored exponent from which a float has no fraction.
const WHOLE_EXPONENT: u64 = 1023 + MANTISSA_BITS as u64;

/// Number marks, named by the thousands mark, then the decimal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NumberFormat {
    /// The language's own marks.
    #[default]
    ByLanguage,
    CommaPoint,
    PointComma,
    SpaceComma,
    ApostrophePoint,
    SpacePoint,
    NonePoint,
    NoneComma,
}

impl NumberFormat {
    /// In the order of the setting's options.
    pub const ALL: [NumberFormat; 8] = [
        NumberFormat::ByLanguage,
        NumberFormat::CommaPoint,
        NumberFormat::PointComma,
        NumberFormat::SpaceComma,
        NumberFormat::ApostrophePoint,
        NumberFormat::SpacePoint,
        NumberFormat::NonePoint,
        NumberFormat::NoneComma,
    ];

    /// Its thousands and decimal marks.
    fn marks(self, language: Language) -> (&'static str, &'static str) {
        match self {
            NumberFormat::ByLanguage => {
                (language.text(Label::NumberGroupMark), language.text(Label::NumberDecimalMark))
            }
            NumberFormat::CommaPoint => (COMMA, POINT),
            NumberFormat::PointComma => (POINT, COMMA),
            NumberFormat::SpaceComma => (SPACE, COMMA),
            NumberFormat::ApostrophePoint => (APOSTROPHE, POINT),
            NumberFormat::SpacePoint => (SPACE, POINT),
            NumberFormat::NonePoint => (NOTHING, POINT),
            NumberFormat::NoneComma => (NOTHING, COMMA),
        }
    }
}

/// The two marks every number is written with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marks {
    decimal: &'static str,
    group: &'static str,
}

impl Marks {
    /// The marks `format` names; the language's by default.
    pub fn new(language: Language, format: NumberFormat) -> Marks {
        let (group, decimal) = format.marks(language);
        Marks { decimal, group }
    }

    /// What sets the decimals apart.
    pub fn decimal(self) -> &'static str {
        self.decimal
    }

    /// What sets the thousands apart; empty when there is none.
    pub fn group(self) -> &'static str {
        self.group
    }

    /// `value` with `places` decimals, its whole part grouped by thousands.
    pub fn number(self, value: f64, places: usize) -> String {
        let places = places.min(MOST_PLACES);
        let step = 10u64.pow(places as u32);
        let steps = steps(value, step);
        let sign = if value.is_sign_negative() { "-" } else { NOTHING };
        let grouped = self.count(steps / step);
        match places {
            0 => format!("{sign}{grouped}"),
            _ => format!("{sign}{grouped}{}{:0places$}", self.decimal, steps % step),
        }
    }

    /// A whole count, its thousands set apart, such as `1,240`.
    pub fn count(self, n: u64) -> String {
        self.grouped(&n.to_string())
    }

    /// `digits` in groups of three from the right.
    fn grouped(self, digits: &str) -> String {
        let lead = (digits.len() - 1) % GROUP_DIGITS + 1;
        let rest = digits.as_bytes()[lead..].chunks(GROUP_DIGITS).map(String::from_utf8_lossy);
        std::iter::once(digits[..lead].into()).chain(rest).collect::<Vec<_>>().join(self.group)
    }
}

/// `value` in steps, unsigned, rounded as Rust writes a float.
fn steps(value: f64, step: u64) -> u64 {
    let bits = value.abs().to_bits();
    let mantissa = ((bits & (HIDDEN_BIT - 1)) | HIDDEN_BIT) * step;
    match WHOLE_EXPONENT.saturating_sub(bits >> MANTISSA_BITS) {
        0 => (value.abs() as u64).saturating_mul(step),
        shift @ 1..=63 => {
            let (whole, half) = (mantissa >> shift, 1 << (shift - 1));
            let rest = mantissa & ((half << 1) - 1);
            whole + u64::from(rest > half || (rest == half && whole % 2 == 1))
        }
        _ => 0,
    }
}

/// A language and the marks its numbers carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Locale {
    pub language: Language,
    pub marks: Marks,
}

impl Locale {
    pub fn new(language: Language, format: NumberFormat) -> Locale {
        Locale { language, marks: Marks::new(language, format) }
    }

    /// The counted label's form for `n`, filled with the count.
    pub fn counted(self, label: Label, n: usize) -> String {
        self.language.counted_with(label, n, &[&self.marks.count(n as u64)])
    }
}

impl Language {
    /// The marks this language writes its numbers with.
    pub fn marks(self) -> Marks {
        Marks::new(self, NumberFormat::ByLanguage)
    }

    /// The language with its own marks.
    pub fn locale(self) -> Locale {
        Locale::new(self, NumberFormat::ByLanguage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENGLISH: Language = Language::DEFAULT;

    fn marked(format: NumberFormat) -> Marks {
        Marks::new(ENGLISH, format)
    }

    #[test]
    fn a_language_without_choices_writes_its_own_marks() {
        let marks = ENGLISH.marks();
        assert_eq!((marks.decimal(), marks.group()), (".", ","));
        assert_eq!(ENGLISH.locale(), Locale::new(ENGLISH, NumberFormat::ByLanguage));
        let counts = [0, 7, 999, 1000, 1240, 999_999, 1_234_567].map(|n| marks.count(n));
        assert_eq!(counts, ["0", "7", "999", "1,000", "1,240", "999,999", "1,234,567"]);
        assert_eq!(
            [marks.number(76.44, 1), marks.number(1023.96, 1), marks.number(2.4, 0), marks.number(12345.678, 2)],
            ["76.4", "1,024.0", "2", "12,345.68"]
        );
    }

    #[test]
    fn each_format_writes_its_marks() {
        let written = NumberFormat::ALL.map(|format| marked(format).number(1_234_567.8, 1));
        let spaced = ["1\u{a0}234\u{a0}567,8", "1\u{2019}234\u{2019}567.8", "1\u{a0}234\u{a0}567.8"];
        let listed = [&["1,234,567.8", "1,234,567.8", "1.234.567,8"][..], &spaced, &["1234567.8", "1234567,8"]];
        assert_eq!(written.to_vec(), listed.concat());
        assert_eq!(marked(NumberFormat::NoneComma).number(76.44, 1), "76,4");
        assert_eq!(marked(NumberFormat::NonePoint).count(1_234_567), "1234567");
    }

    #[test]
    fn groups_start_at_a_thousand() {
        let marks = marked(NumberFormat::SpacePoint);
        let counts = [999, 1000, 1_234_567].map(|n| marks.count(n));
        assert_eq!(counts, ["999", "1\u{a0}000", "1\u{a0}234\u{a0}567"]);
        assert_eq!(marks.number(999.9, 1), "999.9");
        assert_eq!(marks.number(1000.0, 1), "1\u{a0}000.0");
        assert_eq!(marks.number(-1234.5, 1), "-1\u{a0}234.5");
        assert_eq!(marks.count(u64::MAX), "18\u{a0}446\u{a0}744\u{a0}073\u{a0}709\u{a0}551\u{a0}615");
    }

    #[test]
    fn decimals_are_those_the_library_writes() {
        let marks = marked(NumberFormat::NonePoint);
        let halves = (0..400).map(|n| f64::from(n) / 8.0);
        let shares = (0..4000).map(|n| f64::from(n) * 1023.99 / 3999.0);
        let odd =
            [0.05, 0.15, 0.95, 0.995, 1.005, 9.995, 1e-9, 1e-300, 5e-324, 1_234_567.8, 4_503_599_627_370_497.5, 1e16];
        let values = halves.chain(shares).chain(odd).flat_map(|value| [value, -value]);
        for (value, places) in values.flat_map(|value| (0..=MOST_PLACES).map(move |places| (value, places))) {
            assert_eq!(marks.number(value, places), format!("{value:.places$}"), "{value:e}");
        }
    }

    #[test]
    fn a_count_fills_its_text_in_the_marks() {
        let locale = Locale::new(ENGLISH, NumberFormat::SpacePoint);
        assert_eq!(locale.counted(Label::CountItems, 1), "1 item");
        assert_eq!(locale.counted(Label::CountItems, 1500), "1\u{a0}500 items");
    }
}
