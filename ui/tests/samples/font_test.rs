//! The font test, drawn through the synthetic font.

use ui::font::{synthetic, system};
use ui::model::{Bottom, BottomScreen, Key, List, Menu, Tab, Top, TopScreen};

use super::{own, top};

/// Lends the synthetic font, unless a font came first.
fn borrow() {
    let _ = system::install(Box::new(synthetic::font()));
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    borrow();
    vec![("font-test", top(Top::FontTest, &[(&[Key::B], "Back")]))]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let menu = Menu {
        title: own("Font test"),
        note: String::new(),
        has_back: true,
        rows: List { total: 0, rows: Vec::new(), cursor: None, first: 0 },
        shift: 0,
        actions: Vec::new(),
        header: None,
        picker: None,
    };
    vec![(
        "font-test",
        BottomScreen { tab: Tab::System, body: Bottom::Menu(menu), prompt: None, flow: None, held: None },
    )]
}
