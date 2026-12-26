use std::sync::Arc;

use server::music::playlists::Playlists;
use server::state::{FinishedJob, Job, Kind, Subject};
use server::toast::Toast;

use super::music;
use crate::tests::Bench;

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
