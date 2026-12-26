use std::sync::Arc;

use server::card::dirs;
use server::lock::LockExt;
use server::music::playlists::Playlists;
use server::platform::Power;
use server::state::{FinishedJob, Job, JobEnd, Kind, Leave, Line, Reach, Subject};
use server::storage::PLAYLISTS_FILE;
use server::toast::Toast;
use ui::Language;
use ui::model::{Tone, Top, Touch};

use super::music;
use crate::nav::confirm::Ask;
use crate::nav::titles::Launch;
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

/// The words at the right of the Playlists screen's strip.
fn summary(bench: &mut Bench) -> (String, Tone) {
    let Top::Files(list) = bench.screens().0.body else { panic!("no list") };
    (list.summary, list.summary_tone)
}

#[test]
fn playlists_edited_during_an_upload_are_saved_before_its_end() {
    let mut bench = music("music-playlists-upload", &["a.wav"]);
    bench.screens_at_rest();
    let upload = Job::new(Kind::Upload, Subject::Path("/other/x.bin".into()));
    let writing = bench.app.state.begin(upload, 1, Reach::Anywhere);
    bench.nav.music.toggle_favorite_now(&bench.app, "/music/a.wav");
    bench.screens_at_rest();
    let saved = Playlists::default();
    saved.load(bench.app.sd.as_ref(), &bench.app.state);
    assert!(saved.is_favorite("/music/a.wav") && !bench.nav.music.playlists.is_dirty());
    writing.end(JobEnd::Done);
    bench.app.music.quit();
}

#[test]
fn playlists_not_saved_say_so_on_their_screen_and_as_the_app_closes() {
    let mut bench = music("music-playlists-unsaved", &["a.wav"]);
    bench.screens_at_rest();
    bench.tap(Touch::Filter(3));
    let card = SlowFs::new(bench.app.sd.clone());
    bench.app.sd = card.clone();
    let warned = |bench: &mut Bench, ask: Ask| {
        bench.nav.open(ask);
        let prompt = bench.screens().1.prompt.expect("a question");
        assert!(prompt.lines.len() <= 3, "more than the card has rows for");
        prompt.lines.iter().any(|line| line.text == "Playlists are not saved." && line.tone == Tone::Warn)
    };
    let leaving = || {
        let held = Ask::Hold { leave: Leave::Exit, jobs: Vec::new(), active: 1 };
        let launch = Ask::Launch(Launch::for_hint_test());
        [held, launch, Ask::Power(Power::Off), Ask::Power(Power::Reboot), Ask::GamePatchingDone { is_on: true }]
    };
    for is_refused in [false, true, false] {
        *card.refused.locked() = if is_refused { vec!["create"] } else { Vec::new() };
        if is_refused {
            bench.nav.music.toggle_favorite_now(&bench.app, "/music/a.wav");
        } else {
            bench.nav.music.flush_playlists_soon(&bench.app);
        }
        bench.screens_at_rest();
        let shown = if is_refused { ("Not saved", Tone::Warn) } else { ("1 playlist", Tone::Muted) };
        assert_eq!(summary(&mut bench), (shown.0.to_string(), shown.1));
        for ask in leaving() {
            assert_eq!(warned(&mut bench, ask), is_refused);
        }
        assert!(!warned(&mut bench, Ask::SignOutAll), "a question that closes nothing");
        // An open question loses the line with the save.
        bench.nav.open(Ask::Power(Power::Off));
    }
    bench.app.music.quit();
}

#[test]
fn playlists_not_saved_take_the_warnings_row_before_a_launch() {
    let mut bench = music("music-playlists-unsaved-launch", &["a.wav"]);
    bench.screens_at_rest();
    let card = SlowFs::new(bench.app.sd.clone());
    bench.app.sd = card.clone();
    card.refused.locked().push("create");
    let upload = Job::new(Kind::Upload, Subject::Path("/other/x.bin".into()));
    let writing = bench.app.state.begin(upload, 1, Reach::Anywhere);
    let said = |bench: &mut Bench| {
        bench.nav.open(Ask::Launch(Launch { jobs: 1, ..Launch::for_hint_test() }));
        let prompt = bench.screens().1.prompt.expect("a question");
        prompt.lines.iter().skip(1).map(|line| line.text.clone()).collect::<Vec<_>>()
    };
    let jobs = "Still running jobs: 1, will be cancelled.";
    assert_eq!(said(&mut bench), ["Warning", jobs]);
    bench.nav.music.toggle_favorite_now(&bench.app, "/music/a.wav");
    assert_eq!(said(&mut bench), ["Playlists are not saved.", jobs]);
    writing.end(JobEnd::Done);
    bench.app.music.quit();
}

#[test]
fn playlists_of_a_later_version_say_so_on_their_screen() {
    let mut bench = music("music-playlists-later-screen", &["a.wav"]);
    bench.tap(Touch::Filter(3));
    assert_eq!(summary(&mut bench), ("1 playlist".into(), Tone::Muted));
    bench.app.sd.mkdirs(dirs::APP).unwrap();
    bench.app.sd.write_all(PLAYLISTS_FILE, b"playlists\t2\nlist\tfavorites\n").unwrap();
    (bench.nav.music.playlists, bench.nav.music.playlist_io) = Default::default();
    bench.screens();
    bench.screens_at_rest();
    assert_eq!(summary(&mut bench), ("From a newer KGB".into(), Tone::Muted));
    bench.app.music.quit();
}
