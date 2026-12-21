//! The folder chooser: Files' panel with its own buttons.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::model::{Key, Touch};

/// The Y slot, where Files shows View.
const Y_SLOT: Area = (192, 131, 58, 32);

#[test]
fn the_chooser_buttons_answer_where_they_are_drawn() {
    let bottom_screen = sample("chooser-folder");
    // Up, Use folder, New folder; Cancel and Open below.
    assert_eq!(sweep(&bottom_screen, 147), [Key::Up, Key::Y, Key::X].map(Touch::Key));
    assert_eq!(sweep(&bottom_screen, 182), [Key::Left, Key::Down, Key::Right, Key::Select, Key::A].map(Touch::Key));
    // B goes up; at the card's top it leaves.
    assert_eq!(sweep(&bottom_screen, 10), [Touch::Key(Key::B)]);
    assert_eq!(touch(&sample("chooser-root"), 10, 10), Some(Touch::Key(Key::B)));
}

#[test]
fn an_empty_folder_can_still_be_used_or_get_a_folder() {
    let bottom_screen = sample("chooser-empty");
    assert_eq!(sweep(&bottom_screen, 147), [Key::Up, Key::Y, Key::X].map(Touch::Key));
    assert_eq!(sweep(&bottom_screen, 182), [Key::Left, Key::Down, Key::Right, Key::Select].map(Touch::Key));
}

#[test]
fn the_chooser_names_its_own_buttons() {
    let (chooser, files) = (bottom(&sample("chooser-folder")), bottom(&sample("browse-panel")));
    assert_ne!(pixels(&chooser, Y_SLOT), pixels(&files, Y_SLOT), "Use folder where View was");
}
