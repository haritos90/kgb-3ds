//! Tests for multi-disc, mixed-album, and Artist/Album resume sources.

use server::music::cache::{Cache as SongCache, Cached};
use server::music::player::Status;
use server::music::resume::{self, Resume, ResumeSource};
use server::music::tags::Tags;
use server::music::{Codec, Format};
use server::paths;
use ui::model::{Key, Tab, Top, Touch};

use super::read_ahead;
use super::ux::make_wav;
use crate::nav::tests::on;
use crate::tests::{Bench, settled, wav};
use crate::whole::FsExt;

/// Seeds a multi-folder library spanning artists and a shared album.
fn seed_library(bench: &Bench) {
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    let files = [
        ("/music/Ada/Dawn/01.wav", make_wav(40, "Dawn One", "Ada", "Dawn", Some(1))),
        ("/music/Ada/Dawn/02.wav", make_wav(40, "Dawn Two", "Ada", "Dawn", Some(2))),
        ("/music/Ada/Dusk/01.wav", make_wav(40, "Dusk One", "Ada", "Dusk", Some(1))),
        ("/music/CompA/01.wav", make_wav(40, "Mix One", "Kai", "Anthology", Some(1))),
        ("/music/CompB/02.wav", make_wav(40, "Mix Two", "Nora", "Anthology", Some(2))),
    ];
    for (path, bytes) in files {
        bench.app.sd.mkdirs(paths::parent(path)).unwrap();
        bench.app.sd.write_all(path, &bytes).unwrap();
    }
}

fn finish_and_restart(mut bench: Bench) -> Bench {
    bench.nav.apply(&mut bench.app);
    bench.app.shut_down();
    bench.nav.keep_music_cache(&bench.app);
    let sd = bench.app.sd.clone();
    drop(bench);
    let mut next = Bench::on(sd);
    read_ahead(&mut next);
    next.tap(Touch::Tab(Tab::Music));
    next.screens();
    next
}

fn seed_cached_folder(bench: &Bench, folder: &str, rows: &[(&str, &str, Option<u32>, Option<u32>)]) {
    let sound = wav();
    let format = Format { codec: Codec::Wav, rate: 8000, channels: 1, kbps: 128, frames: Some(800) };
    let cache = SongCache::default();
    cache.load(bench.app.sd.as_ref());
    for &(name, album, disc, track) in rows {
        let path = format!("{folder}/{name}");
        bench.app.sd.mkdirs(paths::parent(&path)).unwrap();
        bench.app.sd.write_all(&path, &sound).unwrap();
        let mtime = bench.app.sd.stat(&path).unwrap().mtime.unwrap_or(0);
        let tags = Tags { title: name.into(), album: album.into(), track, disc, ..Tags::default() };
        cache.put(path, sound.len() as u64, mtime, Cached::Song { tags, format });
    }
    cache.save(bench.app.sd.as_ref()).unwrap();
}

#[test]
fn resuming_multi_disc_folder_restores_canonical_order() {
    let bench = on("resume-multi-disc-order", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    seed_cached_folder(
        &bench,
        "/music/double",
        &[
            ("d2t2.wav", "Voyage", Some(2), Some(2)),
            ("d1t10.wav", "Voyage", Some(1), Some(10)),
            ("bonus.wav", "Voyage", None, None),
            ("d2t1.wav", "Voyage", Some(2), Some(1)),
            ("d1t2.wav", "Voyage", Some(1), Some(2)),
            ("d1t1.wav", "Voyage", Some(1), Some(1)),
        ],
    );

    for source in [ResumeSource::Folder("/music/double".into()), ResumeSource::Single] {
        resume::save(
            bench.app.sd.as_ref(),
            &Resume {
                track_path: "/music/double/d2t1.wav".into(),
                title: "d2t1.wav".into(),
                artist: String::new(),
                elapsed_ms: 0,
                length_ms: Some(100),
                source,
            },
        )
        .unwrap();
        let mut fresh = Bench::on(bench.app.sd.clone());
        read_ahead(&mut fresh);
        fresh.tap(Touch::Tab(Tab::Music));
        fresh.screens();
        fresh.tap(Touch::Playing);
        fresh.screens();
        settled(&fresh.app);
        let view = fresh.app.music.view();
        let queued: Vec<&str> = view.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
        assert_eq!(
            queued,
            [
                "/music/double/d1t1.wav",
                "/music/double/d1t2.wav",
                "/music/double/d1t10.wav",
                "/music/double/d2t1.wav",
                "/music/double/d2t2.wav",
                "/music/double/bonus.wav",
            ]
        );
        assert_eq!(view.now, Some(3), "resumes at d2t1 index 3");
        fresh.app.music.quit();
    }
}

#[test]
fn resuming_mixed_album_folder_restores_canonical_order() {
    let bench = on("resume-mixed-album-order", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    seed_cached_folder(
        &bench,
        "/music/mixed",
        &[
            ("b1.wav", "Album 10", Some(1), Some(1)),
            ("a2.wav", "album 2", Some(1), Some(2)),
            ("loose_10.wav", "", None, None),
            ("a1.wav", "Album 2", Some(1), Some(1)),
            ("b_d2.wav", "Album 10", Some(2), Some(1)),
            ("loose_2.wav", "", None, None),
        ],
    );
    resume::save(
        bench.app.sd.as_ref(),
        &Resume {
            track_path: "/music/mixed/b_d2.wav".into(),
            title: "b_d2.wav".into(),
            artist: String::new(),
            elapsed_ms: 0,
            length_ms: Some(100),
            source: ResumeSource::Folder("/music/mixed".into()),
        },
    )
    .unwrap();
    let mut fresh = Bench::on(bench.app.sd.clone());
    read_ahead(&mut fresh);
    fresh.tap(Touch::Tab(Tab::Music));
    fresh.screens();
    fresh.tap(Touch::Playing);
    fresh.screens();
    settled(&fresh.app);
    let view = fresh.app.music.view();
    let queued: Vec<&str> = view.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(
        queued,
        [
            "/music/mixed/a1.wav",
            "/music/mixed/a2.wav",
            "/music/mixed/b1.wav",
            "/music/mixed/b_d2.wav",
            "/music/mixed/loose_2.wav",
            "/music/mixed/loose_10.wav",
        ]
    );
    assert_eq!(view.now, Some(3), "resumes at b_d2 index 3");
    fresh.app.music.quit();
}

#[test]
fn artist_and_artist_album_sources_survive_restart() {
    // 1. Artist All songs spans Dawn and Dusk.
    let mut first = on("resume-artist-source", Tab::Home);
    seed_library(&first);
    read_ahead(&mut first);
    first.tap(Touch::Tab(Tab::Music));
    first.tap(Touch::Filter(1));
    first.screens();
    first.press(Key::A);
    first.press(Key::A);
    first.press(Key::Down);
    first.press(Key::Down);
    first.press(Key::A);
    settled(&first.app);
    first.press(Key::Right);
    settled(&first.app);

    let mut second = finish_and_restart(first);
    let saved = resume::load(second.app.sd.as_ref()).expect("artist resume persisted");
    assert_eq!(saved.track_path, "/music/Ada/Dusk/01.wav");
    assert_eq!(saved.source, ResumeSource::Artist("Ada".into()));
    assert!((9_000..=11_000).contains(&saved.elapsed_ms));

    second.tap(Touch::Playing);
    let (top_now, _) = second.screens();
    assert!(matches!(top_now.body, Top::Playing(_)));
    settled(&second.app);
    let view = second.app.music.view();
    assert_eq!(view.status, Status::Playing);
    assert_eq!(view.now, Some(2));
    assert!((9_000..=11_000).contains(&view.elapsed));
    assert_eq!(second.nav.music.resume.active_source(), &ResumeSource::Artist("Ada".into()));
    let queued: Vec<&str> = view.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(queued, ["/music/Ada/Dawn/01.wav", "/music/Ada/Dawn/02.wav", "/music/Ada/Dusk/01.wav"]);

    // 2. ArtistAlbum source restores exact album queue across restart.
    second.press(Key::B);
    second.tap(Touch::Filter(1));
    second.screens();
    second.press(Key::A);
    second.press(Key::Down);
    second.press(Key::A);
    second.press(Key::Down);
    second.press(Key::A);
    settled(&second.app);
    second.press(Key::Right);
    settled(&second.app);

    let mut third = finish_and_restart(second);
    let saved_aa = resume::load(third.app.sd.as_ref()).expect("artist_album resume persisted");
    assert_eq!(saved_aa.source, ResumeSource::ArtistAlbum { artist: "Ada".into(), album: "Dawn".into() });
    third.tap(Touch::Playing);
    third.screens();
    settled(&third.app);
    let view = third.app.music.view();
    assert_eq!(view.now, Some(1));
    assert_eq!(
        third.nav.music.resume.active_source(),
        &ResumeSource::ArtistAlbum { artist: "Ada".into(), album: "Dawn".into() }
    );
    let queued: Vec<&str> = view.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(queued, ["/music/Ada/Dawn/01.wav", "/music/Ada/Dawn/02.wav"]);
    third.app.music.quit();
}

#[test]
fn album_source_survives_restart_and_falls_back_to_single_when_moved_out() {
    let mut first = on("resume-album-source", Tab::Home);
    seed_library(&first);
    read_ahead(&mut first);
    first.tap(Touch::Tab(Tab::Music));
    first.tap(Touch::Filter(2));
    first.screens();
    first.press(Key::A);
    first.press(Key::Down);
    first.press(Key::A);
    settled(&first.app);
    first.press(Key::Right);
    settled(&first.app);

    let mut second = finish_and_restart(first);
    let saved = resume::load(second.app.sd.as_ref()).expect("album resume persisted");
    assert_eq!(saved.source, ResumeSource::Album("Anthology".into()));
    second.tap(Touch::Playing);
    second.screens();
    settled(&second.app);
    let view = second.app.music.view();
    assert_eq!(view.now, Some(1));
    assert!((9_000..=11_000).contains(&view.elapsed));
    assert_eq!(second.nav.music.resume.active_source(), &ResumeSource::Album("Anthology".into()));
    let queued: Vec<&str> = view.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(queued, ["/music/CompA/01.wav", "/music/CompB/02.wav"]);

    // Track moved outside music root falls back to Single.
    second.app.music.quit();
    let sd = second.app.sd.clone();
    drop(second);
    sd.mkdirs("/outside").unwrap();
    sd.rename("/music/CompB/02.wav", "/outside/02.wav").unwrap();
    sd.write_all("/outside/01.wav", &wav()).unwrap();
    resume::save(
        sd.as_ref(),
        &Resume {
            track_path: "/outside/02.wav".into(),
            title: "Mix Two".into(),
            artist: "Nora".into(),
            elapsed_ms: 6_000,
            length_ms: Some(40_000),
            source: ResumeSource::Album("Anthology".into()),
        },
    )
    .unwrap();
    let mut fallback = Bench::on(sd);
    read_ahead(&mut fallback);
    fallback.tap(Touch::Tab(Tab::Music));
    fallback.screens();
    fallback.tap(Touch::Playing);
    fallback.screens();
    settled(&fallback.app);
    assert_eq!(fallback.nav.music.resume.active_source(), &ResumeSource::Single);
    let view = fallback.app.music.view();
    assert_eq!(view.now, Some(1));
    let queued: Vec<&str> = view.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(queued, ["/outside/01.wav", "/outside/02.wav"]);
    fallback.app.music.quit();
}

#[test]
fn group_options_play_all_persists_artist_and_album_sources() {
    let mut bench = on("resume-group-options", Tab::Home);
    seed_library(&bench);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));

    // Artists -> Ada -> X -> Play all stores Artist("Ada").
    bench.tap(Touch::Filter(1));
    bench.screens();
    bench.press(Key::X);
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.nav.music.resume.active_source(), &ResumeSource::Artist("Ada".into()));

    // Albums -> Anthology -> X -> Play all stores Album("Anthology").
    bench.press(Key::B);
    bench.tap(Touch::Filter(2));
    bench.screens();
    bench.press(Key::X);
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.nav.music.resume.active_source(), &ResumeSource::Album("Anthology".into()));
    bench.app.music.quit();
}

#[test]
fn homonym_and_album_artist_sources_restore_distinct_queues_across_restart() {
    let seed = on("resume-homonym-album-artist", Tab::Home);
    seed.app.sd.mkdirs("/3ds").unwrap();
    seed.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    let sound = wav();
    let format = Format { codec: Codec::Wav, rate: 8_000, channels: 1, kbps: 128, frames: Some(800) };
    let cache = SongCache::default();
    cache.load(seed.app.sd.as_ref());
    let rows = [
        ("/music/A/01.wav", "Alpha Feat", "Alpha feat. Guest", "Alpha", "Greatest Hits", 1),
        ("/music/A/02.wav", "Alpha Solo", "Alpha", "Alpha", "Greatest Hits", 2),
        ("/music/B/01.wav", "Beta One", "Beta", "Beta", "Greatest Hits", 1),
        ("/music/B/02.wav", "Beta Two", "Beta", "Beta", "Greatest Hits", 2),
        ("/music/V/01.wav", "Comp One", "Kai", "", "Greatest Hits", 1),
        ("/music/V/02.wav", "Comp Two", "Nora", "", "Greatest Hits", 2),
    ];
    for (path, title, artist, album_artist, album, track) in rows {
        seed.app.sd.mkdirs(paths::parent(path)).unwrap();
        seed.app.sd.write_all(path, &sound).unwrap();
        let mtime = seed.app.sd.stat(path).unwrap().mtime.unwrap_or(0);
        let tags = Tags {
            title: title.into(),
            artist: artist.into(),
            album_artist: album_artist.into(),
            album: album.into(),
            track: Some(track),
            disc: Some(1),
        };
        cache.put(path.into(), sound.len() as u64, mtime, Cached::Song { tags, format });
    }
    cache.save(seed.app.sd.as_ref()).unwrap();

    // 1. Beta's homonym album saves ArtistAlbum and restores only Beta.
    let mut first = Bench::on(seed.app.sd.clone());
    read_ahead(&mut first);
    first.tap(Touch::Tab(Tab::Music));
    first.tap(Touch::Filter(2));
    first.screens();
    first.press(Key::Down);
    first.press(Key::A);
    first.press(Key::Down);
    first.press(Key::A);
    settled(&first.app);

    let mut second = finish_and_restart(first);
    let saved_beta = resume::load(second.app.sd.as_ref()).expect("beta homonym resume persisted");
    assert_eq!(saved_beta.source, ResumeSource::ArtistAlbum { artist: "Beta".into(), album: "Greatest Hits".into() });
    second.tap(Touch::Playing);
    second.screens();
    settled(&second.app);
    let view = second.app.music.view();
    let queued: Vec<&str> = view.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(queued, ["/music/B/01.wav", "/music/B/02.wav"]);
    assert_eq!(view.now, Some(1));

    // 2. Various-artists homonym saves Album and skips Alpha's bucket.
    second.press(Key::B);
    second.tap(Touch::Filter(2));
    second.screens();
    second.press(Key::Down);
    second.press(Key::Down);
    second.press(Key::A);
    second.press(Key::Down);
    second.press(Key::A);
    settled(&second.app);

    let mut third = finish_and_restart(second);
    let saved_va = resume::load(third.app.sd.as_ref()).expect("various homonym resume persisted");
    assert_eq!(saved_va.source, ResumeSource::Album("Greatest Hits".into()));
    third.tap(Touch::Playing);
    third.screens();
    settled(&third.app);
    let view = third.app.music.view();
    let queued: Vec<&str> = view.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(queued, ["/music/V/01.wav", "/music/V/02.wav"]);
    assert_eq!(view.now, Some(1));

    // 3. Artist resume matches featured track grouped under album_artist.
    third.press(Key::B);
    third.tap(Touch::Filter(1));
    third.screens();
    third.press(Key::A);
    third.press(Key::A);
    settled(&third.app);

    let mut fourth = finish_and_restart(third);
    let saved_alpha = resume::load(fourth.app.sd.as_ref()).expect("album_artist resume persisted");
    assert_eq!(saved_alpha.track_path, "/music/A/01.wav");
    assert_eq!(saved_alpha.source, ResumeSource::Artist("Alpha".into()));
    fourth.tap(Touch::Playing);
    fourth.screens();
    settled(&fourth.app);
    let view = fourth.app.music.view();
    let queued: Vec<&str> = view.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(queued, ["/music/A/01.wav", "/music/A/02.wav"]);
    assert_eq!(view.now, Some(0));
    fourth.app.music.quit();
}

#[test]
fn resuming_a_playlist_leaves_out_the_songs_that_are_gone() {
    let bench = on("resume-playlist-gone", Tab::Home);
    seed_library(&bench);
    bench.nav.music.playlists.load(bench.app.sd.as_ref(), &bench.app.state);
    let id = bench.nav.music.playlists.create("Mix", &[]).unwrap();
    for path in ["/music/CompA/01.wav", "/music/CompB/02.wav", "/music/Ada/Dawn/01.wav", "/music/Ada/Dawn/02.wav"] {
        bench.nav.music.playlists.add_track(&id, path).unwrap();
    }
    for gone in ["/music/CompA/01.wav", "/music/Ada/Dawn/01.wav"] {
        bench.app.sd.remove_file(gone).unwrap();
    }
    let saved = Resume {
        track_path: "/music/CompB/02.wav".into(),
        title: "Mix Two".into(),
        artist: String::new(),
        elapsed_ms: 0,
        length_ms: Some(40_000),
        source: ResumeSource::Playlist(id.clone()),
    };
    resume::save(bench.app.sd.as_ref(), &saved).unwrap();
    let mut next = finish_and_restart(bench);
    next.tap(Touch::Playing);
    next.screens();
    settled(&next.app);
    let view = next.app.music.view();
    let queued: Vec<&str> = view.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
    assert_eq!((queued, view.now), (vec!["/music/CompB/02.wav", "/music/Ada/Dawn/02.wav"], Some(0)));
    assert_eq!(next.nav.music.resume.active_source(), &ResumeSource::Playlist(id));
    next.app.music.quit();
}
