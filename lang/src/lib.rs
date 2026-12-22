//! Languages, texts and theme names, from `translations.tsv` and `themes.tsv`.

pub mod app;
pub mod search;

mod shared {
    include!(concat!(env!("OUT_DIR"), "/shared.rs"));
}

mod generated {
    use super::{FaceName, Plural};
    include!(concat!(env!("OUT_DIR"), "/labels.rs"));
    include!(concat!(env!("OUT_DIR"), "/themes.rs"));
    include!(concat!(env!("OUT_DIR"), "/keyboards.rs"));
}

#[path = "../case.rs"]
mod case;
mod keyboard;
mod numbers;
mod texts;
mod theme;

pub use case::capitalized;
pub use generated::{KeyboardId, Label, Language, Theme};
pub use numbers::{Locale, Marks, NumberFormat};
pub use shared::{FaceName, Plural};

#[cfg(feature = "pseudo")]
impl Language {
    /// English made longer and accented; only the tests draw it.
    pub const PSEUDO: Language = Language::Pseudo;
}

impl Plural {
    /// Which of the rule's forms a count of `n` takes.
    pub fn form(self, n: usize) -> usize {
        let (last, tens) = (n % 10, n % 100);
        match self {
            Plural::Other => 0,
            Plural::OneOther => usize::from(n != 1),
            Plural::OneFewMany if last == 1 && tens != 11 => 0,
            Plural::OneFewMany if (2..=4).contains(&last) && !(12..=14).contains(&tens) => 1,
            Plural::OneFewMany => 2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_the_first_column() {
        assert_eq!(Language::DEFAULT, Language::ALL[0]);
        assert_eq!(Language::default(), Language::DEFAULT);
        assert_eq!((Language::DEFAULT.code(), Language::DEFAULT.name()), ("en", "English"));
    }

    #[test]
    fn the_default_theme_is_the_first_column() {
        assert_eq!((Theme::default(), Theme::DEFAULT.key()), (Theme::ALL[0], "dark"));
        assert_eq!(
            Theme::ALL.map(Theme::label),
            [
                Label::ValueDark,
                Label::ValueLight,
                Label::ValueGruvbox,
                Label::ValueCatppuccin,
                Label::ValueWinamp,
                Label::ValueContrast,
                Label::ValueBalatro,
            ]
        );
    }

    #[test]
    fn every_label_has_default_text() {
        assert!(Label::ALL.iter().all(|label| !Language::DEFAULT.text(*label).is_empty()));
        assert_eq!(Language::DEFAULT.text(Label::TabHome), "Server");
    }

    #[test]
    fn gaps_fill_in_order() {
        let language = Language::DEFAULT;
        assert_eq!(language.fill(Label::AmountOf, &["1.0", "2.0 GB"]), "1.0 of 2.0 GB");
        assert_eq!(language.fill(Label::FilesFree, &["3 GB"]), "3 GB free");
        assert_eq!(language.fill(Label::AmountOf, &["1"]), "1 of ");
        assert_eq!(language.fill(Label::TabHome, &[]), "Server");
    }

    #[test]
    fn counts_pick_their_form() {
        let counted = |n| Language::DEFAULT.locale().counted(Label::CountItems, n);
        assert_eq!([0, 1, 2, 21].map(counted), ["0 items", "1 item", "2 items", "21 items"]);
        assert_eq!(Language::DEFAULT.locale().counted(Label::PromptDeleteMany, 3), "Delete 3 items?");
        let of =
            |total: usize| Language::DEFAULT.counted_with(Label::AmountOfTitles, total, &["0", &total.to_string()]);
        assert_eq!([of(1), of(2)], ["0 of 1 title", "0 of 2 titles"]);
    }

    #[test]
    fn a_first_letter_turns_capital_in_any_script() {
        assert_eq!(
            ["wi-fi lost", "état", "ёлка", "", "1 file"].map(capitalized),
            ["Wi-fi lost", "État", "Ёлка", "", "1 file"]
        );
    }

    #[test]
    fn rules_pick_the_forms_of_their_category() {
        let forms = |rule: Plural| [0, 1, 2, 4, 5, 11, 12, 21, 22, 25, 101, 111].map(|n| rule.form(n));
        assert_eq!(forms(Plural::Other), [0; 12]);
        assert_eq!(forms(Plural::OneOther), [1, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]);
        assert_eq!(forms(Plural::OneFewMany), [2, 0, 1, 1, 2, 2, 2, 0, 1, 2, 0, 2]);
    }
}
