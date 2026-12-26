use super::*;

#[test]
fn a_song_is_searched_for_once_until_a_list_changes() {
    let store = Playlists::default();
    let night = store.create("Night", &[]).unwrap();
    let road = store.create("Road", &[]).unwrap();
    for path in ["/music/a.mp3", "/music/Été.mp3"] {
        store.add_track(&road, path).unwrap();
    }
    let (_, before) = store.work();
    for _ in 0..3 {
        assert_eq!(store.position(&road, "/music/ÉTÉ.mp3"), Some((1, 2)));
        assert!(store.contains(&road, "/music/ÉTÉ.mp3") && !store.contains(&night, "/music/ÉTÉ.mp3"));
        assert_eq!(store.user_playlists_holding("/music/ÉTÉ.mp3"), 1);
    }
    assert_eq!(store.work().1 - before, 1);

    store.add_track(&night, "/music/été.mp3").unwrap();
    assert!(store.contains(&night, "/music/ÉTÉ.mp3"));
    assert_eq!(store.user_playlists_holding("/music/ÉTÉ.mp3"), 2);
    store.remove_track(&road, "/music/a.mp3").unwrap();
    assert_eq!(store.position(&road, "/music/ÉTÉ.mp3"), Some((0, 1)));
    store.delete(&night).unwrap();
    assert_eq!(store.user_playlists_holding("/music/ÉTÉ.mp3"), 1);
    assert_eq!(store.position(&night, "/music/ÉTÉ.mp3"), None);
    let briefs = store.briefs();
    assert_eq!(briefs.iter().map(|brief| (brief.is_system, brief.tracks)).collect::<Vec<_>>(), [(true, 0), (false, 1)]);
    assert_eq!(store.brief(&road).as_ref(), briefs.get(1));
}
