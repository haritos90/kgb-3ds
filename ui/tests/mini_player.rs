//! Music mini-player plaque: equalizer, marquee, touch lighting, and redraw.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::model::{Acts, Bottom, BottomScreen, Flowing, Held, Key, MiniPlayer, MusicView, Tone, Touch};
use ui::palette::{Theme, ThemePalette};
use ui::screens::{BOTTOM, Point, Press, draw_bottom, mini_player_overflows, redraw_bottom};
use ui::{Canvas, Language};

const ICON_BOX: Area = (18, 104, 16, 16);
const TEXT_BAND: Area = (42, 92, 178, 40);
const BUTTON_BAND: Area = (220, 96, 86, 32);
const LONG_TITLE: &str = "Midnight Signal Across the Eastern Harbor";

fn at(x: i32, y: i32) -> Point {
    Point { x, y }
}

fn drawn(screen: &BottomScreen, theme: Theme) -> Canvas {
    drawn_in(screen, theme, Language::DEFAULT)
}

fn drawn_in(screen: &BottomScreen, theme: Theme, language: Language) -> Canvas {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_palette(theme.palette());
    canvas.set_language(language);
    draw_bottom(&mut canvas, screen);
    canvas
}

fn count_color(canvas: &Canvas, area: Area, color: u32) -> usize {
    pixels(canvas, area).into_iter().filter(|pixel| *pixel == packed(color)).count()
}

fn with_mini(screen: &BottomScreen, mini: Option<MiniPlayer>, flow: Option<Flowing>) -> BottomScreen {
    let mut next = screen.clone();
    assert!(matches!(&next.body, Bottom::FilePanel(_)), "not FilePanel");
    if let Bottom::FilePanel(panel) = &mut next.body {
        panel.mini_player = mini;
    }
    next.flow = flow;
    next
}

#[test]
fn equalizer_animates_in_flow_ink_when_playing_and_stays_distinct_when_paused_or_resume() {
    let base = sample("music-list");
    let paused_mini = MiniPlayer {
        title: "Low Tide Radio".into(),
        detail: "Northbound Tide · Coastal Drive".into(),
        is_playing: false,
        is_resume: false,
    };
    let resume_mini = MiniPlayer {
        title: "Low Tide Radio".into(),
        detail: "Northbound Tide · 1:23".into(),
        is_playing: false,
        is_resume: true,
    };

    for theme in Theme::ALL {
        let colors = theme.palette();
        let mut seen = Vec::new();
        for step in 0..8 {
            let screen = BottomScreen { flow: Some(Flowing::song(step)), ..base.clone() };
            let canvas = drawn(&screen, theme);
            let box_pixels = pixels(&canvas, ICON_BOX);
            assert!(
                count_color(&canvas, ICON_BOX, colors.activity_flow) > 0,
                "{theme:?} step {step}: playing icon uses activity_flow"
            );
            assert!(!seen.contains(&box_pixels), "{theme:?} step {step}: duplicate equalizer frame");
            seen.push(box_pixels);
        }

        // Without flow (e.g. screens off), equalizer stays static.
        let static_playing = drawn(&BottomScreen { flow: None, ..base.clone() }, theme);
        assert_eq!(pixels(&static_playing, ICON_BOX), seen[0], "{theme:?}: static icon matches frame 0");

        // Paused live track stays static in accent ink, not activity_flow.
        let paused_0 = drawn(&with_mini(&base, Some(paused_mini.clone()), Some(Flowing::marquee(0))), theme);
        let paused_5 = drawn(&with_mini(&base, Some(paused_mini.clone()), Some(Flowing::marquee(5))), theme);
        assert_eq!(pixels(&paused_0, ICON_BOX), pixels(&paused_5, ICON_BOX), "{theme:?}: paused stays static");
        assert_eq!(count_color(&paused_0, ICON_BOX, colors.activity_flow), 0, "{theme:?}: paused avoids flow ink");
        assert!(count_color(&paused_0, ICON_BOX, colors.accent) > 0, "{theme:?}: paused uses accent ink");

        // Saved resume stays static in muted ink with Resume button.
        let resume = drawn(&with_mini(&base, Some(resume_mini.clone()), None), theme);
        assert_eq!(count_color(&resume, ICON_BOX, colors.activity_flow), 0, "{theme:?}: resume avoids flow ink");
        assert!(count_color(&resume, ICON_BOX, colors.muted_text) > 0, "{theme:?}: resume uses muted ink");
        assert_ne!(pixels(&paused_0, BUTTON_BAND), pixels(&resume, BUTTON_BAND), "{theme:?}: Player vs Resume label");
    }
}

#[test]
fn marquee_scrolls_intermittently_and_never_bleeds_into_icon_or_button() {
    let short_mini = MiniPlayer {
        title: "Low Tide Radio".into(),
        detail: "Northbound Tide · Coastal Drive".into(),
        is_playing: false,
        is_resume: false,
    };
    let long_mini = MiniPlayer { title: LONG_TITLE.into(), ..short_mini.clone() };
    assert!(!mini_player_overflows(&short_mini, Language::DEFAULT));
    assert!(mini_player_overflows(&long_mini, Language::DEFAULT));

    // Short title stays stationary across all steps.
    let base = sample("music-list");
    let short_0 = bottom(&with_mini(&base, Some(short_mini.clone()), Some(Flowing::marquee(0))));
    for step in [10, 25, 45, 90] {
        let later = bottom(&with_mini(&base, Some(short_mini.clone()), Some(Flowing::marquee(step))));
        assert_same(&short_0, &later, TEXT_BAND);
    }

    // Long title holds, scrolls, holds at end, and wraps.
    let at_step = |step| bottom(&with_mini(&base, Some(long_mini.clone()), Some(Flowing::marquee(step))));
    let start_0 = at_step(0);
    let start_20 = at_step(20);
    let mid_45 = at_step(45);
    assert_same(&start_0, &start_20, TEXT_BAND);
    assert_ne!(pixels(&start_0, TEXT_BAND), pixels(&mid_45, TEXT_BAND));

    // Scrolled text never bleeds into icon or button.
    for step in [0, 25, 35, 45, 65, 90, 140] {
        let frame = at_step(step);
        assert_same(&start_0, &frame, (8, 90, 34, 44));
        assert_same(&start_0, &frame, (220, 90, 92, 44));
    }
}

#[test]
fn touching_anywhere_on_plaque_or_holding_y_lights_player_button_and_releases_to_playing() {
    let resting = sample("mini-player-playing");
    let locale = Language::DEFAULT.locale();
    let mut press = Press::default();

    // Left (icon), middle (title/metadata), and right (button) all register.
    for spot in [at(22, 112), at(120, 112), at(265, 112)] {
        assert_eq!(press.follow(Some(&resting), locale, Some(spot)), None);
        assert_eq!(press.held(), Some(Held::Key(Key::Y)), "touch down at {spot:?} lights Y button");
        assert_eq!(press.follow(Some(&resting), locale, None), Some(Touch::Playing), "lift at {spot:?} opens player");
        assert_eq!(press.held(), None);
    }

    // Dragging off cancels held highlight and emits nothing on lift.
    assert_eq!(press.follow(Some(&resting), locale, Some(at(120, 112))), None);
    assert_eq!(press.held(), Some(Held::Key(Key::Y)));
    assert_eq!(press.follow(Some(&resting), locale, Some(at(120, 150))), None);
    assert_eq!(press.held(), None);
    assert_eq!(press.follow(Some(&resting), locale, None), None);

    // Held::Key(Key::Y) lights only the prominent button across every theme.
    let held = BottomScreen { held: Some(Held::Key(Key::Y)), ..resting.clone() };
    for theme in Theme::ALL {
        let colors = theme.palette();
        let plain = drawn(&resting, theme);
        let lit = drawn(&held, theme);
        assert!(
            count_color(&lit, BUTTON_BAND, colors.warning) > count_color(&plain, BUTTON_BAND, colors.warning),
            "{theme:?}: button lights in warning fill"
        );
        // Everything outside the button band stays untouched.
        assert_same(&plain, &lit, (0, 0, 320, 96));
        assert_same(&plain, &lit, (0, 128, 320, 112));
        assert_same(&plain, &lit, (0, 96, 220, 32));

        // Partial redraw relights the button identically and cheaply.
        let mut canvas = plain;
        let before = canvas.written();
        assert!(redraw_bottom(&mut canvas, &resting, &held), "{theme:?}: partial relight on");
        let full = drawn(&held, theme);
        assert!(canvas.pixels() == full.pixels(), "{theme:?}: relight on differs");
        assert!(canvas.written() - before < full.written() / 4, "{theme:?}: relight wrote too many pixels");

        assert!(redraw_bottom(&mut canvas, &held, &resting), "{theme:?}: partial relight off");
        assert!(canvas.pixels() == drawn(&resting, theme).pixels(), "{theme:?}: relight off differs");
    }
}

#[test]
fn plaque_layout_has_clean_gaps_and_zero_overlap_with_card_chips_and_controls() {
    for name in ["mini-player-playing", "mini-player-scrolled", "mini-player-resume", "mini-player-held"] {
        let screen = sample(name);
        for theme in Theme::ALL {
            let canvas = drawn(&screen, theme);
            let surface = theme.palette().surface;
            // Clean surface gaps: card->plaque, plaque->chips, chips->controls.
            assert_plain(&canvas, (0, 84, 320, 6), surface);
            assert_plain(&canvas, (0, 134, 320, 8), surface);
            assert_plain(&canvas, (0, 162, 320, 4), surface);
        }
    }
}

#[test]
fn mini_player_partial_redraw_matches_full_draw_across_all_themes() {
    let base = sample("mini-player-playing");
    let long_paused = MiniPlayer {
        title: LONG_TITLE.into(),
        detail: "Northbound Tide · Coastal Drive".into(),
        is_playing: false,
        is_resume: false,
    };
    let short_playing = MiniPlayer {
        title: "Low Tide Radio".into(),
        detail: "Northbound Tide · Coastal Drive".into(),
        is_playing: true,
        is_resume: false,
    };
    let resume_mini = MiniPlayer {
        title: "Low Tide Radio".into(),
        detail: "Northbound Tide · 1:23".into(),
        is_playing: false,
        is_resume: true,
    };

    for theme in Theme::ALL {
        // Playing overflowing title through hold, scroll, end, and stop.
        let mut shown = base.clone();
        let mut canvas = drawn(&shown, theme);
        let full_written = drawn(&shown, theme).written();
        for step in [0, 1, 24, 25, 30, 45, 75, 110, 160] {
            let next = BottomScreen {
                flow: Some(Flowing {
                    steps: step,
                    has_jobs: false,
                    has_song: true,
                    has_marquee: true,
                    marquee_steps: step,
                }),
                ..base.clone()
            };
            let before = canvas.written();
            assert!(redraw_bottom(&mut canvas, &shown, &next), "{theme:?} playing step {step}");
            assert!(canvas.pixels() == drawn(&next, theme).pixels(), "{theme:?} playing step {step} mismatch");
            assert!(canvas.written() - before < full_written / 2, "{theme:?} step {step} wrote too much");
            shown = next;
        }
        let stopped = BottomScreen { flow: None, ..base.clone() };
        assert!(redraw_bottom(&mut canvas, &shown, &stopped), "{theme:?} stop flow");
        assert!(canvas.pixels() == drawn(&stopped, theme).pixels(), "{theme:?} stop flow mismatch");

        // Paused + overflowing marquee writes zero pixels during start hold.
        let mut paused = with_mini(&base, Some(long_paused.clone()), Some(Flowing::marquee(0)));
        let mut paused_canvas = drawn(&paused, theme);
        let hold_next = with_mini(&base, Some(long_paused.clone()), Some(Flowing::marquee(10)));
        let before = paused_canvas.written();
        assert!(redraw_bottom(&mut paused_canvas, &paused, &hold_next), "{theme:?} paused hold");
        assert_eq!(paused_canvas.written(), before, "{theme:?} paused hold should write 0 pixels");
        assert!(paused_canvas.pixels() == drawn(&hold_next, theme).pixels(), "{theme:?}: paused hold mismatch");
        paused = hold_next;

        let scroll_next = with_mini(&base, Some(long_paused.clone()), Some(Flowing::marquee(40)));
        let before = paused_canvas.written();
        assert!(redraw_bottom(&mut paused_canvas, &paused, &scroll_next), "{theme:?} paused scroll");
        assert!(paused_canvas.written() - before < full_written / 2);
        assert!(paused_canvas.pixels() == drawn(&scroll_next, theme).pixels(), "{theme:?} paused scroll mismatch");

        // Non-overflowing song + state transitions + held toggles.
        let states = [
            with_mini(&base, Some(short_playing.clone()), Some(Flowing::song(2))),
            with_mini(&base, Some(short_playing.clone()), Some(Flowing::song(3))),
            BottomScreen {
                held: Some(Held::Key(Key::Y)),
                ..with_mini(&base, Some(short_playing.clone()), Some(Flowing::song(4)))
            },
            with_mini(&base, Some(resume_mini.clone()), None),
            with_mini(&base, None, None),
            with_mini(&base, Some(short_playing.clone()), Some(Flowing::song(6))),
        ];
        let mut prev = states[0].clone();
        let mut trans_canvas = drawn(&prev, theme);
        for (step, next) in states.iter().skip(1).enumerate() {
            assert!(redraw_bottom(&mut trans_canvas, &prev, next), "{theme:?} transition {step}");
            assert!(trans_canvas.pixels() == drawn(next, theme).pixels(), "{theme:?} transition {step} mismatch");
            prev = next.clone();
        }
    }
}

#[test]
fn has_marquee_false_keeps_title_still_and_skips_marquee_redraw() {
    let base = sample("music-list");
    let long_paused = MiniPlayer {
        title: LONG_TITLE.into(),
        detail: "Northbound Tide · Coastal Drive".into(),
        is_playing: false,
        is_resume: false,
    };
    let resting = bottom(&with_mini(&base, Some(long_paused.clone()), None));
    let scrolled = bottom(&with_mini(&base, Some(long_paused.clone()), Some(Flowing::marquee(45))));
    assert_ne!(pixels(&resting, TEXT_BAND), pixels(&scrolled, TEXT_BAND));

    // Flowing::song keeps title at zero without has_marquee.
    let song_flow = with_mini(&base, Some(long_paused.clone()), Some(Flowing::song(45)));
    assert_same(&resting, &bottom(&song_flow), TEXT_BAND);

    // Disabled marquee_steps keeps title at zero.
    let disabled = Flowing { steps: 45, has_jobs: false, has_song: false, has_marquee: false, marquee_steps: 45 };
    let disabled_screen = with_mini(&base, Some(long_paused.clone()), Some(disabled));
    assert_same(&resting, &bottom(&disabled_screen), TEXT_BAND);

    // Partial redraw skips plaque repaint when has_marquee stays false.
    let start = with_mini(
        &base,
        Some(long_paused),
        Some(Flowing { steps: 0, has_jobs: false, has_song: false, has_marquee: false, marquee_steps: 0 }),
    );
    let mut canvas = drawn(&start, Theme::Dark);
    let before = canvas.written();
    assert!(redraw_bottom(&mut canvas, &start, &disabled_screen));
    assert_eq!(canvas.written(), before, "disabled marquee must not repaint plaque");
    assert!(canvas.pixels() == drawn(&disabled_screen, Theme::Dark).pixels(), "disabled redraw mismatch");
}

#[test]
fn equalizer_requires_has_song_even_when_playing_with_other_flow() {
    let base = sample("music-list");
    for theme in Theme::ALL {
        let static_canvas = drawn(&BottomScreen { flow: None, ..base.clone() }, theme);
        let dancing_5 = drawn(&BottomScreen { flow: Some(Flowing::song(5)), ..base.clone() }, theme);
        assert_ne!(pixels(&static_canvas, ICON_BOX), pixels(&dancing_5, ICON_BOX));

        for flow in [Flowing::jobs(5), Flowing::marquee(5)] {
            let canvas = drawn(&BottomScreen { flow: Some(flow), ..base.clone() }, theme);
            assert_same(&static_canvas, &canvas, ICON_BOX);
        }
    }

    // Job ticks alone must not animate or repaint the equalizer.
    let job_0 = BottomScreen { flow: Some(Flowing::jobs(0)), ..base.clone() };
    let job_5 = BottomScreen { flow: Some(Flowing::jobs(5)), ..base };
    let mut canvas = drawn(&job_0, Theme::Dark);
    assert!(redraw_bottom(&mut canvas, &job_0, &job_5));
    assert!(canvas.pixels() == drawn(&job_5, Theme::Dark).pixels(), "jobs flow mismatch");
    assert_same(&drawn(&job_0, Theme::Dark), &canvas, ICON_BOX);
}

#[test]
fn non_plaque_and_non_music_file_panel_changes_reject_plaque_partial_redraw() {
    type PanelEdit = fn(&mut ui::model::FilePanel);
    let base = sample("mini-player-playing");
    let mutate = |edit: PanelEdit| {
        let mut next = base.clone();
        assert!(matches!(&next.body, Bottom::FilePanel(_)));
        if let Bottom::FilePanel(panel) = &mut next.body {
            edit(panel);
        }
        next
    };

    let edits: [(&str, PanelEdit); 9] = [
        ("item", |panel| panel.item = None),
        ("acts", |panel| panel.acts = Acts::Songs(MusicView::Artists)),
        ("primary", |panel| panel.primary = Some("Open".into())),
        ("is_primary_on", |panel| panel.is_primary_on = !panel.is_primary_on),
        ("can_go_up", |panel| panel.can_go_up = !panel.can_go_up),
        ("is_searched", |panel| panel.is_searched = !panel.is_searched),
        ("status", |panel| panel.status = "1 selected".into()),
        ("status_tone", |panel| panel.status_tone = Tone::Warn),
        ("clipboard", |panel| panel.clipboard = "2 items".into()),
    ];
    for (name, edit) in edits {
        let next = mutate(edit);
        let mut canvas = drawn(&base, Theme::Dark);
        assert!(!redraw_bottom(&mut canvas, &base, &next), "non-plaque change {name} must not partial-redraw");
    }

    // Non-Music FilePanel changes never use Music plaque partial redraw.
    let files = sample("browse-panel");
    let with_plaque = with_mini(
        &files,
        Some(MiniPlayer { title: "Song".into(), detail: String::new(), is_playing: true, is_resume: false }),
        None,
    );
    let mut canvas = drawn(&files, Theme::Dark);
    assert!(!redraw_bottom(&mut canvas, &files, &with_plaque), "non-Music panel must reject plaque redraw");
}

#[test]
fn utf8_empty_and_pseudo_language_partial_redraw_match_full_draw() {
    let base = sample("music-list");
    let cases = [
        MiniPlayer {
            title: "Ночной сигнал над восточной гаванью".into(),
            detail: "Северный Прибой · Морской путь".into(),
            is_playing: true,
            is_resume: false,
        },
        MiniPlayer {
            title: "Café Étoile — Mélodie d'Automne à Montmartre".into(),
            detail: "Élodie Laurent · Chansons d'Hiver".into(),
            is_playing: false,
            is_resume: true,
        },
        MiniPlayer { title: String::new(), detail: String::new(), is_playing: false, is_resume: false },
        MiniPlayer { title: LONG_TITLE.into(), detail: String::new(), is_playing: true, is_resume: false },
    ];
    for language in [Language::DEFAULT, Language::PSEUDO] {
        for theme in [Theme::Dark, Theme::Light] {
            for mini in &cases {
                let make_flow = |step| Flowing {
                    steps: step,
                    has_jobs: false,
                    has_song: mini.is_playing,
                    has_marquee: true,
                    marquee_steps: step,
                };
                let mut shown = with_mini(&base, Some(mini.clone()), Some(make_flow(0)));
                let mut canvas = drawn_in(&shown, theme, language);
                let start_snapshot = drawn_in(&shown, theme, language);
                for step in [1, 25, 42, 90] {
                    let next = with_mini(&base, Some(mini.clone()), Some(make_flow(step)));
                    assert!(
                        redraw_bottom(&mut canvas, &shown, &next),
                        "{language:?} {theme:?} '{}' step {step}",
                        mini.title
                    );
                    let full = drawn_in(&next, theme, language);
                    assert!(
                        canvas.pixels() == full.pixels(),
                        "{language:?} {theme:?} '{}' step {step} mismatch",
                        mini.title
                    );
                    // Scrolled UTF-8 text never bleeds into icon or border.
                    if !mini.is_playing {
                        assert_same(&start_snapshot, &canvas, (8, 90, 34, 44));
                    }
                    assert_same(&start_snapshot, &canvas, (304, 90, 8, 44));
                    shown = next;
                }
            }
        }
    }
}

#[test]
fn marquee_uses_marquee_steps_independently_of_flow_steps() {
    let base = sample("music-list");
    let long_paused = MiniPlayer {
        title: LONG_TITLE.into(),
        detail: "Northbound Tide · Coastal Drive".into(),
        is_playing: false,
        is_resume: false,
    };
    let make = |steps, has_song, marquee_steps| {
        with_mini(
            &base,
            Some(long_paused.clone()),
            Some(Flowing { steps, has_jobs: false, has_song, has_marquee: true, marquee_steps }),
        )
    };
    let resting = bottom(&with_mini(&base, Some(long_paused.clone()), None));
    let expected_scrolled = bottom(&with_mini(&base, Some(long_paused.clone()), Some(Flowing::marquee(45))));

    // High flow.steps with zero marquee_steps stays at offset zero.
    assert_same(&resting, &bottom(&make(45, true, 0)), TEXT_BAND);

    // Zero flow.steps with scrolled marquee_steps still scrolls cleanly.
    let scrolled = bottom(&make(0, false, 45));
    assert_ne!(pixels(&resting, TEXT_BAND), pixels(&scrolled, TEXT_BAND));
    assert_same(&expected_scrolled, &scrolled, TEXT_BAND);

    // Advancing flow.steps during marquee start hold writes zero pixels.
    let (hold_a, hold_b) = (make(40, false, 0), make(45, false, 10));
    let mut canvas = drawn(&hold_a, Theme::Dark);
    let before = canvas.written();
    assert!(redraw_bottom(&mut canvas, &hold_a, &hold_b));
    assert_eq!(canvas.written(), before, "start hold must write 0 pixels");
    assert!(canvas.pixels() == drawn(&hold_b, Theme::Dark).pixels(), "start hold mismatch");

    // Advancing marquee_steps with constant flow.steps repaints to match full.
    let (start, moved) = (make(0, false, 0), make(0, false, 40));
    let mut move_canvas = drawn(&start, Theme::Dark);
    let before = move_canvas.written();
    assert!(redraw_bottom(&mut move_canvas, &start, &moved));
    assert!(move_canvas.written() > before, "marquee scroll must repaint");
    assert!(move_canvas.pixels() == drawn(&moved, Theme::Dark).pixels(), "marquee scroll mismatch");
}
