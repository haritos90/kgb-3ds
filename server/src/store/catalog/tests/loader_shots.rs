//! Regression tests for Store game screenshot loader fallbacks.

use ed25519_compact::{KeyPair, Seed};

use super::super::super::details::ShotLayout;
use super::super::sync::loader::{ShotsOutcome, load_game_shots};
use super::super::{RetroMedia, StorePlatform, ThumbKinds};
use super::loader::{StubFetcher, make_sync};
use super::mock::MockFs;

#[test]
fn load_game_shots_empty_retro_code4_falls_back_to_code4_param() {
    let extras_pair = KeyPair::from_seed(Seed::new([0x73; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x74; Seed::BYTES]));
    let sync = make_sync(Some(&extras_pair), &retro_pair);
    let fs = MockFs::new();
    let fetcher = StubFetcher::new();
    let never = || false;
    let snap = ThumbKinds::parse("s").unwrap();

    // Empty retro.code4 must not shadow valid code4 parameter.
    let retro = RetroMedia { name: Some("Lantern Ridge"), code4: Some(""), thumb_kinds: snap, ..RetroMedia::default() };
    let ShotsOutcome::Ready(shots) =
        load_game_shots(&sync, &fs, &fetcher, StorePlatform::DsAndDsi, "dsi-1", Some("K4GE"), None, retro, &never)
    else {
        panic!("expected Ready shots with code4 fallback");
    };
    assert_eq!(shots.len(), 1);
    assert!(
        shots[0].link.contains("/Nintendo_-_Nintendo_DSi/master/Named_Snaps/Lantern%20Ridge.png"),
        "unexpected link: {}",
        shots[0].link
    );
    assert_eq!(shots[0].layout, ShotLayout::Ds);

    // Non-empty retro.code4 stays intact when code4 param is empty.
    let retro_set =
        RetroMedia { name: Some("Lantern Ridge"), code4: Some("H4AE"), thumb_kinds: snap, ..RetroMedia::default() };
    let ShotsOutcome::Ready(kept) =
        load_game_shots(&sync, &fs, &fetcher, StorePlatform::DsAndDsi, "dsi-2", Some(""), None, retro_set, &never)
    else {
        panic!("expected Ready shots with retro.code4");
    };
    assert_eq!(kept.len(), 1);
    assert!(kept[0].link.contains("/Nintendo_-_Nintendo_DSi/master/Named_Snaps/Lantern%20Ridge.png"));
}
