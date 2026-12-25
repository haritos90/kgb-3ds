use super::super::console::{GAME, OTHER, SYSTEM, UPDATE, build, console};
use super::*;

/// What stands in the list, and whether it is all.
fn known(listing: &Listing) -> Option<(Vec<u64>, bool)> {
    listing.with_known_now(|titles, is_whole| (titles.iter().map(|title| title.id).collect(), is_whole))
}

#[test]
fn the_sd_cards_titles_are_lent_while_nands_will_not_list() {
    let (console, listing) = (console(), Listing::new(1));
    let ask = || listing.list(console.as_ref(), None).is_ok();
    let checks =
        || [(GAME, Media::Sd), (OTHER, Media::Sd), (SYSTEM, Media::Nand)].map(|(id, on)| listing.check(id, on));
    assert_eq!((known(&listing), listing.is_known_now()), (None, false));
    assert_eq!(checks(), [Err(Failure::TitlesUnread); 3]);
    console.failing.locked().push(Media::Nand);
    assert!(!ask());
    assert_eq!((known(&listing), listing.is_known_now()), (Some((vec![GAME, UPDATE], false)), true));
    assert_eq!(checks(), [Ok(()), Err(Failure::UnknownTitle), Err(Failure::TitlesUnread)]);
    let count = <[Title]>::len;
    assert_eq!((listing.with(count), listing.with_now(count), listing.with_listed(count)), (None, None, 0));
    assert!(!listing.is_listed_now());
    // Only NAND is asked again, and nothing moves.
    let stamps = (listing.stamp(), listing.turn());
    assert!(!ask());
    assert_eq!((listing.stamp(), listing.turn()), stamps);
    assert_eq!(*console.listed.locked(), [Media::Sd, Media::Nand, Media::Nand]);
    // An install on the SD card is followed meanwhile.
    console.install(build(OTHER, Media::Sd, 0));
    listing.touch(console.as_ref(), OTHER, Media::Sd);
    assert_eq!(known(&listing), Some((vec![GAME, UPDATE, OTHER], false)));
    console.failing.locked().clear();
    assert!(ask());
    assert_eq!(known(&listing), Some((vec![GAME, UPDATE, OTHER, SYSTEM], true)));
    assert_eq!((checks(), listing.with(count)), ([Ok(()); 3], Some(4)));
}

#[test]
fn an_sd_card_that_will_not_list_leaves_no_list() {
    let (console, listing) = (console(), Listing::new(1));
    console.failing.locked().push(Media::Sd);
    assert!(listing.list(console.as_ref(), None).is_err());
    assert_eq!((known(&listing), listing.is_known_now()), (None, false));
}

#[test]
fn the_game_in_the_slot_is_known_before_any_list() {
    let listing = Listing::new(1);
    assert_eq!(listing.check(GAME, Media::GameCard), Err(Failure::UnknownTitle));
    listing.set_card(Some(Title { id: GAME, ..Title::default() }));
    assert_eq!(listing.check(GAME, Media::GameCard), Ok(()));
}
