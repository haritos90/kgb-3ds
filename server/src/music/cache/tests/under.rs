use super::super::*;
use crate::music::Codec;

fn entry(title: &str, artist: &str, codec: Codec) -> Cached {
    let tags = Tags { title: title.into(), artist: artist.into(), ..Tags::default() };
    Cached::Song { tags, format: Format { codec, rate: 44_100, channels: 2, kbps: 192, frames: Some(44_100) } }
}

#[test]
fn cached_under_filters_scope_case_codec_concealed_unplayable_and_limit() {
    let cache = Cache::default();
    cache.put("/music/Ada/01.mp3".into(), 100, 1, entry("One", "Ada", Codec::Mp3));
    cache.put("/MUSIC/Bea/02.flac".into(), 200, 2, entry("Two", "Bea", Codec::Flac));
    cache.put("/music/bad.mp3".into(), 50, 3, Cached::Unplayable { format: "MP3" });
    cache.put("/music/wrong.wav".into(), 60, 4, entry("Wrong", "X", Codec::Mp3));
    cache.put("/music/.hidden/skip.mp3".into(), 70, 5, entry("Hidden", "X", Codec::Mp3));
    cache.put("/music/._ghost.mp3".into(), 80, 6, entry("Ghost", "X", Codec::Mp3));
    cache.put("/musicbox/trap.mp3".into(), 90, 7, entry("Trap", "X", Codec::Mp3));
    cache.put("/other/out.mp3".into(), 95, 8, entry("Out", "X", Codec::Mp3));

    let mut found: Vec<String> = cache.cached_under("/music", 100).into_iter().map(|(path, ..)| path).collect();
    found.sort();
    assert_eq!(found, ["/MUSIC/Bea/02.flac", "/music/Ada/01.mp3"]);

    // Cap limits returned entries without panicking.
    assert_eq!(cache.cached_under("/music", 1).len(), 1);
    assert!(cache.cached_under("/music", 0).is_empty());
    assert!(cache.cached_under("", 10).is_empty());

    // Trailing slashes normalize identically to clean roots.
    let mut slashed: Vec<String> = cache.cached_under("/music/", 100).into_iter().map(|(path, ..)| path).collect();
    slashed.sort();
    assert_eq!(slashed, ["/MUSIC/Bea/02.flac", "/music/Ada/01.mp3"]);
    let mut multi_slashed: Vec<String> =
        cache.cached_under("/music///", 100).into_iter().map(|(path, ..)| path).collect();
    multi_slashed.sort();
    assert_eq!(multi_slashed, ["/MUSIC/Bea/02.flac", "/music/Ada/01.mp3"]);

    // Root slash and repeated slashes match everywhere except concealed paths.
    let mut root_found: Vec<String> = cache.cached_under("/", 100).into_iter().map(|(path, ..)| path).collect();
    root_found.sort();
    assert_eq!(root_found, ["/MUSIC/Bea/02.flac", "/music/Ada/01.mp3", "/musicbox/trap.mp3", "/other/out.mp3"]);
    let mut triple_root: Vec<String> = cache.cached_under("///", 100).into_iter().map(|(path, ..)| path).collect();
    triple_root.sort();
    assert_eq!(triple_root, root_found);
}

#[test]
fn prune_under_if_current_drops_absent_entries_in_scope_and_honors_epoch() {
    let cache = Cache::default();
    cache.put("/music/Ada/01.mp3".into(), 100, 1, entry("One", "Ada", Codec::Mp3));
    cache.put("/MUSIC/Bea/02.flac".into(), 200, 2, entry("Two", "Bea", Codec::Flac));
    cache.put("/music/gone.mp3".into(), 50, 3, entry("Gone", "Ghost", Codec::Mp3));
    cache.put("/musicbox/keep.mp3".into(), 90, 4, entry("Keep", "Box", Codec::Mp3));
    cache.put("/other/out.mp3".into(), 95, 5, entry("Out", "Other", Codec::Mp3));

    // Stale epoch skips pruning completely.
    let stale_epoch = cache.epoch();
    cache.forget("/unrelated/file.mp3");
    assert_eq!(cache.prune_under_if_current("/music/", ["/music/Ada/01.mp3"], stale_epoch), 0);
    assert!(cache.peek("/music/gone.mp3").is_some());

    // Current epoch prunes absent songs inside root while keeping outside.
    let current = cache.epoch();
    let dropped = cache.prune_under_if_current("/music/", ["/music/ada/01.mp3"], current);
    assert_eq!(dropped, 2);
    assert!(cache.is_dirty());
    assert!(cache.peek("/music/Ada/01.mp3").is_some());
    assert!(cache.peek("/MUSIC/Bea/02.flac").is_none());
    assert!(cache.peek("/music/gone.mp3").is_none());
    assert!(cache.peek("/musicbox/keep.mp3").is_some());
    assert!(cache.peek("/other/out.mp3").is_some());
}
