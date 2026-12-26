//! Music samples: a folder, the playing song, its states.

use ui::lang::Label;
use ui::model::FileKind::{Album, Artist, Audio, Favorite, Folder, NewPlaylist, Other, Playing as Now, Playlist};
use ui::model::{
    Acts, Bottom, BottomScreen, Cell, Command, Fact, FileEntry, FileInfo, FileKind, FileList, FilePanel, Flowing,
    Focus, Grid, Held, Hint, Key, Line, List, Menu, MiniPlayer, MusicView, Notice, PanelEmpty, PlayerPanel, Playing,
    Queued, Repeat, SettingHelp, Storage, Switch, Tab, Tone, Top, TopScreen,
};

use super::browse::SD;
use super::{capital, fill, own, settings, status, text};

/// A row's kind, name, and length or count.
type Row = (FileKind, &'static str, &'static str);

const ARTIST_ALBUM: &str = "Northbound Tide · Coastal Drive";
/// The album as the Music tab lists it.
const ALBUM: [Row; 10] = [
    (Folder, "Bonus Tracks", "4 songs"),
    (Audio, "Harbour Lights", "3:42"),
    (Audio, "Salt and Static", "4:05"),
    (Now, "Low Tide Radio", "3:18"),
    (Audio, "Paper Lanterns", "5:01"),
    (Audio, "Midnight Ferry", "4:27"),
    (Audio, "Gulls Over Grey Water", "3:55"),
    (Audio, "Last Bus Home", "2:58"),
    (Audio, "Fog Signal", "6:12"),
    (Other, "Night Market.m4a", "AAC"),
];
/// The note's pose in its cycle for a picture.
const STEPS: u32 = 5;
const PLAQUE_STEPS: u32 = 4;
const MARQUEE_STEPS: u32 = 45;
const LONG_SONG: &str = "Midnight Signal Across the Eastern Harbor";

/// The rows from `first` on, as the list shows them.
fn list(rows: &[Row], (cursor, first): (usize, usize), summary: String) -> FileList {
    let entry = |(kind, name, meta): &Row| FileEntry {
        kind: *kind,
        name: own(name),
        meta: own(meta),
        date: String::new(),
        is_marked: false,
    };
    FileList {
        search: String::new(),
        crumbs: ["SD card", "music", "Coastal Drive"].map(own).to_vec(),
        summary,
        summary_tone: Tone::Muted,
        is_busy: false,
        storage: Some(Storage { free: SD.0, total: SD.1 }),
        focus: Focus::None,
        has_ticks: false,
        rows: List {
            rows: rows[first..].iter().map(entry).collect(),
            cursor: Some(cursor - first),
            first,
            total: rows.len(),
        },
    }
}

fn top(body: Top, hints: &[(Key, Label)]) -> TopScreen {
    let hints = hints.iter().map(|(key, label)| Hint::new(vec![*key], text(*label))).collect();
    TopScreen { status: status(), body, hints, has_tabs: true, screenshot: None, held: None }
}

/// A Music bottom; its tab's note dances while playing.
fn bottom(tab: Tab, body: Bottom, is_playing: bool) -> BottomScreen {
    let flow = is_playing.then_some(Flowing::song(STEPS));
    BottomScreen { tab, body, prompt: None, flow, held: None }
}

fn songs(count: usize) -> String {
    super::language().counted_with(Label::CountSongs, count, &[&count.to_string()])
}

fn list_top(rows: &[Row], at: (usize, usize), is_busy: bool) -> TopScreen {
    let mut shown = list(rows, at, songs(rows.len() - 2));
    shown.is_busy = is_busy;
    top(Top::Files(shown), &[(Key::A, Label::ControlPlay), (Key::B, Label::ControlBack)])
}

fn fact(label: Label, value: &str, tone: Tone) -> Fact {
    Fact { label: text(label), value: own(value), tone, mark: None }
}

fn mini_playing(title: &str) -> MiniPlayer {
    MiniPlayer { title: own(title), detail: own(ARTIST_ALBUM), is_playing: true, is_resume: false }
}

fn mini_resume(title: &str, detail: &str) -> MiniPlayer {
    MiniPlayer { title: own(title), detail: own(detail), is_playing: false, is_resume: true }
}

/// Base Music panel with common defaults.
fn base_panel(acts: Acts) -> FilePanel {
    FilePanel {
        item: None,
        can_go_up: false,
        primary: None,
        is_primary_on: false,
        status: String::new(),
        status_tone: Tone::Accent,
        mini_player: None,
        acts,
        clipboard: String::new(),
        is_searched: false,
        empty: PanelEmpty::Folder,
    }
}

/// A song's card, with optional mini-player plaque below.
fn song_panel(info: FileInfo, is_playable: bool, mini_player: Option<MiniPlayer>) -> FilePanel {
    FilePanel {
        item: Some(info),
        can_go_up: true,
        primary: Some(text(Label::ControlPlay)),
        is_primary_on: is_playable,
        mini_player,
        ..base_panel(Acts::Songs(MusicView::Folders))
    }
}

fn harbour() -> FileInfo {
    let facts = vec![
        fact(Label::FactLength, "3:42", Tone::Plain),
        fact(Label::FactFormat, "MP3", Tone::Plain),
        fact(Label::FactBitRate, &fill(Label::ValueKbps, &["320"]), Tone::Plain),
    ];
    let (name, position, detail) = (own("Harbour Lights"), own("2 of 10"), own(ARTIST_ALBUM));
    FileInfo { kind: Audio, name, position, detail, facts, preview: None }
}

fn night_market() -> FileInfo {
    let facts = vec![
        fact(Label::FactFormat, &fill(Label::ValueNotSupported, &["AAC"]), Tone::Warn),
        fact(Label::FactSize, "6.2 MB", Tone::Plain),
    ];
    let name = own("Night Market.m4a");
    FileInfo { kind: Other, name, position: own("10 of 10"), detail: String::new(), facts, preview: None }
}

fn playing(is_paused: bool, volume: u8) -> Playing {
    let next = [("Paper Lanterns", "5:01"), ("Midnight Ferry", "4:27"), ("Gulls Over Grey Water", "3:55")];
    let base = super::language()
        .join(Label::DetailPair, &[own("MP3"), fill(Label::ValueKbps, &["320"]), fill(Label::ValueKhz, &["44.1"])]);
    let format = fill(Label::ValueStereo, &[&base]);
    Playing {
        title: own("Low Tide Radio"),
        detail: own(ARTIST_ALBUM),
        is_paused,
        elapsed: own("1:23"),
        length: own("3:18"),
        permille: 419,
        format,
        shuffle: false,
        repeat: Repeat::Folder,
        volume,
        cover: None,
        is_favorite: false,
        next: next.map(|(name, length)| Queued { name: own(name), length: own(length) }).to_vec(),
    }
}

fn player(is_paused: bool, lid_keys: bool, volume: u8) -> PlayerPanel {
    PlayerPanel {
        position: own("3 of 8"),
        permille: 419,
        elapsed: own("1:23"),
        length: own("3:18"),
        seeking: None,
        is_paused,
        shuffle: false,
        repeat: Repeat::Folder,
        volume,
        lid_keys,
        can_step: true,
    }
}

fn playing_top(is_paused: bool, volume: u8) -> TopScreen {
    let primary = if is_paused { Label::ControlPlay } else { Label::ControlPause };
    top(Top::Playing(playing(is_paused, volume)), &[(Key::A, primary), (Key::B, Label::ControlBack)])
}

/// Now Playing Options: Favorite, Playlist, lid keys, Stop, Files, Volume.
fn options() -> Grid {
    let cell = |label: String, value: String, opens_more: bool, switch: Option<Switch>| Cell {
        label,
        value,
        is_enabled: true,
        is_current: false,
        opens_more,
        switch,
    };
    let cells = vec![
        cell(text(Label::ActionAddFavorite), String::new(), false, None),
        cell(text(Label::ActionAddToPlaylist), own("2"), true, None),
        cell(text(Label::SettingMusicLidKeys), String::new(), false, Some(Switch { is_on: true, default: Some(true) })),
        cell(text(Label::ActionStop), String::new(), false, None),
        cell(fill(Label::ActionShowInFiles, &[]), String::new(), false, None),
        cell(text(Label::FactVolume), fill(Label::PercentSmall, &["100"]), false, None),
        cell(text(Label::ActionScreensOff), String::new(), false, None),
    ];
    Grid { title: text(Label::HeadOptions), note: own("Low Tide Radio"), columns: 1, cells, cursor: 0 }
}

/// A Music library view sample (Artists, Albums, or Playlists).
fn view_sample(
    view: MusicView,
    crumbs: Vec<String>,
    summary: String,
    rows: &[Row],
    info: FileInfo,
    primary: Label,
) -> (TopScreen, BottomScreen) {
    let mut files = list(rows, (0, 0), summary);
    files.crumbs = crumbs;
    let above = top(Top::Files(files), &[(Key::A, primary), (Key::B, Label::ControlBack)]);
    let panel = FilePanel {
        item: Some(info),
        primary: Some(text(primary)),
        is_primary_on: true,
        mini_player: Some(mini_playing("Low Tide Radio")),
        ..base_panel(Acts::Songs(view))
    };
    (above, bottom(Tab::Music, Bottom::FilePanel(panel), true))
}

fn artists_view() -> (TopScreen, BottomScreen) {
    let rows = [
        (Artist, "Northbound Tide", "8 songs"),
        (Artist, "Harbour Echo", "4 songs"),
        (Artist, "Unknown artist", "2 songs"),
    ];
    let info = FileInfo {
        kind: Artist,
        name: own("Northbound Tide"),
        position: own("1 of 3"),
        detail: songs(8),
        facts: vec![fact(Label::FactAlbums, "2", Tone::Plain), fact(Label::FactSongs, "8", Tone::Plain)],
        preview: None,
    };
    let summary = super::language().counted_with(Label::CountArtists, 3, &["3"]);
    let crumbs = vec![text(Label::ChipArtists), own("music")];
    view_sample(MusicView::Artists, crumbs, summary, &rows, info, Label::ControlOpen)
}

/// Artists view during Phase 1 discovery before rows arrive.
fn artists_scanning() -> (TopScreen, BottomScreen) {
    let files = FileList {
        search: String::new(),
        crumbs: vec![text(Label::ChipArtists), own("music")],
        summary: fill(Label::MusicScanningSongs, &[&songs(420)]),
        summary_tone: Tone::Muted,
        is_busy: true,
        storage: Some(Storage { free: SD.0, total: SD.1 }),
        focus: Focus::None,
        has_ticks: false,
        rows: List { rows: Vec::new(), cursor: None, first: 0, total: 0 },
    };
    let panel = FilePanel { empty: PanelEmpty::Loading, ..base_panel(Acts::Songs(MusicView::Artists)) };
    (top(Top::Files(files), &[(Key::B, Label::ControlBack)]), bottom(Tab::Music, Bottom::FilePanel(panel), false))
}

fn albums_view() -> (TopScreen, BottomScreen) {
    let rows =
        [(Album, "Coastal Drive", "8 songs"), (Album, "Low Tide", "4 songs"), (Album, "Unknown album", "2 songs")];
    let info = FileInfo {
        kind: Album,
        name: own("Coastal Drive"),
        position: own("1 of 3"),
        detail: own("Northbound Tide"),
        facts: vec![fact(Label::FactSongs, "8", Tone::Plain)],
        preview: None,
    };
    let summary = super::language().counted_with(Label::CountAlbums, 3, &["3"]);
    let crumbs = vec![text(Label::ChipAlbums), own("music")];
    view_sample(MusicView::Albums, crumbs, summary, &rows, info, Label::ControlOpen)
}

/// Two lists and their count, or `word` in its place.
fn playlists_view(word: Option<Label>) -> (TopScreen, BottomScreen) {
    let is_newer = word == Some(Label::MusicPlaylistsNewer);
    let counted = super::language().counted_with(Label::CountPlaylists, 2, &["2"]);
    let starred = if is_newer { 0 } else { 4 };
    let is_unsaved = word == Some(Label::MusicPlaylistsUnsaved);
    let fav = text(Label::MusicFavorites);
    let new_list = text(Label::ActionNewPlaylist);
    let mut entries = vec![
        FileEntry { kind: Favorite, name: fav.clone(), meta: songs(starred), date: String::new(), is_marked: false },
        FileEntry { kind: Playlist, name: own("Road Trip"), meta: songs(12), date: String::new(), is_marked: false },
        FileEntry { kind: NewPlaylist, name: new_list, meta: String::new(), date: String::new(), is_marked: false },
    ];
    if is_newer {
        entries.remove(1);
    }
    let total = entries.len();
    let files = FileList {
        search: String::new(),
        crumbs: vec![text(Label::ChipPlaylists)],
        summary: word.map_or(counted, text),
        summary_tone: if is_unsaved { Tone::Warn } else { Tone::Muted },
        is_busy: false,
        storage: Some(Storage { free: SD.0, total: SD.1 }),
        focus: Focus::None,
        has_ticks: false,
        rows: List { rows: entries, cursor: Some(0), first: 0, total },
    };
    let info = FileInfo {
        kind: Favorite,
        name: fav,
        position: format!("1 of {total}"),
        detail: songs(starred),
        facts: vec![fact(Label::FactSongs, &starred.to_string(), Tone::Plain)],
        preview: None,
    };
    let panel = FilePanel {
        item: Some(info),
        primary: Some(text(Label::ControlOpen)),
        is_primary_on: true,
        mini_player: Some(mini_playing("Low Tide Radio")),
        ..base_panel(Acts::SongsUnsorted(MusicView::Playlists))
    };
    let above = top(Top::Files(files), &[(Key::A, Label::ControlOpen), (Key::B, Label::ControlBack)]);
    (above, bottom(Tab::Music, Bottom::FilePanel(panel), true))
}

fn empty_menu(actions: Vec<Command>) -> Menu {
    Menu {
        title: text(Label::TabMusic),
        note: String::new(),
        has_back: false,
        rows: List { rows: Vec::new(), cursor: None, first: 0, total: 0 },
        shift: 0,
        actions,
        header: None,
        picker: None,
    }
}

/// The music folder before its first read ends.
fn reading() -> (TopScreen, BottomScreen) {
    let lines = vec![Line::new(text(Label::FilesReading), Tone::Muted)];
    let above = Notice { title: own("music"), lines, progress: None, actions: Vec::new(), pressed: None };
    (top(Top::Notice(above), &[]), bottom(Tab::Music, Bottom::Menu(empty_menu(Vec::new())), false))
}

/// A message above; below, its one button and the tabs.
fn notice(title: Label, lines: Vec<Line>, action: Label) -> (TopScreen, BottomScreen) {
    let actions = vec![Command::new(Key::A, text(action))];
    let above = Notice { title: text(title), lines, progress: None, actions: actions.clone(), pressed: None };
    (top(Top::Notice(above), &[(Key::A, action)]), bottom(Tab::Music, Bottom::Menu(empty_menu(actions)), false))
}

fn nothing_found() -> (TopScreen, BottomScreen) {
    let lines = vec![
        Line::new(fill(Label::NoticeNoMusicWhere, &["/music"]), Tone::Muted),
        Line::new(text(Label::NoticeNoMusicFormats), Tone::Muted),
    ];
    let actions = vec![Command::new(Key::A, text(Label::ButtonChooseFolder))];
    let above = Notice { title: text(Label::NoticeNoMusic), lines, progress: None, actions, pressed: None };
    let panel = FilePanel {
        primary: Some(text(Label::ButtonChooseFolder)),
        is_primary_on: true,
        ..base_panel(Acts::SongsEmpty)
    };
    (
        top(Top::Notice(above), &[(Key::A, Label::ButtonChooseFolder)]),
        bottom(Tab::Music, Bottom::FilePanel(panel), false),
    )
}

fn no_sound() -> (TopScreen, BottomScreen) {
    let lines = vec![
        Line::new(capital(Label::ErrorSoundFirmwareMissing), Tone::Warn),
        Line::new(text(Label::NoticeNoSoundFix), Tone::Muted),
        Line::new(text(Label::NoticeNoSoundPath), Tone::Muted),
    ];
    notice(Label::NoticeNoSound, lines, Label::ButtonTryAgain)
}

/// Settings at the Music group, row `at` chosen.
fn music_setting(at: usize, help: SettingHelp) -> (TopScreen, BottomScreen) {
    let above = top(Top::Setting(help), &[(Key::A, Label::ControlChange), (Key::B, Label::ControlBack)]);
    (above, settings::page(at, settings::top_at(at, 4)))
}

fn folder_setting() -> (TopScreen, BottomScreen) {
    let help = SettingHelp {
        group: text(Label::SettingGroupMusic),
        name: text(Label::SettingMusicFolder),
        preview: own("/music"),
        is_path: true,
        default: Some(own("/music")),
        needs: None,
        last: None,
        note: Some(text(Label::SettingMusicFolderNote)),
    };
    music_setting(settings::MUSIC_FOLDER, help)
}

fn lid_setting() -> (TopScreen, BottomScreen) {
    let help = SettingHelp {
        group: text(Label::SettingGroupMusic),
        name: text(Label::SettingMusicLidKeys),
        preview: text(Label::ValueOn),
        is_path: false,
        default: Some(text(Label::ValueOn)),
        needs: None,
        last: None,
        note: Some(text(Label::SettingMusicLidKeysNote)),
    };
    music_setting(settings::MUSIC_LID_KEYS, help)
}

/// Both screens during an install while a song plays.
fn during_transfer() -> (TopScreen, BottomScreen) {
    let (above, under) = (super::home::busy_top(), super::jobs::tab(&super::jobs::busy(), Some(0)));
    (
        above,
        BottomScreen {
            flow: Some(Flowing {
                steps: STEPS,
                is_serving: true,
                has_jobs: true,
                has_song: true,
                has_marquee: false,
                marquee_steps: 0,
            }),
            ..under
        },
    )
}

/// Every Music picture, by file name.
pub fn samples() -> Vec<(&'static str, (TopScreen, BottomScreen))> {
    let song = |mini: Option<MiniPlayer>| Bottom::FilePanel(song_panel(harbour(), true, mini));
    let unplayable = Bottom::FilePanel(song_panel(night_market(), false, Some(mini_playing("Low Tide Radio"))));
    let playing_page = |is_paused: bool, lid_keys: bool, volume: u8| {
        (
            playing_top(is_paused, volume),
            bottom(Tab::Music, Bottom::Player(player(is_paused, lid_keys, volume)), !is_paused),
        )
    };
    let mut idle = ALBUM;
    idle[3].0 = Audio;
    let long_plaque = song(Some(mini_playing(LONG_SONG)));
    let marquee_flow = |steps| Some(Flowing { has_song: true, ..Flowing::marquee(steps) });
    let plaque_playing = BottomScreen {
        tab: Tab::Music,
        body: long_plaque.clone(),
        prompt: None,
        flow: marquee_flow(PLAQUE_STEPS),
        held: None,
    };
    let plaque_scrolled = BottomScreen { flow: marquee_flow(MARQUEE_STEPS), ..plaque_playing.clone() };
    let plaque_held = BottomScreen { held: Some(Held::Key(Key::Y)), ..plaque_playing.clone() };
    let plaque_resume = bottom(Tab::Music, song(Some(mini_resume("Low Tide Radio", "Northbound Tide · 1:23"))), false);
    vec![
        (
            "music-list",
            (list_top(&ALBUM, (1, 0), false), bottom(Tab::Music, song(Some(mini_playing("Low Tide Radio"))), true)),
        ),
        ("music-list-idle", (list_top(&idle, (1, 0), false), bottom(Tab::Music, song(None), false))),
        ("mini-player-playing", (list_top(&ALBUM, (1, 0), false), plaque_playing)),
        ("mini-player-scrolled", (list_top(&ALBUM, (1, 0), false), plaque_scrolled)),
        ("mini-player-resume", (list_top(&idle, (1, 0), false), plaque_resume)),
        ("mini-player-held", (list_top(&ALBUM, (1, 0), false), plaque_held)),
        ("music-artists", artists_view()),
        ("music-artists-scanning", artists_scanning()),
        ("music-albums", albums_view()),
        ("music-playlists", playlists_view(None)),
        ("music-playlists-newer", playlists_view(Some(Label::MusicPlaylistsNewer))),
        ("music-playlists-unsaved", playlists_view(Some(Label::MusicPlaylistsUnsaved))),
        ("music-playing", playing_page(false, true, 100)),
        ("music-playing-lid-off", playing_page(false, false, 100)),
        ("music-paused", playing_page(true, true, 0)),
        ("music-options", (playing_top(false, 100), bottom(Tab::Music, Bottom::Grid(options()), true))),
        ("music-empty", nothing_found()),
        ("music-reading", reading()),
        ("music-unplayable", (list_top(&ALBUM, (9, 2), true), bottom(Tab::Music, unplayable, true))),
        ("music-no-sound", no_sound()),
        ("music-during-transfer", during_transfer()),
        ("music-folder-setting", folder_setting()),
        ("music-lid-setting", lid_setting()),
    ]
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    samples().into_iter().map(|(name, (top, _))| (name, top)).collect()
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    samples().into_iter().map(|(name, (_, bottom))| (name, bottom)).collect()
}
