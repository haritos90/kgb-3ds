//! Frames draw as before unless a page watches dark screens.

use super::*;

#[test]
fn without_a_page_frames_draw_as_before() {
    for (is_fading, is_lit) in [(false, false), (false, true), (true, false), (true, true)] {
        let was_drawn = !is_fading && is_lit;
        let now = drawing(is_fading, is_lit, false);
        assert_eq!(now == Drawing::Shown, was_drawn, "fading {is_fading}, lit {is_lit}");
        assert_ne!(now, Drawing::Unseen);
    }
}

#[test]
fn a_page_has_dark_screens_drawn_unseen_but_never_a_fade() {
    assert_eq!(drawing(false, false, true), Drawing::Unseen);
    assert_eq!(drawing(false, true, true), Drawing::Shown);
    assert_eq!(drawing(true, false, true), Drawing::Nothing);
    assert_eq!(drawing(true, true, true), Drawing::Nothing);
}
