//! What a watching page may confirm and answer.

use super::*;

/// A page's press of `key`.
fn press_from_page(bench: &mut Bench, key: Key) {
    let bit = Buttons::from(key);
    bench.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page));
}

#[test]
fn a_page_moves_the_consoles_y_to_no_other_script() {
    let more = script("other", &[download("other", "/3ds/other.3dsx")]);
    let mut bench = placed("store-page-row", &[lantern(&more)], &[("lantern.3dsx", b"new"), ("other", b"other")]);
    option(&mut bench, "Install");
    prompt(&mut bench);
    std::thread::sleep(crate::period::CONFIRM_GUARD);
    press_from_page(&mut bench, Key::Down);
    // The person still sees the first row chosen.
    bench.press(Key::Y);
    assert_eq!(prompt(&mut bench).cursor, 1);
    assert!(bench.app.store_runs().is_empty());
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert!(on_card(&bench, "/3ds/other.3dsx").is_some(), "Y answers once the row was seen");
}
