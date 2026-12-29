//! The number format's list: By language's sample before the tick.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::model::{Bottom, BottomScreen, Picker};
use ui::palette::DARK;
use ui::screens::{BOTTOM, PICKER_WINDOW};

/// Number format lists that write a sample beside an option.
const SAMPLED: [&str; 2] = ["settings-number-format-list", "settings-number-format-space-list"];
/// Other pickers that intentionally show right-aligned status notes.
const NOTED_PICKERS: [&str; 2] = ["settings-games-picker", "settings-games-picker-new"];

fn picker_of(bottom_screen: &BottomScreen) -> Option<&Picker> {
    let Bottom::Menu(menu) = &bottom_screen.body else { return None };
    menu.picker.as_ref()
}

/// The default list without its sample, after `change`.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn bare_list(change: impl FnOnce(&mut Picker)) -> ui::Canvas {
    let mut screen = sample(SAMPLED[0]);
    let Bottom::Menu(menu) = &mut screen.body else { panic!("no menu") };
    let picker = menu.picker.as_mut().unwrap();
    picker.samples.clear();
    change(picker);
    bottom(&screen)
}

/// The lightest of `pixels` in `canvas`: a stroke's full ink.
fn ink(canvas: &ui::Canvas, pixels: &[(i32, i32)]) -> u16 {
    let light = |colour: &u16| (colour >> 11) + (colour >> 6 & 31) + (colour & 31);
    pixels.iter().map(|(x, y)| canvas.pixel(*x, *y)).max_by_key(light).unwrap()
}

/// Pixels `left` and `right` draw differently.
fn changed(left: &ui::Canvas, right: &ui::Canvas) -> Vec<(i32, i32)> {
    let all = (0..BOTTOM.0).flat_map(|x| (0..BOTTOM.1).map(move |y| (x, y)));
    all.filter(|(x, y)| left.pixel(*x, *y) != right.pixel(*x, *y)).collect()
}

/// The rightmost column of `pixels`.
fn end(pixels: &[(i32, i32)]) -> i32 {
    pixels.iter().map(|(x, _)| *x).max().unwrap()
}

#[test]
fn the_sample_sits_before_the_tick_in_the_quiet_ink_over_nothing() {
    // Opened on another format, the list scrolls By language away.
    let shown = bottom(&sample(SAMPLED[0]));
    let plain = bare_list(|_| ());
    let drawn = changed(&shown, &plain);
    let note = changed(&plain, &bare_list(|picker| picker.default = None));
    // Unselected, the name changes ink too; the tick lies past.
    let unticked = changed(&plain, &bare_list(|picker| picker.selected = None));
    let tick: Vec<_> = unticked.into_iter().filter(|(x, _)| *x > end(&note)).collect();
    // Only over plain row: not the name, note or tick.
    let fills = [packed(DARK.sheet), packed(DARK.selected_option)];
    assert!(drawn.iter().all(|(x, y)| fills.contains(&plain.pixel(*x, *y))));
    assert_eq!(ink(&shown, &drawn), ink(&plain, &note), "the note's ink");
    let rows = drawn.iter().map(|(_, y)| *y);
    assert!(rows.clone().max().unwrap() - rows.min().unwrap() < PICKER_WINDOW.pitch, "one row only");
    assert!(!tick.is_empty() && tick.iter().all(|(x, _)| *x > end(&drawn)), "the tick beyond");
}

#[test]
fn only_by_language_carries_a_sample() {
    let bottoms = samples::bottoms();
    let pickers = bottoms.iter().filter(|(name, _)| !SAMPLED.contains(name) && !NOTED_PICKERS.contains(name));
    for (name, picker) in pickers.filter_map(|(name, screen)| Some((name, picker_of(screen)?))) {
        assert!(picker.samples.is_empty(), "{name}");
    }
    let mut beside = vec![None; 8];
    beside[0] = Some("1,234,567.8".to_string());
    for name in SAMPLED {
        assert_eq!(picker_of(&sample(name)).unwrap().samples, beside, "{name}");
    }
}
