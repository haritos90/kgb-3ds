//! Music screens: mini-player bar, song slots, and latched touch seeking.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use std::sync::Arc;

use support::*;
use ui::canvas::record;
use ui::font::{synthetic, system};
use ui::model::{Bottom, BottomScreen, Key, MiniPlayer, Queued, Repeat, Top, Touch};
use ui::palette::{Theme, ThemePalette};
use ui::picture::Picture;
use ui::screens::{BOTTOM, COVER_SIZE, Point, Press, TOP, draw_bottom, draw_top};
use ui::{Canvas, Language};

fn at(x: i32, y: i32) -> Point {
    Point { x, y }
}

#[test]
fn mini_player_bar_and_songs_slots_answer_where_drawn() {
    let live = sample("music-list");
    // Header has Back at left and Search at right.
    assert_eq!(sweep(&live, 10), [Touch::Key(Key::B), Touch::Search]);
    // Mini-player plaque (y = 90..134) taps straight into Now Playing.
    for (x, y) in [(16, 92), (160, 112), (300, 130)] {
        assert_eq!(touch(&live, x, y), Some(Touch::Playing), "{x},{y}");
    }
    assert_eq!(touch(&live, 160, 86), None);
    assert_eq!(touch(&live, 160, 135), None);
    // View chips strip (y = 142..162): Left, four views, Right.
    let chips = [
        Touch::Key(Key::Left),
        Touch::Filter(0),
        Touch::Filter(1),
        Touch::Filter(2),
        Touch::Filter(3),
        Touch::Key(Key::Right),
    ];
    assert_eq!(sweep(&live, 152), chips);
    // Control row (y = 166..198): Up, Down, A, X, Select.
    assert_eq!(sweep(&live, 182), [Key::Up, Key::Down, Key::A, Key::X, Key::Select].map(Touch::Key));

    // When idle, mini-player hides while chips and controls stay active.
    let idle = sample("music-list-idle");
    assert_eq!(sweep(&idle, 10), [Touch::Key(Key::B), Touch::Search]);
    assert_eq!(touch(&idle, 160, 110), None);
    assert_eq!(sweep(&idle, 152), chips);
    assert_eq!(sweep(&idle, 182), [Key::Up, Key::Down, Key::A, Key::X, Key::Select].map(Touch::Key));
}

#[test]
fn latched_seek_bar_survives_vertical_drift_and_commits_on_lift() {
    let player = sample("music-playing");
    let locale = Language::DEFAULT.locale();
    let mut press = Press::default();

    // Press inside SEEK bar latches State::Seeking with live permille preview.
    assert_eq!(press.follow(Some(&player), locale, Some(at(90, 50))), None);
    let p0 = press.seeking().expect("latched seeking");
    assert!(p0 > 0 && p0 < 500, "p0={p0}");

    // Drag far vertically over lid switch, controls and tabs.
    assert_eq!(press.follow(Some(&player), locale, Some(at(220, 180))), None);
    let p1 = press.seeking().expect("stays latched below seek bar");
    assert!(p1 > p0, "p1={p1} should exceed p0={p0}");

    assert_eq!(press.follow(Some(&player), locale, Some(at(280, 230))), None);
    let p2 = press.seeking().expect("stays latched over tabs");
    assert!(p2 > p1, "p2={p2} should exceed p1={p1}");

    assert_eq!(press.follow(Some(&player), locale, Some(at(0, 5))), None);
    assert_eq!(press.seeking(), Some(0), "clamps at 0 on left edge");

    assert_eq!(press.follow(Some(&player), locale, Some(at(319, 195))), None);
    assert_eq!(press.seeking(), Some(1000), "clamps at 1000 on right edge");

    // Drag below the bar and lift: commits Touch::Seek.
    assert_eq!(press.follow(Some(&player), locale, Some(at(160, 180))), None);
    let expected = press.seeking().expect("mid preview");
    assert!((490..=510).contains(&expected), "expected ~500, got {expected}");
    assert_eq!(press.follow(Some(&player), locale, None), Some(Touch::Seek(u32::from(expected))));
    assert_eq!(press.seeking(), None);
}

#[test]
fn latched_seek_cancels_cleanly_if_player_screen_closes() {
    let player = sample("music-playing");
    let list = sample("music-list");
    let locale = Language::DEFAULT.locale();
    let mut press = Press::default();

    assert_eq!(press.follow(Some(&player), locale, Some(at(160, 50))), None);
    assert!(press.seeking().is_some());
    assert_eq!(press.follow(Some(&list), locale, Some(at(200, 120))), None);
    assert_eq!(press.seeking(), None);
    assert_eq!(press.follow(Some(&list), locale, None), None);
}

#[test]
fn latched_seek_cancels_cleanly_when_prompt_covers_player() {
    let player = sample("music-playing");
    let prompt = sample("home-stop-ask").prompt;
    assert!(prompt.is_some());
    let prompted = BottomScreen { prompt, ..player.clone() };
    let locale = Language::DEFAULT.locale();

    // Prompt appearing mid-drag cancels seeking without committing.
    let mut press = Press::default();
    assert_eq!(press.follow(Some(&player), locale, Some(at(160, 50))), None);
    assert!(press.seeking().is_some());
    assert_eq!(press.follow(Some(&prompted), locale, Some(at(220, 50))), None);
    assert_eq!(press.seeking(), None);
    assert_eq!(press.follow(Some(&prompted), locale, None), None);

    // Prompt appearing on the lift frame also blocks commit.
    let mut press = Press::default();
    assert_eq!(press.follow(Some(&player), locale, Some(at(160, 50))), None);
    assert!(press.seeking().is_some());
    assert_eq!(press.follow(Some(&prompted), locale, None), None);
    assert_eq!(press.seeking(), None);
}

#[test]
fn seek_bar_live_preview_updates_knob_and_timestamp_inside_seek_card() {
    let resting = sample("music-playing");
    let mut scrubbing = resting.clone();
    let Bottom::Player(panel) = &mut scrubbing.body else { panic!("not PlayerPanel") };
    panel.seeking = Some(850);
    panel.elapsed = "2:48".into();

    let (rest_canvas, scrub_canvas) = (bottom(&resting), bottom(&scrubbing));
    assert_ne!(pixels(&rest_canvas, (8, 32, 304, 38)), pixels(&scrub_canvas, (8, 32, 304, 38)));
    // Lid card and buttons below the seek card stay untouched.
    assert_same(&rest_canvas, &scrub_canvas, (0, 74, 320, 166));
}

#[test]
fn music_screens_render_cjk_metadata_via_system_font() {
    let _ = system::install(Box::new(synthetic::font()));
    let mut screen = sample_top("music-playing");
    let Top::Playing(playing) = &mut screen.body else { panic!("not Playing") };
    playing.title = "あいう 漢字".into();
    playing.detail = "カタカナ · あ漢字".into();
    let canvas = top(&screen);
    assert!(pixels(&canvas, (20, 50, 360, 48)).iter().any(|pixel| *pixel != packed(PANEL)));
}

#[test]
fn volume_bar_drags_live_clamps_and_cancels_when_screen_leaves() {
    let player = sample("music-playing");
    let list = sample("music-list");
    let prompt = sample("home-stop-ask").prompt;
    let prompted = BottomScreen { prompt, ..player.clone() };
    let locale = Language::DEFAULT.locale();
    let mut press = Press::default();

    // Press inside VOLUME card updates live and latches.
    let Some(Touch::Volume(v0)) = press.follow(Some(&player), locale, Some(at(167, 80))) else {
        panic!("expected Touch::Volume on press");
    };
    assert!((45..=55).contains(&v0), "midpoint volume ~50, got {v0}");

    // Same x stays quiet; vertical drift updates live.
    assert_eq!(press.follow(Some(&player), locale, Some(at(167, 190))), None);
    assert_eq!(press.follow(Some(&player), locale, Some(at(0, 220))), Some(Touch::Volume(0)));
    assert_eq!(press.follow(Some(&player), locale, Some(at(319, 10))), Some(Touch::Volume(100)));
    assert_eq!(press.follow(Some(&player), locale, None), None);

    // Leaving player screen or prompt appearing cancels latched volume drag.
    assert!(matches!(press.follow(Some(&player), locale, Some(at(167, 80))), Some(Touch::Volume(_))));
    assert_eq!(press.follow(Some(&list), locale, Some(at(200, 80))), None);
    assert_eq!(press.follow(Some(&list), locale, None), None);

    assert!(matches!(press.follow(Some(&player), locale, Some(at(167, 80))), Some(Touch::Volume(_))));
    assert_eq!(press.follow(Some(&prompted), locale, Some(at(120, 80))), None);
    assert_eq!(press.follow(Some(&prompted), locale, None), None);
}

#[test]
fn volume_bar_renders_muted_and_partial_levels_inside_volume_card() {
    let full = sample("music-playing");
    let mut muted = full.clone();
    let Bottom::Player(panel) = &mut muted.body else { panic!("not PlayerPanel") };
    panel.volume = 0;

    let (full_canvas, muted_canvas) = (bottom(&full), bottom(&muted));
    assert_ne!(pixels(&full_canvas, (8, 69, 304, 22)), pixels(&muted_canvas, (8, 69, 304, 22)));
    // Seek above and lid plus buttons below stay untouched.
    assert_same(&full_canvas, &muted_canvas, (0, 32, 320, 36));
    assert_same(&full_canvas, &muted_canvas, (0, 94, 320, 146));
}

#[test]
fn now_playing_renders_cover_art_and_placeholder_without_clipping_hour_long_times() {
    let side = COVER_SIZE as usize;
    let art = Arc::new(Picture::from_pixels(side, side, vec![packed(0xD83820); side * side]).unwrap());

    for theme in [Theme::Dark, Theme::Light] {
        let mut without = sample_top("music-playing");
        let Top::Playing(playing) = &mut without.body else { panic!("not Playing") };
        playing.elapsed = "1:08:22".into();
        playing.length = "1:45:10".into();
        playing.next = vec![
            Queued { name: "Vice City Flash FM".into(), length: "1:12:04".into() },
            Queued { name: "Emotion 98.3".into(), length: "1:03:55".into() },
            Queued { name: "Fever 105".into(), length: "1:09:18".into() },
        ];
        playing.cover = None;

        let mut with_art = without.clone();
        let Top::Playing(playing_art) = &mut with_art.body else { panic!("not Playing") };
        playing_art.cover = Some(art.clone());

        let draw_checked = |screen| {
            let mut canvas = Canvas::new(TOP.0, TOP.1);
            canvas.set_palette(theme.palette());
            record::start();
            draw_top(&mut canvas, screen);
            let clips = record::finish();
            assert!(clips.is_empty(), "{theme:?}: unexpected clipping {clips:?}");
            canvas
        };

        let plain = draw_checked(&without);
        let covered = draw_checked(&with_art);
        // Cover frame (19..97, 31..109) renders cover pixels vs placeholder.
        assert_ne!(
            pixels(&plain, (20, 32, COVER_SIZE, COVER_SIZE)),
            pixels(&covered, (20, 32, COVER_SIZE, COVER_SIZE))
        );
        assert_eq!(covered.pixel(58, 70), packed(0xD83820), "{theme:?}: cover pixel blitted");
        // Metadata and Up Next outside the cover box stay identical.
        assert_same(&plain, &covered, (106, 24, 286, 124));
        assert_same(&plain, &covered, (8, 152, 384, 64));
    }

    // Hour-long timestamps fit on the bottom Seek card without clipping.
    let mut panel_screen = sample("music-playing");
    let Bottom::Player(panel) = &mut panel_screen.body else { panic!("not PlayerPanel") };
    panel.elapsed = "1:08:22".into();
    panel.length = "1:45:10".into();
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    record::start();
    draw_bottom(&mut canvas, &panel_screen);
    assert!(record::finish().is_empty(), "hour-long seek times must not clip");
}

#[test]
fn repeat_button_highlights_when_active_across_themes() {
    let active = sample("music-playing");
    let mut off = active.clone();
    let Bottom::Player(panel) = &mut off.body else { panic!("not PlayerPanel") };
    panel.repeat = Repeat::Off;

    for theme in [Theme::Dark, Theme::Light] {
        let mut on_canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
        on_canvas.set_palette(theme.palette());
        draw_bottom(&mut on_canvas, &active);

        let mut off_canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
        off_canvas.set_palette(theme.palette());
        draw_bottom(&mut off_canvas, &off);

        // Repeat sits in PANEL_SLOTS[2] (column 3, row 1: x=192..250, y=166..198).
        let repeat_area = (192, 166, 58, 32);
        assert_ne!(pixels(&on_canvas, repeat_area), pixels(&off_canvas, repeat_area), "{theme:?}: Repeat tint");
        assert!(
            pixels(&on_canvas, repeat_area).contains(&packed(theme.palette().primary)),
            "{theme:?}: active Repeat uses primary tint"
        );
    }
}

#[test]
fn favorite_star_and_all_music_views_render_cleanly() {
    let base_top = sample_top("music-list");
    let mut starred_top = base_top.clone();
    let Top::Files(list) = &mut starred_top.body else { panic!("not Files") };
    list.rows.rows[0].is_marked = true;
    let (plain, starred) = (top(&base_top), top(&starred_top));
    // Star badge renders in the left gutter on row 0.
    assert_ne!(pixels(&plain, (6, 48, 16, 20)), pixels(&starred, (6, 48, 16, 20)));

    let playing_base = sample_top("music-playing");
    let mut playing_fav = playing_base.clone();
    let Top::Playing(playing) = &mut playing_fav.body else { panic!("not Playing") };
    playing.is_favorite = true;
    let side = COVER_SIZE as usize;
    playing.cover = Some(Arc::new(Picture::from_pixels(side, side, vec![packed(0xD83820); side * side]).unwrap()));
    let mut fav_canvas = Canvas::new(TOP.0, TOP.1);
    record::start();
    draw_top(&mut fav_canvas, &playing_fav);
    assert!(record::finish().is_empty(), "cover + favorite star must not clip");
    assert_eq!(fav_canvas.pixel(58, 70), packed(0xD83820), "cover renders beside star");
    assert_ne!(pixels(&top(&playing_base), (350, 50, 40, 24)), pixels(&fav_canvas, (350, 50, 40, 24)));

    let mut panel_screen = sample("music-list");
    for view in ui::model::MusicView::ALL {
        let Bottom::FilePanel(panel) = &mut panel_screen.body else { panic!("not FilePanel") };
        panel.acts = ui::model::Acts::Songs(view);
        let _ = bottom(&panel_screen);
        assert!(sweep(&panel_screen, 152).contains(&Touch::Filter(view.index())));
    }
}

#[test]
fn resume_mini_player_renders_without_clipping_and_answers_tap() {
    let mut screen = sample("music-list-idle");
    let Bottom::FilePanel(panel) = &mut screen.body else { panic!("not FilePanel") };
    panel.mini_player = Some(MiniPlayer {
        title: "Low Tide Radio".into(),
        detail: "Northbound Tide · 1:23".into(),
        is_playing: false,
        is_resume: true,
    });
    assert_eq!(touch(&screen, 160, 112), Some(Touch::Playing));
    for theme in [Theme::Dark, Theme::Light] {
        let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
        canvas.set_palette(theme.palette());
        record::start();
        draw_bottom(&mut canvas, &screen);
        assert!(record::finish().is_empty(), "{theme:?}: resume plaque clipped");
    }
}

#[test]
fn playlists_root_disables_sort_and_empty_music_keeps_chips_and_mini_player() {
    let chips = [
        Touch::Key(Key::Left),
        Touch::Filter(0),
        Touch::Filter(1),
        Touch::Filter(2),
        Touch::Filter(3),
        Touch::Key(Key::Right),
    ];

    // Playlists root disables the Sort touch slot while keeping others.
    let playlists = sample("music-playlists");
    assert_eq!(sweep(&playlists, 152), chips);
    assert_eq!(sweep(&playlists, 182), [Key::Up, Key::Down, Key::A, Key::X].map(Touch::Key));
    assert_eq!(touch(&playlists, 160, 110), Some(Touch::Playing));

    // Empty music keeps view chips, Choose folder, and mini-player.
    let empty = sample("music-empty");
    assert_eq!(sweep(&empty, 10), []);
    assert_eq!(sweep(&empty, 152), chips);
    assert_eq!(sweep(&empty, 182), [Touch::Key(Key::A)]);
    assert_eq!(touch(&empty, 160, 110), None);

    let mut with_resume = empty.clone();
    let Bottom::FilePanel(panel) = &mut with_resume.body else { panic!("not FilePanel") };
    panel.mini_player = Some(MiniPlayer {
        title: "Low Tide Radio".into(),
        detail: "Northbound Tide · 1:23".into(),
        is_playing: false,
        is_resume: true,
    });
    assert_eq!(touch(&with_resume, 160, 112), Some(Touch::Playing));
    for theme in [Theme::Dark, Theme::Light] {
        let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
        canvas.set_palette(theme.palette());
        record::start();
        draw_bottom(&mut canvas, &with_resume);
        assert!(record::finish().is_empty(), "{theme:?}: empty music with resume clipped");
    }
}

#[test]
fn single_track_player_dims_prev_and_next_and_ignores_their_touches() {
    let multi = sample("music-playing");
    let mut single = multi.clone();
    let Bottom::Player(panel) = &mut single.body else { panic!("not PlayerPanel") };
    panel.position = "1 of 1".into();
    panel.can_step = false;

    // Multi-track queue enables Prev and Next touch controls.
    assert_eq!(sweep(&multi, 147), [Key::Up, Key::Y, Key::X].map(Touch::Key));
    assert_eq!(sweep(&multi, 182), [Key::Left, Key::Down, Key::Right, Key::Select, Key::A].map(Touch::Key));

    // Single-track queue disables Prev and Next while keeping others.
    assert_eq!(sweep(&single, 147), [Key::Y, Key::X].map(Touch::Key));
    assert_eq!(sweep(&single, 182), [Key::Left, Key::Right, Key::Select, Key::A].map(Touch::Key));
    assert_eq!(touch(&single, 99, 147), None);
    assert_eq!(touch(&single, 99, 182), None);

    // Dimmed Prev and Next render distinctly without clipping.
    for theme in [Theme::Dark, Theme::Light] {
        let mut multi_canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
        multi_canvas.set_palette(theme.palette());
        draw_bottom(&mut multi_canvas, &multi);

        let mut single_canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
        single_canvas.set_palette(theme.palette());
        record::start();
        draw_bottom(&mut single_canvas, &single);
        assert!(record::finish().is_empty(), "{theme:?}: single-track player clipped");

        let prev_area = (70, 131, 58, 32);
        let next_area = (70, 166, 58, 32);
        assert_ne!(pixels(&multi_canvas, prev_area), pixels(&single_canvas, prev_area), "{theme:?}: Prev dimmed");
        assert_ne!(pixels(&multi_canvas, next_area), pixels(&single_canvas, next_area), "{theme:?}: Next dimmed");
        // Seek controls beside Next stay visually unchanged.
        assert_same(&multi_canvas, &single_canvas, (9, 166, 58, 32));
        assert_same(&multi_canvas, &single_canvas, (131, 166, 58, 32));
    }
}

#[test]
fn playing_format_line_fits_with_channels_and_precise_sample_rates() {
    let base = sample_top("music-playing");
    for format in [
        "MP3 · 320 kb/s · 44.1 kHz · stereo",
        "OGG · 44.1 kHz · stereo",
        "FLAC · 1411 kb/s · 96 kHz · stereo",
        "WAV · 352 kb/s · 22.05 kHz · mono",
        "WAV · 11.025 kHz · mono",
    ] {
        let mut screen = base.clone();
        let Top::Playing(playing) = &mut screen.body else { panic!("not Playing") };
        playing.format = format.into();
        let mut canvas = Canvas::new(TOP.0, TOP.1);
        record::start();
        draw_top(&mut canvas, &screen);
        assert!(record::finish().is_empty(), "{format}: unexpected clipping");
    }
}

#[test]
fn busy_artists_summary_and_empty_loading_render_without_clipping() {
    let base_top = sample_top("music-artists");
    let mut empty_bottom = sample("music-artists");
    let Bottom::FilePanel(panel) = &mut empty_bottom.body else { panic!("not FilePanel") };
    panel.item = None;
    panel.primary = None;
    panel.is_primary_on = false;
    panel.empty = ui::model::PanelEmpty::Loading;

    for language in Language::ALL.into_iter().chain([Language::PSEUDO]) {
        let mut busy_top = base_top.clone();
        let Top::Files(list) = &mut busy_top.body else { panic!("not Files") };
        list.crumbs = vec![language.text(ui::Label::ChipArtists).into(), "music".into()];
        list.is_busy = true;
        let artists = language.counted_with(ui::Label::CountArtists, 14, &["14"]);
        let progress = language.fill(ui::Label::MusicScanProgress, &["142", "821", "17"]);
        list.summary = language.fill(ui::Label::FilesSummary, &[&artists, &progress]);

        let mut empty_top = busy_top.clone();
        let Top::Files(empty_list) = &mut empty_top.body else { panic!("not Files") };
        empty_list.rows.rows.clear();
        empty_list.rows.cursor = None;
        empty_list.rows.total = 0;
        let songs = language.counted_with(ui::Label::CountSongs, 420, &["420"]);
        empty_list.summary = language.fill(ui::Label::MusicScanningSongs, &[&songs]);

        for theme in Theme::ALL {
            for screen in [&busy_top, &empty_top] {
                let mut canvas = Canvas::new(TOP.0, TOP.1);
                canvas.set_palette(theme.palette());
                canvas.set_language(language);
                record::start();
                draw_top(&mut canvas, screen);
                let clips = record::finish();
                let allowed = |clip: &record::Clip| language == Language::PSEUDO && clip.left >= 316 && clip.top < 42;
                assert!(clips.iter().all(allowed), "{theme:?} {language:?}: busy Artists top clipped: {clips:?}");
            }
            let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
            canvas.set_palette(theme.palette());
            canvas.set_language(language);
            record::start();
            draw_bottom(&mut canvas, &empty_bottom);
            let clips = record::finish();
            let allowed_bottom = |clip: &record::Clip| {
                (142..162).contains(&clip.top)
                    || (language == Language::PSEUDO
                        && (clip.top >= 220 || clip.whole == "Northbound Tide · Coastal Drive"))
            };
            assert!(
                clips.iter().all(allowed_bottom),
                "{theme:?} {language:?}: unexpected busy empty panel clip: {clips:?}"
            );
        }
    }
}
