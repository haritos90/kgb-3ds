//! Texts from songs and cards, as screens show them.

use super::*;
use crate::music::cache::{Cache, Cached};
use crate::music::decode::vorbis_comments;
use crate::music::library::song_from_cache;
use crate::music::playlists::Playlists;
use crate::music::tests::card;
use crate::music::{Codec, Format};

const PATH: &str = "/music/tide.ogg";

fn title(text: &str) -> String {
    let mut tags = Tags::default();
    tags.set(Field::Title, text);
    tags.title
}

fn vorbis_title(text: &str) -> String {
    let entry = format!("TITLE={text}");
    let mut block = 0u32.to_le_bytes().to_vec();
    block.extend(1u32.to_le_bytes());
    block.extend((entry.len() as u32).to_le_bytes());
    block.extend(entry.as_bytes());
    vorbis_comments(&block).title
}

fn cached(title: &str) -> Cached {
    let format = Format { codec: Codec::Ogg, rate: 44_100, channels: 2, kbps: 96, frames: None };
    Cached::Song { tags: Tags { title: title.into(), ..Tags::default() }, format }
}

#[test]
fn letters_that_do_not_show_are_left_out_of_every_tag() {
    for read in [title, vorbis_title] {
        assert_eq!(read("\u{202E}gnoS"), "gnoS");
        assert_eq!(read("\u{FEFF}Song"), "Song");
        assert_eq!(read("\u{1} \u{FEFF} Low\u{2028}Ti\u{AD}de "), "Low Tide");
        for blank in ["\u{200B}", "\u{200D}\u{200C}", "\u{2066}\u{2069}", "\u{3164}"] {
            assert_eq!(read(blank), "", "{blank:?}");
        }
        // Joined letters stay joined.
        assert_eq!(read("👩\u{200D}🚀"), "👩\u{200D}🚀");
        let long = format!("{} b", "a".repeat(TEXT_MAX_CHARS - 1));
        assert_eq!(read(&long).len(), TEXT_MAX_CHARS - 1);
    }
}

#[test]
fn a_song_whose_title_shows_nothing_goes_by_its_file_name() {
    let (fs, cache) = (card("tags-blank-title"), Cache::default());
    cache.load(&fs);
    // As an earlier version kept it.
    cache.put(PATH.into(), 1, 1, cached("\u{200B}"));
    cache.put("/music/other.ogg".into(), 1, 1, cached("\u{202E}gnoS"));
    assert!(cache.save(&fs).unwrap());
    let later = Cache::default();
    later.load(&fs);
    assert_eq!(song_from_cache(PATH, &later).track.title, "tide");
    assert_eq!(song_from_cache("/music/other.ogg", &later).track.title, "gnoS");
}

#[test]
fn a_playlist_is_named_by_what_shows_and_none_saved_is_lost() {
    let lists = Playlists::default();
    lists.create("\u{202E}Road\u{200B}", &[]).unwrap();
    assert_eq!(lists.briefs()[1].name, "Road");
    assert!(lists.create("\u{200B}", &[]).is_err() && lists.create("Ro\u{AD}ad", &[]).is_err());
}
