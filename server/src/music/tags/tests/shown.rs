//! Texts from songs and cards, as screens show them.

use std::sync::atomic::AtomicBool;

use super::*;
use crate::browse::DirStatsCache;
use crate::music::cache::{Cache, Cached};
use crate::music::decode::vorbis_comments;
use crate::music::folder::{build_song, read_shallow};
use crate::music::library::song_from_cache;
use crate::music::playlists::{Playlists, hydrate_track};
use crate::music::tests::{card, put, wav};
use crate::music::{Codec, Format};
use crate::platform::Fs;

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

#[test]
fn a_song_without_a_title_goes_by_what_shows_of_its_file_name() {
    let (fs, cache, dirs) = (card("tags-named-files"), Cache::default(), DirStatsCache::default());
    let names = [("\u{202E}gnoS\u{200B}.wav", "gnoS"), ("Ti\u{AD}de.wav", "Tide"), ("Été.wav", "Été")];
    for (name, _) in names {
        put(&fs, &format!("/music/{name}"), &wav(&[7; 800], 8000, 1, &[]));
    }
    let listed = read_shallow(&fs, "/music", &cache, &dirs, &AtomicBool::new(false), &|| false).unwrap();
    let listed = listed.listing.songs;
    for (name, title) in names {
        let path = format!("/music/{name}");
        let row = listed.iter().find(|song| song.name == name).expect("the song under its own name");
        let format = Format { codec: Codec::Wav, rate: 8000, channels: 1, kbps: 128, frames: None };
        let read = build_song(&path, fs.stat(&path).unwrap(), Tags::default(), format);
        let mut titles = vec![row.track.title.clone(), read.track.title];
        titles.extend([song_from_cache(&path, &cache).track.title, hydrate_track(&path, &cache).title]);
        cache.put(path.clone(), 1, 1, cached(""));
        titles.extend([song_from_cache(&path, &cache).track.title, hydrate_track(&path, &cache).title]);
        assert!(titles.iter().all(|shown| shown == title), "{titles:?}");
        assert_eq!((&row.track.path, &hydrate_track(&path, &cache).path), (&path, &path));
    }
    assert_eq!(song_from_cache("/music/\u{200B}.wav", &cache).track.title, "\u{200B}");
}
