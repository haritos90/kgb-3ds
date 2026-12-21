use std::cmp::Ordering;

use super::*;
use crate::music::tests::{card, put, tone, wav};

fn dummy_song(name: &str, album: &str, disc: Option<u32>, number: Option<u32>) -> Song {
    let track = Track { path: format!("/music/{name}"), title: name.into(), detail: String::new(), millis: None };
    let format = Format { codec: Codec::Wav, rate: 8000, channels: 1, kbps: 128, frames: Some(800) };
    Song {
        name: name.into(),
        size: 100,
        modified: 0,
        codec: Codec::Wav,
        track,
        artist: String::new(),
        album: album.into(),
        disc,
        number,
        format: Some(format),
    }
}

#[test]
fn natural_numeric_sorting_orders_names_and_is_transitive() {
    assert_eq!(cmp_natural("Track 2.mp3", "Track 10.mp3"), Ordering::Less);
    assert_eq!(cmp_natural("Disc 2", "Disc 10"), Ordering::Less);
    assert_eq!(cmp_natural("track 2", "TRACK 10"), Ordering::Less);
    assert_eq!(cmp_natural("Élan 2", "élan 10"), Ordering::Less);
    assert_eq!(cmp_natural("0", "00"), Ordering::Less);
    assert_eq!(cmp_natural("1", "01"), Ordering::Less);
    assert_eq!(cmp_natural("01", "001"), Ordering::Less);
    assert_eq!(cmp_natural("01a", "1b"), Ordering::Less);
    assert_eq!(cmp_natural("01-1", "1-1"), Ordering::Greater);
    assert_eq!(cmp_natural("01-2", "1-02"), Ordering::Greater);
    assert_eq!(cmp_natural("İ", "i\u{307}"), Ordering::Equal);
    assert_eq!(cmp_natural("ß", "ẞ"), Ordering::Equal);
    assert_eq!(
        cmp_natural("9999999999999999999999999999999999999999", "10000000000000000000000000000000000000000"),
        Ordering::Less
    );

    let samples: Vec<&str> = "| |-|0|00|1|01|001|2|10|01a|1b|01-1|1-1|01-2|1-02|a|A|İ|i\u{307}|ß|ẞ|٢|Disc 2|Disc 10|Track 2.mp3|Track 02.mp3|Track 10.mp3"
        .split('|')
        .collect();
    for &first in &samples {
        assert_eq!(cmp_natural(first, first), Ordering::Equal, "reflexive: {first:?}");
        for &second in &samples {
            let forward = cmp_natural(first, second);
            assert_eq!(forward, cmp_natural(second, first).reverse(), "antisymmetric: {first:?} vs {second:?}");
            for &third in &samples {
                if forward != Ordering::Greater && cmp_natural(second, third) != Ordering::Greater {
                    assert_ne!(
                        cmp_natural(first, third),
                        Ordering::Greater,
                        "transitive: {first:?} <= {second:?} <= {third:?}"
                    );
                }
            }
        }
    }

    let fs = card("folder-natural-sort");
    let sound = wav(&tone(8000, 440.0, 0.1, 1), 8000, 1, &[]);
    for dir in ["Disc 10", "Disc 2", "Disc 1"] {
        put(&fs, &format!("/music/{dir}/a.wav"), &sound);
    }
    for name in ["Track 10.wav", "Track 2.wav", "Track 02.wav", "Track 1.wav"] {
        put(&fs, &format!("/music/{name}"), &sound);
    }
    for other in ["Bonus 10.m4a", "Bonus 2.m4a", "Bonus 1.m4a"] {
        put(&fs, &format!("/music/{other}"), b"aac");
    }
    let listing = read(&fs, "/music", &|| {}).unwrap();
    let folders: Vec<&str> = listing.folders.iter().map(|folder| folder.name.as_str()).collect();
    let songs: Vec<&str> = listing.songs.iter().map(|song| song.name.as_str()).collect();
    let others: Vec<&str> = listing.others.iter().map(|other| other.name.as_str()).collect();
    assert_eq!(folders, ["Disc 1", "Disc 2", "Disc 10"]);
    assert_eq!(songs, ["Track 1.wav", "Track 2.wav", "Track 02.wav", "Track 10.wav"]);
    assert_eq!(others, ["Bonus 1.m4a", "Bonus 2.m4a", "Bonus 10.m4a"]);
}

#[test]
fn multi_disc_and_mixed_album_folders_sort_without_interleaving() {
    let fs = card("folder-multi-disc-albums");
    let sound = wav(&tone(8000, 440.0, 0.1, 1), 8000, 1, &[]);
    let format = Format { codec: Codec::Wav, rate: 8000, channels: 1, kbps: 128, frames: Some(800) };

    // Multi-disc single album round-tripped through Cache.
    let discs = [
        ("d2t2.wav", Some(2), Some(2)),
        ("d1t10.wav", Some(1), Some(10)),
        ("bonus.wav", None, None),
        ("d2t1.wav", Some(2), Some(1)),
        ("d1t2.wav", Some(1), Some(2)),
        ("d1t1.wav", Some(1), Some(1)),
    ];
    let cache = Cache::default();
    cache.load(&fs);
    for (name, disc, track) in discs {
        let path = format!("/music/double/{name}");
        put(&fs, &path, &sound);
        let modified = fs.stat(&path).unwrap().mtime.unwrap_or(0);
        let tags = Tags { title: name.into(), album: "Voyage".into(), track, disc, ..Tags::default() };
        cache.put(path, sound.len() as u64, modified, Cached::Song { tags, format });
    }
    cache.save(&fs).unwrap();
    let reloaded = Cache::default();
    let double = read_cached(&fs, "/music/double", &reloaded, &|| {}).unwrap();
    let order: Vec<&str> = double.songs.iter().map(|song| song.name.as_str()).collect();
    assert_eq!(order, ["d1t1.wav", "d1t2.wav", "d1t10.wav", "d2t1.wav", "d2t2.wav", "bonus.wav"]);

    // Mixed albums group naturally with empty album last.
    let mixed = [
        ("b1.wav", "Album 10", Some(1), Some(1)),
        ("a2.wav", "album 2", Some(1), Some(2)),
        ("loose_10.wav", "", None, None),
        ("a1.wav", "Album 2", Some(1), Some(1)),
        ("b_d2.wav", "Album 10", Some(2), Some(1)),
        ("loose_2.wav", "", None, None),
    ];
    for (name, album, disc, track) in mixed {
        let path = format!("/music/mixed/{name}");
        put(&fs, &path, &sound);
        let modified = fs.stat(&path).unwrap().mtime.unwrap_or(0);
        let tags = Tags { title: name.into(), album: album.into(), track, disc, ..Tags::default() };
        reloaded.put(path, sound.len() as u64, modified, Cached::Song { tags, format });
    }
    let listing = read_cached(&fs, "/music/mixed", &reloaded, &|| {}).unwrap();
    let order: Vec<&str> = listing.songs.iter().map(|song| song.name.as_str()).collect();
    assert_eq!(order, ["a1.wav", "a2.wav", "b1.wav", "b_d2.wav", "loose_2.wav", "loose_10.wav"]);
}

#[test]
fn mixed_disc_and_track_presence_orders_disc_one_and_bonus_cleanly() {
    let mut songs = vec![
        dummy_song("bonus_b.wav", "Voyage", None, None),
        dummy_song("d2_t1.wav", "Voyage", Some(2), Some(1)),
        dummy_song("d1_unnumbered.wav", "Voyage", Some(1), None),
        dummy_song("no_disc_t2.wav", "Voyage", None, Some(2)),
        dummy_song("d1_t1.wav", "Voyage", Some(1), Some(1)),
        dummy_song("d1_t3.wav", "Voyage", Some(1), Some(3)),
        dummy_song("bonus_a.wav", "Voyage", None, None),
    ];
    sort_songs(&mut songs);
    let names: Vec<&str> = songs.iter().map(|song| song.name.as_str()).collect();
    assert_eq!(
        names,
        ["d1_t1.wav", "no_disc_t2.wav", "d1_t3.wav", "d1_unnumbered.wav", "d2_t1.wav", "bonus_a.wav", "bonus_b.wav",]
    );

    // Case-equal filenames break ties deterministically.
    let mut tied = vec![dummy_song("track 1.wav", "", None, None), dummy_song("Track 1.wav", "", None, None)];
    sort_songs(&mut tied);
    assert_eq!((tied[0].name.as_str(), tied[1].name.as_str()), ("Track 1.wav", "track 1.wav"));
}
