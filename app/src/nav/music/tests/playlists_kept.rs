use std::sync::Arc;

use server::card::dirs;
use server::lock::LockExt;
use server::music::playlists::Playlists;
use server::state::{FinishedJob, Job, Kind, Line, Subject};
use server::storage::PLAYLISTS_FILE;
use server::toast::Toast;
use ui::Language;
use ui::model::{Top, Touch};

use super::music;
use crate::tests::{Bench, ReadOnly, SlowFs};
use crate::whole::FsExt;

/// The toast raised since the last look, as it reads.
fn said(bench: &Bench) -> Option<(Toast, String)> {
    bench.app.refusals.take_toast().map(|raised| (raised.toast, raised.text()))
}

#[test]
fn playlists_a_rename_made_too_large_to_save_say_so_once() {
    let mut bench = music("music-playlists-outgrown", &["a.wav"]);
    bench.nav.music.playlists = Arc::new(Playlists::with_max_bytes(80));
    bench.screens();
    bench.nav.music.playlists.toggle_favorite("/music/a.wav").unwrap();
    bench.screens();
    assert!(!bench.nav.music.playlists.is_dirty() && said(&bench).is_none());

    let (from, to) = ("/music/a.wav", "/music/a name longer than its file allows.wav");
    let renamed = Job::new(Kind::Rename, Subject::Path(from.into()));
    bench.nav.music.on_job_ended(&bench.app, &FinishedJob::done_moved(renamed, vec![(from.into(), to.into())]));
    bench.screens();
    bench.screens();
    assert_eq!(said(&bench), Some((Toast::PlaylistsNotSaved, "Playlists not saved: file too large".into())));
    for _ in 0..3 {
        bench.screens();
        assert_eq!(said(&bench), None);
    }
    assert!(bench.nav.music.playlists.is_favorite(to));
    bench.app.music.quit();
}

#[test]
fn playlists_of_a_later_version_refuse_edits_and_say_why() {
    let mut bench = music("music-playlists-later", &["a.wav"]);
    bench.app.sd.mkdirs(dirs::APP).unwrap();
    bench.app.sd.write_all(PLAYLISTS_FILE, b"playlists\t2\nlist\tfavorites\n").unwrap();
    // As after a start, with a song favorited at once.
    bench.nav.music.playlists = Arc::default();
    bench.nav.music.toggle_favorite_now(&bench.app, "/music/a.wav");
    bench.screens();
    bench.screens();
    let cause = "playlists made by a later version";
    assert_eq!(said(&bench), Some((Toast::NotChanged, format!("Not changed: {cause}"))));

    bench.nav.music.finish_new_playlist(&bench.app, "Road", None, false);
    assert_eq!(said(&bench), Some((Toast::NotCreated, format!("Not created: {cause}"))));
    bench.nav.music.toggle_favorite_now(&bench.app, "/music/a.wav");
    assert_eq!(said(&bench), Some((Toast::NotChanged, format!("Not changed: {cause}"))));
    bench.screens();
    assert!(said(&bench).is_none() && bench.nav.music.playlists.snapshot().len() == 1);
    bench.app.music.quit();
}

/// The toast after a load that follows `early` edits.
fn told_after_the_load(name: &str, saved: &str, most: usize, early: impl Fn(&Bench)) -> Option<(Toast, String)> {
    let mut bench = music(name, &["a.wav"]);
    bench.app.sd.mkdirs(dirs::APP).unwrap();
    // Without its sum the file is read as damaged.
    bench.app.sd.write_all(PLAYLISTS_FILE, format!("playlists\t1\n{saved}").as_bytes()).unwrap();
    bench.nav.music.playlists = Arc::new(Playlists::with_max_bytes(most));
    early(&bench);
    bench.screens();
    bench.screens_at_rest();
    assert!(bench.nav.music.playlists.is_loaded());
    let told = said(&bench);
    bench.screens();
    assert!(said(&bench).is_none(), "{name}: told once");
    bench.app.music.quit();
    told
}

#[test]
fn playlists_an_early_edit_without_room_is_told_for_what_it_was() {
    let star = |bench: &Bench| assert!(bench.nav.music.playlists.toggle_favorite("/music/a.wav").unwrap());
    let list = |bench: &Bench| drop(bench.nav.music.playlists.create("Zed", &[]).unwrap());
    let short = "p\tfavorites\ts\t\np\tu-1\tu\tA list with a name that takes up room\n";
    let told = told_after_the_load("music-playlists-early-star", short, 100, star);
    assert_eq!(told, Some((Toast::NotChanged, "Not changed: file too large".into())));
    let told = told_after_the_load("music-playlists-early-list", short, 99, list);
    assert_eq!(told, Some((Toast::NotCreated, "Not created: file too large".into())));

    let songs = (0..2000).map(|at| format!("t\t/music/{at}.mp3\n")).collect::<Vec<_>>().concat();
    let told =
        told_after_the_load("music-playlists-early-songs", &format!("p\tfavorites\ts\t\n{songs}"), 2 << 20, star);
    assert_eq!(told, Some((Toast::NotChanged, "Not changed: the playlist is full".into())));
    let lists = (1..64).map(|at| format!("p\tu-{at}\tu\tList {at}\n")).collect::<Vec<_>>().concat();
    let told =
        told_after_the_load("music-playlists-early-lists", &format!("p\tfavorites\ts\t\n{lists}"), 2 << 20, list);
    assert_eq!(told, Some((Toast::NotCreated, "Not created: no room for another playlist".into())));
}

#[test]
fn playlists_a_full_card_cannot_take_say_so_once_and_at_closing() {
    let mut bench = music("music-playlists-full-card", &["a.wav"]);
    bench.screens_at_rest();
    let card = SlowFs::new(bench.app.sd.clone());
    bench.app.sd = card.clone();
    card.refused.locked().push("create");
    bench.nav.music.toggle_favorite_now(&bench.app, "/music/a.wav");
    bench.screens();
    bench.screens();
    let not_saved = |cause: &str| Some((Toast::PlaylistsNotSaved, format!("Playlists not saved: {cause}")));
    assert_eq!(said(&bench), not_saved("not enough space"));
    for _ in 0..3 {
        bench.nav.music.flush_playlists_soon(&bench.app);
        bench.screens();
        assert_eq!(said(&bench), None);
    }
    let lines = |bench: &Bench| {
        let text = |line: &Line| line.text(Language::DEFAULT.locale());
        bench.app.state.with_log_since(0, |fresh| fresh.lines.map(text).filter(|line| line.starts_with("SAVE")).count())
    };
    assert_eq!(lines(&bench), 1);

    // Write-protected as the app closes.
    bench.app.sd = ReadOnly::card("music-playlists-full-card");
    bench.nav.music.keep_cache(&bench.app);
    assert_eq!(lines(&bench), 2);
    bench.app.music.quit();
}

#[test]
fn playlists_of_a_later_version_say_so_on_their_screen() {
    let mut bench = music("music-playlists-later-screen", &["a.wav"]);
    let summary = |bench: &mut Bench| {
        let Top::Files(list) = bench.screens().0.body else { panic!("no list") };
        list.summary
    };
    bench.tap(Touch::Filter(3));
    assert_eq!(summary(&mut bench), "1 playlist");
    bench.app.sd.mkdirs(dirs::APP).unwrap();
    bench.app.sd.write_all(PLAYLISTS_FILE, b"playlists\t2\nlist\tfavorites\n").unwrap();
    (bench.nav.music.playlists, bench.nav.music.playlist_io) = Default::default();
    bench.screens();
    bench.screens_at_rest();
    assert_eq!(summary(&mut bench), "From a newer KGB");
    bench.app.music.quit();
}
