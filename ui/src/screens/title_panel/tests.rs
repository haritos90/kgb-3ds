use super::*;
use crate::model::{Attribute, CardType};

/// Longer than any cell, in every language.
const LONG: &str = "Northern Lights Interactive Entertainment Company Limited";

#[test]
fn every_chip_holds_its_label_chosen_or_not() {
    for language in Language::ALL {
        let strips = [0, i32::MAX].map(|shift| chips(language, shift));
        for (_, rect, label) in strips.iter().flat_map(|strip| &strip.chips) {
            let widest = Text::Caption.width(label).max(Text::Compact.width(label));
            assert!(rect.w >= widest + 2 * CHIP_PADDING, "{label}: {}", rect.w);
        }
    }
}

#[test]
fn a_parts_value_shows_whole_or_gives_way() {
    assert!(["1.4.0/1.5.0", "12/14+", "1.1.6/1.1.7", "63.63.15"].into_iter().all(part_value_fits));
    assert!(!part_value_fits("34.34.0/63.63.15"));
}

#[test]
fn the_card_holds_the_tables_rows() {
    assert_eq!(CARD.h / LINE_HEIGHT, TABLE_ROWS);
    assert!(TABLE_TOP >= CARD.y && TABLE_TOP + TABLE_ROWS * LINE_HEIGHT <= CARD.bottom());
    assert!(STRIP_TOP + TAG_HEIGHT < CARD.y && CARD.bottom() < CHIPS_TOP);
}

fn panel(item: Option<TitleDetail>) -> TitlePanel {
    TitlePanel {
        item,
        position: String::new(),
        filter: TitleFilter::All,
        shift: 0,
        actions: Vec::new(),
        is_searched: false,
    }
}

#[test]
fn a_tap_on_the_card_is_no_chip_and_one_under_it_is() {
    let first = &chips(Language::DEFAULT, 0).chips[0].1;
    let x = first.x + first.w / 2;
    let page = panel(None);
    assert_eq!(page.touch(Language::DEFAULT, x, CARD.bottom() - 1), None);
    assert!(page.touch(Language::DEFAULT, x, first.y + first.h / 2).is_some());
}

/// The label each attribute takes, as the app names it.
fn label(attribute: Attribute) -> Label {
    match attribute {
        Attribute::Type => Label::FactType,
        Attribute::Form => Label::CardForm,
        Attribute::Via => Label::CardVia,
        Attribute::Runs => Label::CardRuns,
        Attribute::Base => Label::FilesPartBase,
        Attribute::Update => Label::FilesPartUpdate,
        Attribute::Dlc => Label::FilesPartDlc,
        Attribute::Publisher => Label::FactPublisher,
        Attribute::Code => Label::ReleaseCode,
        Attribute::Version => Label::FactVersion,
        Attribute::Latest => Label::ReleaseLatest,
        Attribute::PlayTime => Label::FactPlayTime,
        Attribute::ScreenTime => Label::FactScreenTime,
        Attribute::Launches => Label::FactLaunches,
        Attribute::Last => Label::FactLast,
        Attribute::Encryption => Label::CardEncryption,
    }
}

/// Every attribute with `value`, the parts with their letters.
fn cells(language: Language, value: &str, widest: &str) -> Vec<TableCell> {
    let letter = |attribute| {
        let text = match attribute {
            Attribute::Base => Label::PartGame,
            Attribute::Update => Label::PartUpdate,
            Attribute::Dlc => Label::PartDlc,
            _ => return None,
        };
        Some(Letter { text: language.text(text).to_string(), part: Part::Partial })
    };
    let cell = |attribute| TableCell {
        attribute,
        label: language.text(label(attribute)).to_string(),
        value: CellValue::Text(value.to_string(), Tone::Plain),
        widest: widest.to_string(),
        letter: letter(attribute),
    };
    Attribute::ALL.into_iter().map(cell).collect()
}

fn detail(card: CardType, cells: Vec<TableCell>) -> TitleDetail {
    TitleDetail { name: String::new(), description: String::new(), tags: Vec::new(), warning: None, card, cells }
}

/// The table alone on the card's fill, in `language`.
fn drawn(title_detail: &TitleDetail, language: Language) -> Canvas {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_language(language);
    canvas.clear(canvas.palette.panel);
    table(&mut canvas, title_detail);
    canvas
}

/// The `xs` that hold ink in the table's rows.
fn inked(canvas: &Canvas, xs: impl Iterator<Item = i32> + Clone) -> Vec<i32> {
    let fill = canvas.pixel(CARD.x, CARD.y + CARD.h / 2);
    let rows = TABLE_TOP..TABLE_TOP + TABLE_ROWS * LINE_HEIGHT;
    xs.filter(|x| rows.clone().any(|y| canvas.pixel(*x, y) != fill)).collect()
}

#[test]
fn a_value_too_long_for_its_cell_is_cut_inside_it() {
    for language in Language::ALL {
        for card in CardType::ALL {
            let cells = cells(language, LONG, "Title, SD card");
            let title_detail = detail(card, cells);
            let columns = Columns::of(&placed(&title_detail));
            let canvas = drawn(&title_detail, language);
            let between = columns.left_end()..columns.left_end() + COLUMN_GAP;
            assert_eq!(inked(&canvas, between), Vec::<i32>::new(), "{language:?} {card:?} between the columns");
            assert_eq!(inked(&canvas, CONTENT_RIGHT..CARD.right()), Vec::<i32>::new(), "{language:?} {card:?} right");
            assert!(!inked(&canvas, columns.slot..CONTENT_RIGHT).is_empty(), "{language:?} {card:?} draws");
        }
    }
}

#[test]
fn the_widest_value_sets_the_right_values_slot() {
    let title_detail = detail(CardType::Game, cells(Language::DEFAULT, "1", "Title, SD card"));
    let columns = Columns::of(&placed(&title_detail));
    assert_eq!(columns.slot, CONTENT_RIGHT - Text::Compact.width("Title, SD card"));
    assert!(columns.value_left() < columns.left_end());
}

#[test]
fn a_long_label_shortens_but_keeps_two_letters() {
    for language in Language::ALL {
        let mut cells = cells(language, "1", "Title, SD card");
        cells.iter_mut().for_each(|cell| cell.label = LONG.to_string());
        let title_detail = detail(CardType::Homebrew, cells);
        let columns = Columns::of(&placed(&title_detail));
        assert!(columns.left >= LABEL_LEAST && columns.right >= LABEL_LEAST, "{language:?} {columns:?}");
        assert!(columns.left_end() - columns.value_left() >= Text::Compact.width("Title, SD card"), "{language:?}");
    }
}

#[test]
fn a_type_places_only_the_cells_its_places_name() {
    for card in CardType::ALL {
        let title_detail = detail(card, cells(Language::DEFAULT, "1", "1"));
        let shown: Vec<Attribute> = placed(&title_detail).iter().map(|(place, _)| place.attribute).collect();
        let named: Vec<Attribute> = card.places().map(|place| place.attribute).collect();
        assert_eq!(shown, named, "{card:?}");
        assert!(shown.len() < Attribute::ALL.len(), "{card:?}");
    }
}
