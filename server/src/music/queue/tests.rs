use super::*;

fn tracks(count: usize) -> Arc<[Track]> {
    (0..count)
        .map(|i| Track { path: format!("/music/{i}.mp3"), title: i.to_string(), detail: String::new(), millis: None })
        .collect()
}

/// The places songs play in when each ends by itself.
fn natural(queue: &mut Queue, steps: usize) -> Vec<usize> {
    let mut heard = vec![queue.now().unwrap()];
    for _ in 1..steps {
        let Some(next) = queue.after(queue.place().0) else { break };
        queue.go(next);
        heard.push(queue.now().unwrap());
    }
    heard
}

#[test]
fn repeat_off_ends_after_the_last_song() {
    let mut queue = Queue::new(tracks(4), 1, 7);
    assert_eq!(natural(&mut queue, 10), [1, 2, 3]);
    assert_eq!(queue.skip(), None);
    assert_eq!(queue.upcoming().count(), 0);
}

#[test]
fn repeat_folder_starts_again_and_repeat_song_stays() {
    let mut queue = Queue::new(tracks(3), 1, 7);
    queue.set_repeat(Repeat::Folder);
    assert_eq!(natural(&mut queue, 6), [1, 2, 0, 1, 2, 0]);
    queue.go(2);
    assert_eq!(queue.upcoming().collect::<Vec<_>>(), [0, 1]);
    queue.set_repeat(Repeat::Song);
    assert_eq!(natural(&mut queue, 3), [2, 2, 2]);
    // Next still moves on, while Up next repeats this song.
    assert_eq!(queue.skip(), Some(0));
    assert_eq!(queue.upcoming().collect::<Vec<_>>(), [2]);
}

#[test]
fn repeat_song_upcoming_yields_current_track_for_single_shuffled_and_empty() {
    let mut single = Queue::new(tracks(1), 0, 7);
    assert_eq!(single.upcoming().collect::<Vec<_>>(), Vec::<usize>::new());
    single.set_repeat(Repeat::Song);
    assert_eq!(single.upcoming().collect::<Vec<_>>(), [0]);

    let mut shuffled = Queue::new(tracks(5), 2, 19);
    shuffled.set_shuffle(true);
    shuffled.set_repeat(Repeat::Song);
    assert_eq!(shuffled.upcoming().collect::<Vec<_>>(), [2]);
    shuffled.go(3);
    assert_eq!(shuffled.upcoming().collect::<Vec<_>>(), [shuffled.now().unwrap()]);

    let mut empty = Queue::new(tracks(0), 0, 7);
    empty.set_repeat(Repeat::Song);
    assert_eq!(empty.upcoming().collect::<Vec<_>>(), Vec::<usize>::new());
}

#[test]
fn previous_stays_on_the_first_unless_the_queue_repeats() {
    let mut queue = Queue::new(tracks(3), 0, 7);
    assert_eq!(queue.back(), 0);
    queue.go(2);
    assert_eq!(queue.back(), 1);
    queue.go(0);
    queue.set_repeat(Repeat::Folder);
    assert_eq!(queue.back(), 2);
}

#[test]
fn shuffle_puts_current_first_and_shuffles_all_other_tracks() {
    let mut queue = Queue::new(tracks(9), 3, 42);
    queue.set_shuffle(true);
    assert!(queue.shuffle());
    assert_eq!(queue.now(), Some(3));
    assert_eq!(queue.place(), (0, 9));
    let rest: Vec<usize> = queue.upcoming().collect();
    let mut sorted = rest.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, [0, 1, 2, 4, 5, 6, 7, 8]);
    assert_ne!(rest, sorted, "the seed leaves the order mixed");
    // The same seed mixes the same way.
    let mut again = Queue::new(tracks(9), 3, 42);
    again.set_shuffle(true);
    assert_eq!(again.upcoming().collect::<Vec<_>>(), rest);
    // First upcoming track varies across seeds, never pinned.
    let mut firsts: Vec<usize> = (1..32)
        .map(|seed| {
            let mut mixed = Queue::new(tracks(9), 3, seed);
            mixed.set_shuffle(true);
            mixed.upcoming().next().unwrap()
        })
        .collect();
    firsts.sort_unstable();
    firsts.dedup();
    assert!(firsts.len() >= 4, "order[1] stayed pinned across seeds: {firsts:?}");
    queue.go(5);
    let now = queue.now().unwrap();
    queue.set_shuffle(false);
    assert_eq!(queue.now(), Some(now));
    assert_eq!(queue.place().0, now);
    assert_eq!(queue.upcoming().collect::<Vec<_>>(), (now + 1..9).collect::<Vec<_>>());
}

#[test]
fn a_shuffled_folder_plays_every_song_once_a_round() {
    let mut queue = Queue::new(tracks(6), 2, 3);
    queue.set_shuffle(true);
    queue.set_repeat(Repeat::Folder);
    let mut round = natural(&mut queue, 6);
    assert_eq!(round[0], 2);
    round.sort_unstable();
    assert_eq!(round, [0, 1, 2, 3, 4, 5]);
}

#[test]
fn repeat_folder_wrap_reshuffles_and_avoids_repeating_last_track() {
    for count in [2usize, 6] {
        let mut queue = Queue::new(tracks(count), 0, 99);
        queue.set_shuffle(true);
        queue.set_repeat(Repeat::Folder);
        let mut seen_orders = Vec::new();
        for _ in 0..8 {
            let mut round = Vec::with_capacity(count);
            for slot in 0..count {
                queue.go(slot);
                round.push(queue.now().unwrap());
            }
            let last = *round.last().unwrap();
            let mut sorted = round.clone();
            sorted.sort_unstable();
            assert_eq!(sorted, (0..count).collect::<Vec<_>>());
            seen_orders.push(round);
            let wrapped = queue.advance(count - 1, last);
            assert_eq!(wrapped, Some(0));
            assert_ne!(queue.track_at(0), Some(last), "first track must differ from previous last");
        }
        if count > 2 {
            assert!(seen_orders.windows(2).any(|pair| pair[0] != pair[1]), "rounds should reshuffle");
        }
    }
}

#[test]
fn slot_of_and_go_track_follow_track_across_reorders() {
    let mut queue = Queue::new(tracks(5), 2, 11);
    queue.set_shuffle(true);
    let slot = queue.slot_of(4).unwrap();
    assert_eq!(queue.go_track(4), Some(slot));
    assert_eq!(queue.now(), Some(4));
    queue.set_shuffle(false);
    assert_eq!(queue.slot_of(4), Some(4));
    assert_eq!(queue.place().0, 4);
}

#[test]
fn repeat_cycles_off_folder_song() {
    assert_eq!(Repeat::Off.next(), Repeat::Folder);
    assert_eq!(Repeat::Folder.next(), Repeat::Song);
    assert_eq!(Repeat::Song.next(), Repeat::Off);
}

#[test]
fn staged_wrap_keeps_current_order_and_exposes_next_round_in_upcoming() {
    let mut queue = Queue::new(tracks(6), 0, 77);
    queue.set_shuffle(true);
    queue.set_repeat(Repeat::Folder);
    let round0: Vec<usize> = (0..6).map(|slot| queue.track_at(slot).unwrap()).collect();
    queue.go(5);
    let last = queue.now().unwrap();
    assert_eq!(queue.advance_staged(0, 5, last), Some((1, 0)));
    // Active round stays intact while round 1 is staged.
    assert_eq!(queue.round(), 0);
    assert_eq!(queue.place(), (5, 6));
    assert_eq!(queue.slot_of(last), Some(5));
    assert_eq!((0..6).map(|slot| queue.track_at(slot).unwrap()).collect::<Vec<_>>(), round0);
    let round1 = queue.order_for(1).unwrap().to_vec();
    assert_ne!(round1[0], last);
    assert_eq!(queue.upcoming().collect::<Vec<_>>(), round1[..5]);
    queue.commit_round(1);
    assert_eq!(queue.round(), 1);
    assert_eq!((0..6).map(|slot| queue.track_at(slot).unwrap()).collect::<Vec<_>>(), round1);
    // Turning shuffle or repeat off clears any staged rounds.
    queue.go(5);
    let last1 = queue.now().unwrap();
    assert_eq!(queue.advance_staged(1, 5, last1), Some((2, 0)));
    assert!(queue.order_for(2).is_some());
    queue.set_shuffle(false);
    assert!(queue.order_for(2).is_none());
}

#[test]
fn remap_prefix_updates_matching_paths_without_reallocating_on_noop() {
    let list: Arc<[Track]> = Arc::new([
        Track { path: "/MUSIC/AlbumA/01.wav".into(), title: "One".into(), detail: "Band".into(), millis: Some(1000) },
        Track { path: "/music/AlbumA/02.wav".into(), title: "Two".into(), detail: "Band".into(), millis: Some(2000) },
        Track { path: "/music/AlbumAB/03.wav".into(), title: "Three".into(), detail: String::new(), millis: None },
    ]);
    let mut queue = Queue::new(list, 1, 7);
    let before_ptr = Arc::as_ptr(queue.tracks());

    // Unrelated prefix leaves the backing Arc untouched.
    assert_eq!(queue.remap_prefix("/music/Other", "/music/Moved"), 0);
    assert_eq!(Arc::as_ptr(queue.tracks()), before_ptr);
    assert_eq!(queue.remap_prefix("/music/Album", "/music/Other"), 0);
    assert_eq!(Arc::as_ptr(queue.tracks()), before_ptr);

    // Folder rename remaps descendants case-insensitively without hitting AlbumAB.
    assert_eq!(queue.remap_prefix("/music/albuma", "/music/Renamed"), 2);
    let paths: Vec<&str> = queue.tracks().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(paths, ["/music/Renamed/01.wav", "/music/Renamed/02.wav", "/music/AlbumAB/03.wav"]);
    assert_eq!(queue.now(), Some(1));
    assert_eq!(queue.place(), (1, 3));
    assert_eq!(queue.tracks()[0].title, "One");
    assert_eq!(queue.tracks()[0].millis, Some(1000));

    // Exact file rename updates only the targeted song.
    assert_eq!(queue.remap_prefix("/music/renamed/02.WAV", "/music/Renamed/second.wav"), 1);
    assert_eq!(queue.tracks()[1].path, "/music/Renamed/second.wav");
}
