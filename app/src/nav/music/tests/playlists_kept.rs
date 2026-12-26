use std::sync::Arc;

use server::card::dirs;
use server::music::playlists::Playlists;
use server::state::{FinishedJob, Job, Kind, Subject};
use server::storage::PLAYLISTS_FILE;
use server::toast::Toast;

use super::music;
use crate::tests::Bench;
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
