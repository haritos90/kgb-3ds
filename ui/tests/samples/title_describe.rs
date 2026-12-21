//! Homebrew cards with a description under the name.

use server::titles::description;
use ui::lang::Label;
use ui::model::{
    Attribute, BottomScreen, CardType, Focus, List, TitleFilter, TitleLine, TitleList, Tone, Top, TopScreen,
};

use super::lists::{actions_hint, lone, pills_at, titles_bottom};
use super::title_table::{Card, panel, plain};
use super::titles::{brew, bytes, section};
use super::{MB, dates, own, text};

const NAME: &str = "Orbit Notes";
const PUBLISHER: &str = "Lantern Works";
/// Fits the line under the name whole.
const SHORT: &str = "A notebook for jotting ideas on the touch screen";
/// As long as an icon file allows.
const LONG: &str = "A notebook for jotting ideas, lists and sketches on the touch screen, with folders, search, \
                    reminders and a backup to the SD card that keeps every page safe";
const POSITION: &str = "4 of 8";
/// The Homebrew list, by name.
const NAMES: [&str; 7] = ["Anemone3DS", "Checkpoint", "ftpd", NAME, "NetPass", "Pebble Draw", "Tide Table"];
/// The row of the card among them, after the section's.
const CURSOR: usize = 4;

/// The app's description for `long` under `name`.
fn under(name: &str, long: &str) -> String {
    description::added(name, long).unwrap_or_default()
}

fn card(card: Card) -> BottomScreen {
    titles_bottom(panel(card, TitleFilter::Homebrew, POSITION))
}

/// An installed app whose icon file says `long`.
fn app(long: &str) -> BottomScreen {
    let installed = Card::new(CardType::Homebrew, NAME)
        .said(Attribute::Type, Label::TitleTypeHomebrew)
        .said(Attribute::Form, Label::FormTitleSd)
        .said(Attribute::Via, Label::FlagHomeMenu)
        .with(Attribute::Version, plain("1.4.0"))
        .with(Attribute::Publisher, plain(PUBLISHER))
        .said(Attribute::Encryption, Label::EncryptionDecrypted)
        .played(Some((310, 42, "2026-11-22")));
    card(installed.description(&under(NAME, long)))
}

/// A `.3dsx` saying `long`.
fn file(long: &str) -> BottomScreen {
    card(super::titles::file(NAME, PUBLISHER).description(&under(NAME, long)))
}

/// The list with the card's title under the cursor.
fn list(is_file: bool) -> TopScreen {
    let rows = NAMES.iter().enumerate().map(|(i, name)| {
        let is_app = if *name == NAME { !is_file } else { i % 2 == 0 };
        let (form, detail) =
            if is_app { (Label::FormApp, own("1.4.0")) } else { (Label::FormFile, dates::full("2026-11-02")) };
        brew(Some(i as u32), name, form, (&detail, Tone::Plain), (i as f64 + 1.0) * MB)
    });
    let rows: Vec<TitleLine> = [section(Label::SectionHomebrew, NAMES.len())].into_iter().chain(rows).collect();
    let counts = [20, 12, 0, 0, 0, 0, NAMES.len()];
    let total = rows.len();
    let body = TitleList {
        search: String::new(),
        summary: bytes(36.0 * MB),
        empty: text(Label::EmptyNoTitles),
        filter: TitleFilter::Homebrew,
        shift: pills_at(TitleFilter::Homebrew, &counts),
        focus: Focus::None,
        counts,
        rows: List { rows, cursor: Some(CURSOR), first: 0, total },
    };
    TopScreen { hints: actions_hint(true), ..lone(Top::Titles(body)) }
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![("titles-list-described", list(false)), ("titles-list-described-file", list(true))]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    // The name but for case, spacing and mark.
    let repeat = "ORBIT  notes™";
    vec![
        ("titles-panel-described", app(SHORT)),
        ("titles-panel-described-long", app(LONG)),
        ("titles-panel-described-repeat", app(repeat)),
        ("titles-panel-described-file", file(SHORT)),
    ]
}
