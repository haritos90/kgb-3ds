//! Playlists files set aside, damaged or of a later version.

use lang::Language;

use super::*;
use crate::files::tripwire::{Act, Op, Snag};
use crate::music::playlists::loading::BAD_FILE;

const SONG: &str = "/music/a.mp3";
const OTHER: &str = "/music/b.mp3";

/// A card whose playlists file holds `song` as a favorite.
fn starred(name: &str, song: &str) -> HostFs {
    let fs = card(name);
    let store = Playlists::default();
    store.toggle_favorite(song).unwrap();
    store.flush(&fs, &state()).unwrap();
    fs
}

fn loaded(fs: &dyn Fs) -> Playlists {
    let store = Playlists::default();
    store.load(fs, &state());
    store
}

#[test]
fn a_save_stopped_between_its_renames_loses_no_playlists() {
    let fs = starred("playlists-stopped-save", SONG);
    fs.rename(PLAYLISTS_FILE, &card::aside_path(PLAYLISTS_FILE)).unwrap();

    let store = loaded(&fs);
    assert!(store.is_loaded() && store.is_favorite(SONG));
    store.toggle_favorite(OTHER).unwrap();
    store.flush(&fs, &state()).unwrap();
    let again = loaded(&fs);
    assert!(again.is_favorite(SONG) && again.is_favorite(OTHER));
}

#[test]
fn a_file_that_cannot_be_put_back_is_a_failed_load() {
    let fs = starred("playlists-stuck-aside", SONG);
    fs.rename(PLAYLISTS_FILE, &card::aside_path(PLAYLISTS_FILE)).unwrap();

    let is_stuck = |op: Op<'_>| matches!(op, Op::Rename(_, PLAYLISTS_FILE)).then_some(Act::Fail);
    let stuck = Snag { inner: fs, state: state(), at: Box::new(is_stuck) };
    let store = Playlists::default();
    store.toggle_favorite(OTHER).unwrap();
    assert!(
        store.flush(&stuck, &stuck.state).is_err() && !store.is_loaded(),
        "nothing is written over a file not read"
    );

    store.flush(&stuck.inner, &stuck.state).unwrap();
    let again = loaded(&stuck.inner);
    assert!(again.is_favorite(SONG) && again.is_favorite(OTHER));
}

/// Two whole lists, a cut one, and a wrong sum.
const DAMAGED: &[u8] = b"playlists\t1\np\tfavorites\ts\t\nt\t/music/a.mp3\np\tu-1\tu\tRoad\nt\tcut\n\
    t\t/music/b.mp3\np\tu-2\nt\t/music/lost.mp3\nend\t7\t00000000\n";

fn put(fs: &HostFs, bytes: &[u8]) {
    card::ensure_dirs(fs, dirs::APP).unwrap();
    card::write_whole(fs, PLAYLISTS_FILE, bytes).unwrap();
}

fn held(fs: &dyn Fs, path: &str) -> Option<Vec<u8>> {
    card::read_capped(fs, path, 1024).ok()
}

fn logged(state: &State) -> Vec<String> {
    state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(Language::DEFAULT.locale())).collect())
}

#[test]
fn a_damaged_file_is_set_apart_and_the_lists_it_spells_return() {
    let (fs, state) = (card("playlists-damaged"), state());
    put(&fs, DAMAGED);
    let store = Playlists::default();
    store.load(&fs, &state);
    let lists: Vec<(String, Vec<String>)> = store.snapshot().into_iter().map(|list| (list.id, list.tracks)).collect();
    assert_eq!(held(&fs, BAD_FILE).as_deref(), Some(DAMAGED));
    assert_eq!(lists, [("favorites".into(), vec![SONG.into()]), ("u-1".into(), vec![OTHER.into()])]);
    assert_eq!(logged(&state), [format!("LIST {PLAYLISTS_FILE}: unexpected data"), format!("RENAME {BAD_FILE}")]);

    // The next damaged file takes the name.
    assert!(store.flush(&fs, &state).unwrap() && loaded(&fs).is_favorite(SONG));
    put(&fs, &[0; 64]);
    assert_eq!(loaded(&fs).favorites_count(), 0);
    assert_eq!(held(&fs, BAD_FILE), Some(vec![0; 64]));
}

#[test]
fn a_damaged_file_that_cannot_be_set_apart_is_not_saved_over() {
    let fs = card("playlists-damaged-stuck");
    put(&fs, DAMAGED);
    let is_stuck = |op: Op<'_>| matches!(op, Op::Rename(PLAYLISTS_FILE, _)).then_some(Act::Fail);
    let stuck = Snag { inner: fs, state: state(), at: Box::new(is_stuck) };
    let store = Playlists::default();
    store.toggle_favorite(OTHER).unwrap();
    assert!(store.flush(&stuck, &stuck.state).is_err() && !store.is_loaded());
    assert_eq!(held(&stuck, PLAYLISTS_FILE).as_deref(), Some(DAMAGED));
    assert_eq!(logged(&stuck.state), [format!("SAVE {PLAYLISTS_FILE}: access denied (permission denied)")]);
}

#[test]
fn a_file_damaged_as_its_save_stopped_gives_way_to_the_older_one() {
    let fs = starred("playlists-damaged-aside", SONG);
    fs.rename(PLAYLISTS_FILE, &card::aside_path(PLAYLISTS_FILE)).unwrap();
    put(&fs, &[0; 64]);
    assert!(loaded(&fs).is_favorite(SONG));
    assert_eq!(held(&fs, BAD_FILE), Some(vec![0; 64]));
}

/// Playlists as a later version of the app keeps them.
const LATER: &[u8] = b"playlists\t2\nlist\tfavorites\tall\nsong\t/music/a.mp3\t1790000000\nsong\t/music/b.mp3\n";

#[test]
fn a_file_from_a_later_version_is_neither_moved_nor_saved_over() {
    let fs = card("playlists-later-version");
    put(&fs, LATER);
    // Read whole, and over the size this version reads.
    for most in [FILE_BYTES_MAX as usize, 64] {
        let (store, state) = (Playlists::with_max_bytes(most), state());
        store.load(&fs, &state);
        assert!(store.is_loaded() && !store.needs_flush() && store.take_refused().is_none());
        assert!(!store.flush(&fs, &state).unwrap());
        assert_eq!(held(&fs, PLAYLISTS_FILE).as_deref(), Some(LATER));
        assert_eq!(held(&fs, BAD_FILE), None);
        assert_eq!(logged(&state), ["READ playlists, file kept: made by a later version"]);
    }
}

#[test]
fn no_edit_is_taken_that_a_later_versions_file_would_lose() {
    let fs = card("playlists-later-edits");
    put(&fs, LATER);
    let store = Playlists::default();
    let early = store.create("Early", &[]).unwrap();
    store.add_track(&early, SONG).unwrap();
    store.toggle_favorite(OTHER).unwrap();
    store.load(&fs, &state());

    // Edits made before the load go, with a word.
    assert_eq!((store.take_refused(), store.take_refused()), (Some(Refused::Edit(PlaylistError::Newer)), None));
    let only_favorites = Playlists::default().snapshot();
    assert_eq!((store.snapshot(), store.is_favorite(OTHER)), (only_favorites.clone(), false));

    let refused = Some(PlaylistError::Newer);
    assert_eq!(store.create("Road", &[]).err(), refused);
    assert_eq!(store.toggle_favorite(SONG).err(), refused);
    assert_eq!(store.toggle_track(FAVORITES_ID, SONG).err(), refused);
    assert_eq!(store.add_track(FAVORITES_ID, SONG).err(), refused);
    assert_eq!((store.snapshot(), store.needs_flush()), (only_favorites, false));

    // A renamed folder alone is no edit of a person's.
    let renamed = Playlists::default();
    renamed.remap_prefix("/music", "/songs");
    renamed.load(&fs, &state());
    assert_eq!((renamed.take_refused(), renamed.needs_flush()), (None, false));
}

#[test]
fn a_saved_list_stays_whatever_its_name_shows() {
    let named = |id: &str, name: &str| Playlist {
        id: id.into(),
        name: name.into(),
        is_system: false,
        tracks: vec![SONG.into()],
    };
    let names = ["Road\u{200B}", "Road", "\u{200B}", "\u{202E}Night", "Favorites\u{200B}"];
    let mut saved = vec![inner::favorites_playlist()];
    saved.extend(["u-1", "u-2", "u-3", "u-4", "u-5"].into_iter().zip(names).map(|(id, name)| named(id, name)));
    let fs = card("playlists-hidden-names");
    card::ensure_dirs(&fs, dirs::APP).unwrap();
    card::write_whole(&fs, PLAYLISTS_FILE, encode(&saved, usize::MAX).unwrap().as_bytes()).unwrap();
    let lists = loaded(&fs).snapshot();
    let read: Vec<&str> = lists[1..].iter().map(|list| list.name.as_str()).collect();
    assert_eq!(read, ["Road\u{200B}", "Road", "\u{200B}", "Night", "Favorites\u{200B}"]);
    assert!(lists[1..].iter().all(|list| list.tracks.len() == 1));
}

/// Why the last save failed, taken as the screen does.
fn unsaved(store: &Playlists) -> Option<Failure> {
    store.take_refused().map(|refused| match refused {
        Refused::Save(cause) => cause,
        _ => panic!("{refused:?}"),
    })
}

#[test]
fn a_save_the_card_refuses_is_told_and_logged_once_per_cause() {
    let is_refused = Arc::new(AtomicBool::new(true));
    let flag = is_refused.clone();
    let at = move |op: Op<'_>| (matches!(op, Op::Create(_)) && flag.load(Ordering::Relaxed)).then_some(Act::Fail);
    let fs = card("playlists-refused-save");
    card::ensure_dirs(&fs, dirs::APP).unwrap();
    let card = Snag { inner: fs, state: state(), at: Box::new(at) };
    let store = Playlists::with_max_bytes(120);
    store.load(&card, &card.state);
    store.toggle_favorite(SONG).unwrap();
    for told in [Some(Failure::AccessDenied), None, None] {
        assert!(store.flush(&card, &card.state).is_err() && store.needs_flush(), "tried again");
        assert_eq!(unsaved(&store), told);
    }
    // Another cause is told too, the first not again.
    store.remap_prefix("/music", &format!("/{}", "long ".repeat(20)));
    assert!(store.flush(&card, &card.state).is_err());
    assert_eq!(unsaved(&store), Some(Failure::TooLarge));
    store.remap_prefix(&format!("/{}", "long ".repeat(20)), "/music");
    assert!(store.flush(&card, &card.state).is_err());
    assert_eq!(unsaved(&store), None);
    let line = |cause: &str| format!("SAVE {PLAYLISTS_FILE}: {cause}");
    let causes = [line("access denied (permission denied)"), line("file too large")];
    assert_eq!(logged(&card.state), causes);

    // After a good save a cause is told again.
    is_refused.store(false, Ordering::Relaxed);
    assert!(store.flush(&card, &card.state).unwrap());
    is_refused.store(true, Ordering::Relaxed);
    store.toggle_favorite(OTHER).unwrap();
    assert!(store.flush(&card, &card.state).is_err());
    assert_eq!(unsaved(&store), Some(Failure::AccessDenied));
}

#[test]
fn an_early_edit_over_a_file_that_cannot_be_read_is_told_once() {
    let fs = starred("playlists-unread", SONG);
    let is_unread = |op: Op<'_>| matches!(op, Op::Open(PLAYLISTS_FILE)).then_some(Act::Fail);
    let card = Snag { inner: fs, state: state(), at: Box::new(is_unread) };
    let store = Playlists::default();
    store.toggle_favorite(OTHER).unwrap();
    for told in [Some(Failure::AccessDenied), None] {
        assert!(store.flush(&card, &card.state).is_err() && !store.is_loaded());
        assert_eq!(unsaved(&store), told);
    }
    assert_eq!(logged(&card.state), [format!("SAVE {PLAYLISTS_FILE}: access denied (permission denied)")]);
    store.flush(&card.inner, &card.state).unwrap();
    assert!(loaded(&card.inner).is_favorite(SONG) && loaded(&card.inner).is_favorite(OTHER));
}

#[test]
fn an_early_edit_without_room_is_told_before_the_save_that_fails() {
    let fs = starred("playlists-two-words", SONG);
    let at = |op: Op<'_>| matches!(op, Op::Create(_)).then_some(Act::Fail);
    let card = Snag { inner: fs, state: state(), at: Box::new(at) };
    let store = Playlists::with_max_bytes(100);
    store.create("A list whose name takes room", &[]).unwrap();
    store.toggle_favorite(OTHER).unwrap();
    let words = [Refused::Edit(PlaylistError::TooLarge), Refused::Save(Failure::AccessDenied)];
    for told in words.map(Some).into_iter().chain([None]) {
        assert!(store.flush(&card, &card.state).is_err() && store.is_loaded());
        assert_eq!(store.take_refused(), told);
    }
    assert_eq!(logged(&card.state), [format!("SAVE {PLAYLISTS_FILE}: access denied (permission denied)")]);
}

#[test]
fn an_outgrown_save_behind_an_early_refusal_stays_flushable_until_told() {
    let fs = card("playlists-outgrown-held");
    let saved = Playlists::with_max_bytes(96);
    saved.load(&fs, &state());
    saved.toggle_favorite("/m/a.mp3").unwrap();
    saved.create("Road", &[]).unwrap();
    saved.flush(&fs, &state()).unwrap();

    let run = state();
    let store = Playlists::with_max_bytes(96);
    store.create("Road", &[]).unwrap();
    store.remap_prefix("/m", "/music with a much longer path than the limit");
    assert!(store.flush(&fs, &run).is_err() && store.is_loaded());
    assert_eq!(store.take_refused(), Some(Refused::Create(PlaylistError::DuplicateName)));
    assert!(store.needs_flush(), "outgrown save still waits to be told");

    assert!(store.flush(&fs, &run).is_err());
    assert_eq!(store.take_refused(), Some(Refused::Save(Failure::TooLarge)));
    assert!(!store.needs_flush(), "told once, no more retries");
    assert_eq!(logged(&run), [format!("SAVE {PLAYLISTS_FILE}: file too large")]);
}
