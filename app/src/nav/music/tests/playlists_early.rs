//! Early playlists held open while the saved ones load.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use server::music::playlists::Playlists;
use server::music::resume::{self, ResumeSource};
use server::state::{Job, JobEnd, Kind, Reach, Subject};
use ui::Label;
use ui::model::{Bottom, Key, Top, Touch};

use super::super::Page;
use super::super::options::ListPage;
use super::super::playlists::{Io, Picker};
use super::super::views::Location;
use super::music;
use crate::language;
use crate::nav::tests::pass_guard;
use crate::tests::{Bench, Held, settled};

const SONG: &str = "/music/a.wav";
/// The saved lists after the load, and the early one.
const LISTS: [(&str, usize); 3] = [("Gym", 1), ("Run", 1), ("Road", 1)];

/// "Gym" and "Run" are saved but not read yet.
fn unread(name: &str) -> Bench {
    let mut bench = music(name, &["a.wav", "b.wav"]);
    let saved = bench.nav.music.playlists.clone();
    for name in ["Gym", "Run"] {
        let id = saved.create(name, &[]).unwrap();
        saved.add_track(&id, "/music/b.wav").unwrap();
    }
    saved.flush(bench.app.sd.as_ref(), &bench.app.state).unwrap();
    bench.nav.music.playlists = Arc::default();
    bench.nav.music.playlist_io = Io::default();
    bench
}

/// The same with "Road" just made, on a slow card.
struct Early {
    bench: Bench,
    held: Option<Held>,
}

impl Early {
    fn new(name: &str) -> Early {
        let bench = unread(name);
        bench.fake.lanes_apart.store(true, Ordering::Relaxed);
        let held = Some(bench.fake.lane_pause.hold());
        let mut early = Early { bench, held };
        early.bench.tap(Touch::Filter(3));
        early.bench.nav.music.finish_new_playlist(&early.bench.app, "Road", Some(SONG), false);
        early.bench.screens();
        assert!(!early.bench.nav.music.playlists.is_loaded() && early.bench.toast().is_none());
        early
    }

    /// The card answers, and with it the load.
    fn load(&mut self) {
        drop(self.held.take());
        self.bench.screens();
        self.bench.screens_at_rest();
        assert!(self.bench.nav.music.playlists.is_loaded());
    }

    /// The load ends and nothing was drawn since.
    fn load_unseen(&self) {
        self.bench.nav.music.playlists.load(self.bench.app.sd.as_ref(), &self.bench.app.state);
    }

    fn choose(&mut self, label: Label) {
        let Bottom::Grid(grid) = self.bench.screens().1.body else { panic!("no options") };
        let at = grid.cells.iter().position(|cell| cell.label == language::string(label)).expect("the option");
        self.bench.tap(Touch::Row(at));
    }

    fn lists(&self) -> Vec<(String, usize)> {
        let briefs = self.bench.nav.music.playlists.briefs().into_iter();
        briefs.skip(1).map(|list| (list.name, list.tracks)).collect()
    }

    fn assert_untouched(&self) {
        assert_eq!(self.lists(), LISTS.map(|(name, songs)| (name.to_string(), songs)));
    }
}

#[test]
fn playlists_are_first_read_and_saved_during_an_upload() {
    let mut bench = unread("music-early-upload");
    let upload = Job::new(Kind::Upload, Subject::Path("/other/x.bin".into()));
    let writing = bench.app.state.begin(upload, 1, Reach::Anywhere);
    bench.tap(Touch::Filter(3));
    bench.nav.music.finish_new_playlist(&bench.app, "Road", Some(SONG), false);
    bench.screens_at_rest();
    let Top::Files(list) = bench.screens().0.body else { panic!("no list") };
    assert_eq!(list.summary, "4 playlists");
    let saved = Playlists::default();
    saved.load(bench.app.sd.as_ref(), &bench.app.state);
    let lists: Vec<_> = saved.briefs().into_iter().skip(1).map(|list| (list.name, list.tracks)).collect();
    assert_eq!(lists, LISTS.map(|(name, songs)| (name.to_string(), songs)));
    writing.end(JobEnd::Done);
    bench.app.music.quit();
}

#[test]
fn playlists_a_delete_question_from_before_the_load_deletes_no_other() {
    let mut early = Early::new("music-early-delete");
    early.bench.press(Key::X);
    early.choose(Label::ActionDelete);
    early.load();
    assert!(early.bench.nav.ask.is_some());
    pass_guard(&mut early.bench);
    early.bench.press(Key::Y);
    assert!(early.bench.nav.ask.is_none());
    early.assert_untouched();
    assert_eq!(early.bench.toast().as_deref(), Some("Not changed: not found"));
    early.bench.app.music.quit();
}

#[test]
fn playlists_a_name_typed_across_the_load_renames_no_other() {
    let mut early = Early::new("music-early-rename");
    early.bench.press(Key::X);
    early.choose(Label::ActionRename);
    early.load();
    assert!(early.bench.nav.music.is_typing());
    early.bench.nav.music.typed(&early.bench.app, Some("Zed".into()));
    early.assert_untouched();
    assert_eq!(early.bench.toast().as_deref(), Some("Not renamed: not found"));
    early.bench.app.music.quit();
}

#[test]
fn playlists_pages_open_across_the_load_close_with_a_word() {
    // A list's options, its page, a song's options there.
    let ways: [(&str, &[Key]); 3] = [("options", &[Key::X]), ("page", &[Key::A]), ("song", &[Key::A, Key::X])];
    for ((name, keys), is_seen) in ways.into_iter().flat_map(|way| [(way, true), (way, false)]) {
        let mut early = Early::new(&format!("music-early-{name}-{is_seen}"));
        for key in keys {
            early.bench.press(*key);
        }
        early.bench.screens();
        assert_eq!(early.bench.toast(), None, "{name}");
        if is_seen {
            early.load();
        } else {
            early.load_unseen();
            early.bench.press(Key::A);
        }
        assert_eq!(early.bench.toast().as_deref(), Some("Not opened: not found"), "{name}");
        let music = &early.bench.nav.music;
        assert!(matches!(music.list_page, ListPage::Browse), "{name}");
        assert_eq!(music.location, Location::Playlists, "{name}");
        early.assert_untouched();
        early.bench.screens();
        assert_eq!(early.bench.toast(), None, "{name}: told once");
        early.bench.app.music.quit();
    }
}

#[test]
fn playlists_a_picker_open_across_the_load_stays_on_its_list() {
    for from_playing in [false, true] {
        let mut early = Early::new(&format!("music-early-picker-{from_playing}"));
        let picker = Picker::new("/music/b.wav".into(), "b".into(), from_playing);
        if from_playing {
            early.bench.press(Key::X);
            early.choose(Label::ActionPlayAll);
            assert_eq!(early.bench.nav.music.page, Page::Playing);
            early.bench.nav.music.playing_picker = Some(picker);
        } else {
            early.bench.nav.music.list_page = ListPage::PlaylistPicker(picker);
        }
        early.bench.press(Key::Down);
        early.load_unseen();
        // The row touched stood for "Road" when it was drawn.
        early.bench.tap(Touch::Row(1));
        early.assert_untouched();
        early.bench.screens();
        early.bench.press(Key::A);
        assert_eq!(early.lists(), [("Gym".into(), 1), ("Run".into(), 1), ("Road".into(), 2)]);
        assert_eq!(early.bench.toast(), None);
        early.bench.app.music.quit();
    }
}

#[test]
fn playlists_a_touch_waits_until_the_loaded_rows_were_drawn() {
    let mut early = Early::new("music-early-tick");
    early.bench.nav.music.list_page = ListPage::PlaylistPicker(Picker::new(SONG.into(), "a".into(), false));
    early.bench.screens();
    early.load_unseen();
    // The tick sees the load; nothing is drawn yet.
    early.bench.nav.tick(&early.bench.app, true);
    let is_asked = early.bench.nav.music.is_moving();
    early.bench.tap(Touch::Switch(1));
    early.assert_untouched();
    assert!(is_asked, "no frame that draws them");
    early.bench.screens();
    early.bench.tap(Touch::Switch(1));
    assert_eq!(early.lists(), [("Gym".into(), 2), ("Run".into(), 1), ("Road".into(), 1)]);
    early.bench.app.music.quit();
}

#[test]
fn playlists_the_cursor_stays_on_its_list_across_the_load() {
    let mut early = Early::new("music-early-cursor");
    early.load();
    early.bench.press(Key::X);
    early.choose(Label::ActionDelete);
    pass_guard(&mut early.bench);
    early.bench.press(Key::Y);
    assert_eq!(early.lists(), [("Gym".into(), 1), ("Run".into(), 1)]);
    assert_eq!(early.bench.toast(), None);
    early.bench.app.music.quit();
}

#[test]
fn playlists_a_queue_from_an_early_list_is_resumed_from_the_saved_one() {
    let mut early = Early::new("music-early-queue");
    early.bench.press(Key::X);
    early.choose(Label::ActionPlayAll);
    early.load();
    let music = &early.bench.nav.music;
    let road = music.playlists.briefs().pop().unwrap();
    assert_eq!((road.name.as_str(), music.resume.active_source()), ("Road", &ResumeSource::Playlist(road.id.clone())));
    early.bench.app.music.quit();
}

#[test]
fn playlists_a_resume_from_an_early_list_is_saved_at_closing() {
    let mut early = Early::new("music-early-closing");
    early.bench.press(Key::X);
    early.choose(Label::ActionPlayAll);
    settled(&early.bench.app);
    early.bench.nav.music.snapshot_resume(&early.bench.app);
    early.bench.nav.music.keep_cache(&early.bench.app);
    let road = early.bench.nav.music.playlists.briefs().pop().unwrap();
    let saved = resume::load(early.bench.app.sd.as_ref()).unwrap();
    assert_eq!((road.name.as_str(), saved.source), ("Road", ResumeSource::Playlist(road.id.clone())));
    early.bench.app.music.quit();
}
