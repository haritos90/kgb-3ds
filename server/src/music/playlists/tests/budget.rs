use super::*;

#[test]
fn byte_budget_refuses_overflowing_mutations_and_round_trips_losslessly() {
    let fs = card("playlists-byte-budget");
    let seed = Playlists::default();
    let mix = seed.create("Mix\\1", &[]).unwrap();
    seed.add_track(&mix, "/music/a\t1.mp3").unwrap();
    seed.add_track(&mix, "/music/b.mp3").unwrap();
    let exact = format::encoded_bytes(&seed.snapshot());
    assert_eq!(exact, encode(&seed.snapshot(), usize::MAX).len());

    // Store capped at exact size refuses any growing edit.
    let store = Playlists::with_max_bytes(exact);
    store.load(&fs, &state());
    let id = store.create("Mix\\1", &[]).unwrap();
    assert_eq!(store.add_track(&id, "/music/a\t1.mp3"), Ok(true));
    assert_eq!(store.add_track(&id, "/music/b.mp3"), Ok(true));
    assert_eq!(format::encoded_bytes(&store.snapshot()), exact);
    assert!(store.save(&fs).unwrap());

    let before = store.snapshot();
    let rev = store.revision();
    assert_eq!(store.add_track(&id, "/music/c.mp3"), Err(PlaylistError::TooLarge));
    assert_eq!(store.toggle_favorite("/music/c.mp3"), Err(PlaylistError::TooLarge));
    assert_eq!(store.toggle_track(&id, "/music/c.mp3"), Err(PlaylistError::TooLarge));
    assert_eq!(store.create("Second", &[]), Err(PlaylistError::TooLarge));
    assert_eq!(store.rename(&id, "Much Longer Name", &[]), Err(PlaylistError::TooLarge));
    assert_eq!(store.snapshot(), before, "refused edits leave memory intact");
    assert_eq!(store.revision(), rev);
    assert!(!store.is_dirty());

    // Shorter rename stays within budget and round-trips losslessly.
    assert_eq!(store.rename(&id, "Mix", &[]), Ok(()));
    assert!(store.save(&fs).unwrap());
    let reloaded = Playlists::with_max_bytes(exact);
    reloaded.load(&fs, &state());
    assert_eq!(reloaded.snapshot(), store.snapshot());
    assert!(encode(&reloaded.snapshot(), exact).len() <= exact);
}

#[test]
fn defensive_encode_breaks_outer_loop_without_empty_trailing_headers() {
    let lists = vec![
        Playlist {
            id: FAVORITES_ID.into(),
            name: String::new(),
            is_system: true,
            tracks: vec!["/music/fav.mp3".into()],
        },
        Playlist {
            id: "u-1".into(),
            name: "First".into(),
            is_system: false,
            tracks: vec!["/music/track_one.mp3".into(), "/music/very_long_second_track_name.mp3".into()],
        },
        Playlist { id: "u-2".into(), name: "Two".into(), is_system: false, tracks: vec!["/music/tiny.mp3".into()] },
    ];
    // Cap fits u-2 entirely while truncating u-1 track 2.
    let one_track =
        vec![lists[0].clone(), Playlist { tracks: vec!["/music/track_one.mp3".into()], ..lists[1].clone() }];
    let cap_mid = format::encoded_bytes(&one_track) + 32;
    let mid_encoded = encode(&lists, cap_mid);
    assert!(mid_encoded.len() <= cap_mid);
    let mid_decoded = decode(mid_encoded.as_bytes()).expect("valid crc after truncation");
    assert_eq!(mid_decoded, one_track, "subsequent playlist omitted after outer break");

    // Dropping u-1 first track also drops its empty header.
    let only_fav = vec![lists[0].clone()];
    let cap_head = format::encoded_bytes(&only_fav) + 20;
    let head_encoded = encode(&lists, cap_head);
    assert!(head_encoded.len() <= cap_head);
    let head_decoded = decode(head_encoded.as_bytes()).expect("valid crc after header drop");
    assert_eq!(head_decoded, only_fav, "orphaned empty header popped cleanly");
}

#[test]
fn create_exact_budget_boundary_refuses_one_short_without_burning_id() {
    let probe = Playlists::default();
    let expected_id = probe.create("Alpha", &[]).unwrap();
    assert_eq!(expected_id, "u-1");
    let exact = format::encoded_bytes(&probe.snapshot());
    assert_eq!(exact, encode(&probe.snapshot(), usize::MAX).len());

    // Exact cap succeeds; one byte shorter refuses without burning u-1.
    let at_cap = Playlists::with_max_bytes(exact);
    assert_eq!(at_cap.create("Alpha", &[]), Ok("u-1".into()));

    let short = Playlists::with_max_bytes(exact - 1);
    assert_eq!(short.create("Alpha", &[]), Err(PlaylistError::TooLarge));
    assert_eq!(short.create("Alph", &[]), Ok("u-1".into()), "refused create must not burn next_id");

    // Rename exact boundary succeeds at cap and refuses one short.
    let rename_probe = Playlists::default();
    let rid = rename_probe.create("Longer", &[]).unwrap();
    let exact_rename = format::encoded_bytes(&rename_probe.snapshot());
    assert_eq!(rid, "u-1");
    let rename_at = Playlists::with_max_bytes(exact_rename);
    let id_at = rename_at.create("Al", &[]).unwrap();
    assert_eq!(rename_at.rename(&id_at, "Longer", &[]), Ok(()));

    let rename_short = Playlists::with_max_bytes(exact_rename - 1);
    let id_short = rename_short.create("Al", &[]).unwrap();
    assert_eq!(rename_short.rename(&id_short, "Longer", &[]), Err(PlaylistError::TooLarge));
    assert_eq!(rename_short.playlist(&id_short).unwrap().name, "Al");
}

#[test]
fn add_track_crossing_ten_lines_counts_footer_digit_growth() {
    let probe = Playlists::default();
    let list = probe.create("Ten", &[]).unwrap();
    for i in 0..8 {
        probe.add_track(&list, &format!("/music/t{i}.mp3")).unwrap();
    }
    let exact_ten = format::encoded_bytes(&probe.snapshot());
    assert_eq!(exact_ten, encode(&probe.snapshot(), usize::MAX).len());

    // Tenth line adds one footer digit, failing at exact-1.
    let tight = Playlists::with_max_bytes(exact_ten - 1);
    let id = tight.create("Ten", &[]).unwrap();
    for i in 0..7 {
        assert_eq!(tight.add_track(&id, &format!("/music/t{i}.mp3")), Ok(true));
    }
    assert_eq!(tight.add_track(&id, "/music/t7.mp3"), Err(PlaylistError::TooLarge));
    assert_eq!(tight.playlist(&id).unwrap().tracks.len(), 7);

    // Exact 10-line cap accepts the 8th track losslessly.
    let fit = Playlists::with_max_bytes(exact_ten);
    let fit_id = fit.create("Ten", &[]).unwrap();
    for i in 0..8 {
        assert_eq!(fit.add_track(&fit_id, &format!("/music/t{i}.mp3")), Ok(true));
    }
    assert_eq!(encode(&fit.snapshot(), exact_ten).len(), exact_ten);
}

#[test]
fn oversized_after_remap_allows_shrinking_or_equal_rename_and_refuses_growth() {
    let probe = Playlists::default();
    let pid = probe.create("LongName", &[]).unwrap();
    probe.add_track(&pid, "/a/1.mp3").unwrap();
    let cap = format::encoded_bytes(&probe.snapshot());

    let store = Playlists::with_max_bytes(cap);
    let id = store.create("LongName", &[]).unwrap();
    store.add_track(&id, "/a/1.mp3").unwrap();

    // Prefix remap pushes serialized bytes past cap without failing.
    assert_eq!(store.remap_prefix("/a", "/very/deep/renamed/folder/path"), 1);
    assert!(format::encoded_bytes(&store.snapshot()) > cap);

    // Growing rename is refused while equal and shrinking renames succeed.
    assert_eq!(store.rename(&id, "LongName!", &[]), Err(PlaylistError::TooLarge));
    assert_eq!(store.playlist(&id).unwrap().name, "LongName");
    assert_eq!(store.rename(&id, "SameSize", &[]), Ok(()));
    assert_eq!(store.playlist(&id).unwrap().name, "SameSize");
    assert_eq!(store.rename(&id, "Tiny", &[]), Ok(()));
    assert_eq!(store.playlist(&id).unwrap().name, "Tiny");
}

#[test]
fn preload_replay_enforces_byte_budget_without_clobbering_disk() {
    let fs = card("playlists-replay-budget");
    let seed = Playlists::default();
    seed.load(&fs, &state());
    let kept_id = seed.create("Kept", &[]).unwrap();
    for path in ["/music/kept_one.mp3", "/music/kept_two.mp3", "/music/kept_three.mp3"] {
        seed.add_track(&kept_id, path).unwrap();
    }
    seed.save(&fs).unwrap();
    let disk_bytes = format::encoded_bytes(&seed.snapshot());

    // Case A: overflowing pre-load create and favorite are skipped cleanly.
    let tight_cap = disk_bytes + 4;
    let store_a = Playlists::with_max_bytes(tight_cap);
    let temp = store_a.create("Extra", &[]).unwrap();
    store_a.add_track(&temp, "/music/extra.mp3").unwrap();
    store_a.toggle_favorite("/music/fav_over.mp3").unwrap();
    store_a.load(&fs, &state());
    assert_eq!(store_a.snapshot().len(), 2, "disk playlists preserved, overflow create skipped");
    assert_eq!(
        store_a.playlist(&kept_id).unwrap().tracks,
        ["/music/kept_one.mp3", "/music/kept_two.mp3", "/music/kept_three.mp3"]
    );
    assert!(!store_a.is_favorite("/music/fav_over.mp3"));
    assert!(format::encoded_bytes(&store_a.snapshot()) <= tight_cap);

    // Pre-load create fits while later rename and track overflow.
    let with_small = Playlists::default();
    with_small.load(&fs, &state());
    with_small.create("A", &[]).unwrap();
    let cap_b = format::encoded_bytes(&with_small.snapshot()) + 2;

    let store_b = Playlists::with_max_bytes(cap_b);
    let prov = store_b.create("A", &[]).unwrap();
    store_b.rename(&prov, "WayTooLongPlaylistName", &[]).unwrap();
    store_b.add_track(&prov, "/music/way_too_long_track.mp3").unwrap();
    store_b.load(&fs, &state());
    let lists = store_b.snapshot();
    assert_eq!(lists.len(), 3);
    assert_eq!(lists[1].name, "Kept");
    assert_eq!(lists[1].tracks, ["/music/kept_one.mp3", "/music/kept_two.mp3", "/music/kept_three.mp3"]);
    assert_eq!(lists[2].name, "A", "overflowing replay rename skipped");
    assert!(lists[2].tracks.is_empty(), "overflowing replay add_track skipped");
    assert!(format::encoded_bytes(&lists) <= cap_b);
}
