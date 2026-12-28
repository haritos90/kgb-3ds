//! Samples holding a lone key or touching a tab.

use ui::model::{BottomScreen, Held, Key, Tab, TopScreen};

/// A lone key or touched tab over two samples.
struct Pair {
    top: &'static str,
    bottom: &'static str,
    held: Held,
    /// The held pair's name.
    name: &'static str,
}

const fn held(top: &'static str, bottom: &'static str, key: Key, name: &'static str) -> Pair {
    Pair { top, bottom, held: Held::Key(key), name }
}

const fn touched(top: &'static str, bottom: &'static str, tab: Tab, name: &'static str) -> Pair {
    Pair { top, bottom, held: Held::Tab(tab), name }
}

const HELD: [Pair; 30] = [
    held("browse", "browse-panel", Key::A, "browse-held-a"),
    held("browse", "browse-panel", Key::B, "browse-held-b"),
    held("browse", "browse-panel", Key::X, "browse-held-x"),
    held("system", "system", Key::A, "system-held-a"),
    held("settings", "settings", Key::A, "settings-held-a"),
    held("settings-date-list", "settings-date-list", Key::A, "settings-date-list-held-a"),
    held("browse-actions", "browse-grid", Key::A, "browse-actions-held-a"),
    held("browse-actions-one", "browse-ask-delete", Key::B, "browse-actions-one-held-b"),
    held("home", "home", Key::B, "home-held-b"),
    held("browse", "browse-panel", Key::R, "browse-held-r"),
    held("setup-lid", "setup-lid", Key::Y, "setup-lid-held-y"),
    // The D-pad lights its arrows, repeating or not.
    held("browse", "browse-panel", Key::Up, "browse-held-up"),
    held("browse", "browse-panel", Key::Down, "browse-held-down"),
    held("browse", "browse-panel", Key::Left, "browse-held-left"),
    held("browse", "browse-panel", Key::Right, "browse-held-right"),
    held("titles-list-grouped", "titles-panel-never", Key::Left, "titles-panel-held-left"),
    held("titles-list-grouped", "titles-panel-never", Key::Right, "titles-panel-held-right"),
    held("home-installing", "home-installing", Key::A, "home-installing-held-a"),
    Pair { top: "home-installing", bottom: "home-installing", held: Held::WhenDone, name: "home-touched-when-done" },
    held("clocks-offset", "clocks-offset", Key::Up, "clocks-offset-held-up"),
    held("picture-screens", "picture-screens", Key::Y, "picture-screens-held-y"),
    // L and R light what they open, wrapping round.
    held("settings", "settings", Key::L, "settings-held-l"),
    held("home", "home", Key::L, "home-held-l"),
    held("home", "home", Key::R, "home-held-r"),
    touched("home", "home", Tab::Titles, "home-touched-titles"),
    touched("home", "home", Tab::Homebrew, "home-touched-homebrew"),
    touched("home", "home", Tab::Store, "home-touched-store"),
    held("store-list", "store-panel", Key::L, "store-held-l"),
    held("store-list", "store-panel", Key::R, "store-held-r"),
    held("titles-list", "titles-flow-half", Key::L, "titles-flow-held-l"),
];

/// `tops` and a held copy of each top `HELD` names.
pub fn tops(tops: Vec<(&'static str, TopScreen)>) -> Vec<(&'static str, TopScreen)> {
    let held = HELD.iter().filter_map(|held| {
        let (_, screen) = tops.iter().find(|(found, _)| *found == held.top)?;
        Some((held.name, TopScreen { held: held.held.key(), ..screen.clone() }))
    });
    let held: Vec<(&str, TopScreen)> = held.collect();
    tops.into_iter().chain(held).collect()
}

/// `bottoms` and a held copy of each bottom `HELD` names.
pub fn bottoms(bottoms: Vec<(&'static str, BottomScreen)>) -> Vec<(&'static str, BottomScreen)> {
    let held = HELD.iter().filter_map(|held| {
        let (_, screen) = bottoms.iter().find(|(found, _)| *found == held.bottom)?;
        Some((held.name, BottomScreen { held: Some(held.held), ..screen.clone() }))
    });
    let held: Vec<(&str, BottomScreen)> = held.collect();
    bottoms.into_iter().chain(held).collect()
}
