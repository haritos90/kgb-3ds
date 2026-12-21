//! The number format: its row, card and list of formats.

use ui::lang::{Locale, NumberFormat};
use ui::model::{Bottom, BottomScreen, Menu, Picker, TopScreen};

use super::super::picking;
use super::super::texts::language;
use super::cards::number_format_top;
use super::{NUMBER_FORMAT, page, picked, screen, top_at, valued_page};

/// The number the card and the list write.
const SAMPLE: f64 = 1_234_567.8;
/// The list's title.
const NAME: &str = "Number format";

/// The sample as `format` writes it.
fn written(format: NumberFormat) -> String {
    Locale::new(language(), format).marks.number(SAMPLE, 1)
}

/// By language by name; each other format as its sample.
fn options() -> Vec<String> {
    let name = |format| if format == NumberFormat::ByLanguage { "By language".into() } else { written(format) };
    NumberFormat::ALL.map(name).to_vec()
}

/// `page` with the list open on `format`, By language sampled.
fn listed(page: BottomScreen, format: NumberFormat) -> BottomScreen {
    let options = options();
    let at = NumberFormat::ALL.iter().position(|known| *known == format).unwrap_or_default();
    let page = picked(page, NAME, &options.iter().map(String::as_str).collect::<Vec<_>>(), at, 0);
    let Bottom::Menu(menu) = page.body else { panic!("a menu") };
    let samples = NumberFormat::ALL.map(|format| (format == NumberFormat::ByLanguage).then(|| written(format)));
    let picker = menu.picker.map(|picker| Picker { samples: samples.to_vec(), ..picker });
    screen(Menu { picker, ..menu })
}

/// The rows around the setting, its value `format`'s.
fn around(format: NumberFormat) -> BottomScreen {
    match format {
        NumberFormat::ByLanguage => page(NUMBER_FORMAT, top_at(NUMBER_FORMAT, 4)),
        format => valued_page(NUMBER_FORMAT, &written(format)),
    }
}

/// The cards above the rows and lists.
pub(super) fn tops() -> Vec<(&'static str, TopScreen)> {
    let (by_language, spaced) = (written(NumberFormat::ByLanguage), written(NumberFormat::SpaceComma));
    vec![
        ("settings-number-format", number_format_top(&by_language)),
        ("settings-number-format-list", picking(number_format_top(&by_language))),
        ("settings-number-format-space", number_format_top(&spaced)),
        ("settings-number-format-space-list", picking(number_format_top(&spaced))),
    ]
}

/// The rows and the list, at the default and spaced.
pub(super) fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let space = NumberFormat::SpaceComma;
    vec![
        ("settings-number-format", around(NumberFormat::ByLanguage)),
        ("settings-number-format-list", listed(around(NumberFormat::ByLanguage), NumberFormat::ByLanguage)),
        ("settings-number-format-space", around(space)),
        ("settings-number-format-space-list", listed(around(space), space)),
    ]
}
