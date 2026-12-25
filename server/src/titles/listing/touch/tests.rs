use super::super::Listing;
use super::super::console::{GAME, OTHER, SYSTEM, UPDATE, build, console};
use crate::lock::LockExt;
use crate::platform::Media;

fn ids(listing: &Listing) -> Option<Vec<u64>> {
    listing.with(|titles| titles.iter().map(|title| title.id).collect())
}

#[test]
fn a_list_without_one_media_is_no_list_and_the_next_reading_tries_again() {
    for media in [Media::Sd, Media::Nand] {
        let (console, listing) = (console(), Listing::new(1));
        console.failing.locked().push(media);
        assert!(listing.list(console.as_ref(), None).is_err());
        assert_eq!((ids(&listing), listing.wants_reader_now()), (None, true), "{media:?} did not answer");
        console.failing.locked().clear();
        listing.list(console.as_ref(), None).unwrap();
        assert_eq!(ids(&listing), Some(vec![GAME, UPDATE, SYSTEM]));
    }
}

#[test]
fn a_title_that_cannot_be_read_again_is_not_told_as_gone() {
    let (console, listing) = (console(), Listing::new(1));
    listing.list(console.as_ref(), None).unwrap();
    for (id, all) in [(GAME, vec![UPDATE, SYSTEM, GAME]), (OTHER, vec![UPDATE, SYSTEM, GAME, OTHER])] {
        console.install(build(id, Media::Sd, 1));
        console.unread.locked().push(id);
        listing.touch(console.as_ref(), id, Media::Sd);
        assert_eq!((ids(&listing), listing.wants_reader_now()), (None, true), "known again once all is read");
        assert!(listing.take_unread().is_some() && listing.take_unread().is_none());
        console.unread.locked().clear();
        listing.list(console.as_ref(), None).unwrap();
        let mut found = ids(&listing).unwrap();
        found.sort_unstable();
        let mut all = all;
        all.sort_unstable();
        assert_eq!(found, all);
    }
}
