//! The screens through their public interface.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::model::controls::screenshot;
use ui::model::*;
use ui::palette::DARK;
use ui::screens::*;

/// Version 4: 33 modules, and borders on both sides.
const CODE_MODULES: i32 = 33 + 2 * 4;

#[test]
fn every_sample_draws() {
    for (name, top_screen) in samples::tops() {
        let canvas = top(&top_screen);
        assert!(pixels(&canvas, (0, 18, 400, 200)).iter().any(|pixel| *pixel != packed(BG)), "{name}");
        // A picture covers the status bar too.
        if !matches!(top_screen.body, Top::Picture(_) | Top::Scan(_)) {
            // The status row carries no navigation help.
            assert_plain(&canvas, (0, 0, 8, 18), BAR);
            if top_screen.has_tabs {
                assert!(
                    pixels(&canvas, (330, 222, 62, 18)).iter().any(|pixel| *pixel != packed(BAR)),
                    "{name}: L R Tabs"
                );
            }
        }
    }
    for (name, bottom_screen) in samples::bottoms() {
        assert!(bottom(&bottom_screen).pixels().iter().any(|pixel| *pixel != packed(BG)), "{name}");
    }
    let names: Vec<&str> = samples::bottoms().iter().map(|(n, _)| *n).collect();
    for board in ["home", "system", "settings", "debug", "qr"] {
        assert!(names.contains(&board) && samples::tops().iter().any(|(n, _)| *n == board), "{board}");
    }
}

#[test]
fn tabs_answer_on_every_page() {
    for (name, bottom_screen) in samples::bottoms() {
        let has_sheet = matches!(&bottom_screen.body, Bottom::Clocks(page) if page.sheet.is_some() || page.menu.picker.is_some())
            || matches!(&bottom_screen.body, Bottom::Menu(menu) if menu.picker.is_some());
        let is_alone = matches!(
            bottom_screen.body,
            Bottom::Qr { .. }
                | Bottom::Notice(_)
                | Bottom::Pad(_)
                | Bottom::Keyboard(_)
                | Bottom::Unlock(_)
                | Bottom::Reader(_)
                | Bottom::Setup(_)
                | Bottom::Shot(_)
                | Bottom::Scan(_)
        );
        if has_sheet || bottom_screen.prompt.is_some() || is_alone {
            continue;
        }
        let width = 320 / Tab::ALL.len() as i32;
        for (i, tab) in Tab::ALL.iter().enumerate() {
            assert_eq!(touch(&bottom_screen, width * i as i32 + width / 2, 221), Some(Touch::Tab(*tab)), "{name}");
        }
        assert_eq!(touch(&bottom_screen, 0, 202), Some(Touch::Tab(Tab::Home)), "{name}");
        assert_eq!(touch(&bottom_screen, 319, 239), Some(Touch::Tab(Tab::System)), "{name}");
        assert!(!matches!(touch(&bottom_screen, 300, 201), Some(Touch::Tab(Tab::System))), "{name}");
        assert_eq!(touch(&bottom_screen, 320, 221), None, "{name}");
    }
}

#[test]
fn rows_answer_where_they_are_drawn() {
    let menu = sample("system");
    assert_eq!(touch(&menu, 160, 32), Some(Touch::Row(0)));
    assert_eq!(touch(&menu, 10, 199), Some(Touch::Row(5)));
    assert_eq!(touch(&menu, 160, 201), None);
}

#[test]
fn buttons_answer_with_their_keys() {
    let key = |button: Key| Some(Touch::Key(button));
    let home = sample("home");
    assert_eq!(touch(&home, 270, 58), key(Key::A));
    assert_eq!(touch(&home, 200, 58), key(Key::Y));
    assert_eq!(touch(&home, 99, 186), key(Key::X));
    assert_eq!(touch(&home, 160, 186), key(Key::Select));
    assert_eq!(touch(&home, 221, 186), key(Key::Start));
    // The devices card shows; it does not act.
    assert_eq!(touch(&home, 160, 120), None);
    assert_eq!(touch(&home, 160, 153), None);
    let off = sample("home-off");
    assert_eq!(touch(&off, 270, 58), key(Key::A));
    assert_eq!(touch(&off, 160, 120), None);

    for page in ["browse-panel", "settings", "debug"] {
        assert_eq!(touch(&sample(page), 20, 14), key(Key::B), "{page}");
        assert_eq!(touch(&sample(page), 0, 0), key(Key::B), "{page}");
    }
    for page in ["system", "titles-panel", "home"] {
        assert_eq!(touch(&sample(page), 20, 14), None, "{page}");
    }
}

/// A short System menu with `actions` under it.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn menu_with(actions: Vec<Command>) -> BottomScreen {
    let mut bottom_screen = sample("system");
    let Bottom::Menu(menu) = &mut bottom_screen.body else { panic!() };
    menu.rows.rows.truncate(3);
    (menu.rows.cursor, menu.rows.first, menu.rows.total) = (None, 0, 3);
    menu.actions = actions;
    bottom_screen
}

#[test]
fn actions_answer_and_span_the_row() {
    let all =
        [(Key::A, "Launch"), (Key::X, "Uninstall"), (Key::Y, "Sort")].map(|(key, label)| Command::new(key, label));
    for count in 0..=3 {
        let files = menu_with(all[..count].to_vec());
        let taken = (0..320).filter(|x| touch(&files, *x, 175).is_some()).collect::<Vec<i32>>();
        if count == 0 {
            assert_eq!(taken, [] as [i32; 0]);
            assert_plain(&bottom(&files), (0, 146, 320, 56), BG);
            continue;
        }
        assert_eq!(sweep(&files, 175), all[..count].iter().map(|command| Touch::Key(command.key)).collect::<Vec<_>>());
        // The row spans 8 to 312 with 6 pixel gaps.
        assert_eq!((taken[0], taken[taken.len() - 1]), (8, 311), "{count}");
        assert_eq!(taken.len() as i32, 304 - 6 * (count as i32 - 1), "{count}");
        assert_eq!(touch(&files, 100, 157), None);
        assert_eq!(touch(&files, 100, 192), None);
    }
}

#[test]
fn long_action_labels_shorten_inside_the_row() {
    let files =
        menu_with(vec![Command::new(Key::A, long()), Command::new(Key::Select, long()), Command::new(Key::Y, "Sort")]);
    let canvas = bottom(&files);
    assert_plain(&canvas, (0, 146, 8, 56), BG);
    assert_plain(&canvas, (312, 146, 8, 56), BG);
    assert_plain(&canvas, (0, 192, 320, 10), BG);
    assert_eq!(sweep(&files, 175), [Key::A, Key::Select, Key::Y].map(Touch::Key));
}

#[test]
fn a_prompt_leaves_only_its_two_buttons() {
    let mut bottom_screen = sample("titles-panel-new");
    let shown = std::sync::Arc::make_mut(bottom_screen.prompt.as_mut().unwrap());
    shown.alternative = None;
    shown.lines = vec![Line::new("Frees 2.7 GB", Tone::Muted), Line::new("Deletes save data", Tone::Bad)];
    assert_eq!(touch(&bottom_screen, 93, 163), Some(Touch::Key(Key::B)));
    assert_eq!(touch(&bottom_screen, 227, 163), Some(Touch::Key(Key::Y)));
    let mut answers: Vec<Touch> = (0..240).flat_map(|y| sweep(&bottom_screen, y)).collect();
    answers.dedup();
    answers.sort_by_key(|touch| *touch == Touch::Key(Key::Y));
    answers.dedup();
    assert_eq!(answers, [Touch::Key(Key::B), Touch::Key(Key::Y)]);
    for (x, y) in [(160, 220), (160, 100), (20, 14), (100, 190), (160, 163), (160, 145), (160, 181)] {
        assert_eq!(touch(&bottom_screen, x, y), None, "{x} {y}");
    }
    // The screen behind is dimmed, not drawn over.
    let plain = bottom(&BottomScreen { prompt: None, ..bottom_screen.clone() });
    let dimmed = bottom(&bottom_screen);
    assert_ne!(pixels(&plain, (0, 202, 320, 38)), pixels(&dimmed, (0, 202, 320, 38)));
    assert!(
        pixels(&dimmed, (0, 0, 320, 46))
            .iter()
            .zip(pixels(&plain, (0, 0, 320, 46)))
            .all(|(dimmed_pixel, plain_pixel)| *dimmed_pixel <= plain_pixel)
    );
}

#[test]
fn the_code_closes_from_anywhere() {
    let bottom_screen = sample("qr");
    for (x, y) in [(0, 0), (319, 239), (160, 120), (160, 220), (20, 14)] {
        assert_eq!(touch(&bottom_screen, x, y), Some(Touch::Key(Key::B)));
    }
    // A square code with a clear border.
    let canvas = bottom(&bottom_screen);
    let white: Vec<(i32, i32)> =
        (0..240).flat_map(|y| (0..320).map(move |x| (x, y))).filter(|(x, y)| canvas.pixel(*x, *y) == 0xFFFF).collect();
    let (left, right) =
        (white.iter().map(|point| point.0).min().unwrap(), white.iter().map(|point| point.0).max().unwrap());
    let (top, bottom) =
        (white.iter().map(|point| point.1).min().unwrap(), white.iter().map(|point| point.1).max().unwrap());
    assert_eq!(right - left, bottom - top);
    let side = right - left + 1;
    let module = side / CODE_MODULES;
    assert_eq!(side, module * CODE_MODULES);
    assert_plain(&canvas, (left, top, side, 4 * module), DARK.code_paper);
    assert_plain(&canvas, (left, top, 4 * module, side), DARK.code_paper);
}

#[test]
fn a_notice_answers_only_on_its_buttons() {
    let find = |name: &str| samples::bottoms().into_iter().find(|(n, _)| *n == name).unwrap().1;
    let updating = find("update-receiving");
    assert_eq!(touch(&updating, 160, 175), Some(Touch::Key(Key::X)));
    assert_eq!(touch(&updating, 160, 221), None);
    assert_eq!(touch(&updating, 160, 100), None);
}

#[test]
fn a_folder_being_read_shows_and_answers_only_its_cancel() {
    let reading = sample("browse-reading");
    assert_eq!(touch(&reading, 160, 175), Some(Touch::Key(Key::B)));
    let outside = (0..240).step_by(7).filter(|y| !(158..192).contains(y));
    assert!({ outside }.all(|y| (0..320).step_by(7).all(|x| touch(&reading, x, y).is_none())));
    // Without a title no card is drawn above the button.
    assert_plain(&bottom(&reading), (0, 0, 320, 150), BG);
}

#[test]
fn a_delete_followed_on_screen_answers_only_its_buttons() {
    let deleting = sample("browse-deleting");
    assert_eq!(touch(&deleting, 100, 175), Some(Touch::Key(Key::B)));
    assert_eq!(touch(&deleting, 260, 175), Some(Touch::Key(Key::X)));
    let outside = (0..240).step_by(7).filter(|y| !(158..192).contains(y));
    assert!({ outside }.all(|y| (0..320).step_by(7).all(|x| touch(&deleting, x, y).is_none())));
    assert_plain(&bottom(&deleting), (0, 0, 320, 150), BG);
}

#[test]
fn the_log_page_scrolls_and_saves_by_touch() {
    let log = sample("log");
    let taps = [(38, 186, Key::Up), (99, 186, Key::Down), (160, 186, Key::Left), (221, 186, Key::Right)];
    for (x, y, key) in taps.into_iter().chain([(282, 186, Key::X), (20, 14, Key::B)]) {
        assert_eq!(touch(&log, x, y), Some(Touch::Key(key)), "{key:?}");
    }
    assert_eq!(touch(&log, 288, 221), Some(Touch::Tab(Tab::System)));
    assert_eq!(touch(&log, 160, 60), None);
    // Newest lines: thumb at the end. Empty log: full.
    let lit = |bottom_screen: &BottomScreen, x: i32| bottom(bottom_screen).pixel(x, 61) == packed(DARK.accent);
    assert!(lit(&log, 296) && !lit(&log, 24));
    let mut oldest = log.clone();
    let Bottom::Log(page) = &mut oldest.body else { panic!() };
    page.first = 0;
    assert!(lit(&oldest, 24) && !lit(&oldest, 296));
    assert!(!lit(&sample("log-empty"), 160));
}

#[test]
fn a_menu_header_button_answers_and_leaves_six_rows() {
    let diag = sample("diag");
    assert_eq!(touch(&diag, 260, 14), Some(Touch::Key(Key::X)));
    assert_eq!(touch(&diag, 20, 14), Some(Touch::Key(Key::B)));
    assert_eq!(touch(&diag, 160, 190), Some(Touch::Row(5)));
}

#[test]
fn the_button_test_leaves_only_by_its_exit() {
    let pad = samples::bottoms().into_iter().find(|(n, _)| *n == "pad").unwrap().1;
    assert_eq!(touch(&pad, 260, 14), Some(Touch::Key(Key::B)));
    let elsewhere = (0..240).step_by(5).flat_map(|y| (0..320).step_by(5).map(move |x| (x, y)));
    let taps: Vec<_> = elsewhere.filter(|(x, y)| touch(&pad, *x, *y).is_some()).collect();
    assert!(taps.iter().all(|(x, y)| (214..312).contains(x) && (3..25).contains(y)), "{taps:?}");
}

#[test]
fn every_fact_row_stays_on_its_card() {
    let long = "0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF";
    let rows = (0..FACT_ROWS + 3).map(|i| Pair::new(format!("A rather long label {i}"), long)).collect();
    let page = TopScreen {
        body: Top::Facts(Facts { title: "Kernel".into(), rows, table: None }),
        ..samples::tops().into_iter().next().unwrap().1
    };
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    draw_top(&mut canvas, &page);
    let card = (canvas.pixel(200, 30), canvas.pixel(200, 218));
    // Nothing is drawn between the card and the hint bar.
    assert!((216..222).all(|y| (0..TOP.0).all(|x| canvas.pixel(x, y) == card.1)));
    assert_ne!(card.0, card.1);
}

#[test]
fn an_update_fills_a_bar_and_keeps_its_button_below() {
    let start = sample_top("update-receiving");
    let lit =
        |top_screen: &TopScreen| (40..360).filter(|x| top(top_screen).pixel(*x, 170) == packed(DARK.accent)).count();
    assert!(lit(&start) > 60 && lit(&start) < 140, "{}", lit(&start));
    // The top screen leaves the buttons to the bottom one.
    assert_eq!(touch(&sample("update-receiving"), 160, 175), Some(Touch::Key(Key::X)));
}

#[test]
fn the_monitor_keeps_four_groups_apart() {
    let gutters = [(196, 24, 8, 192), (8, 131, 384, 6), (0, 18, 400, 6), (0, 216, 400, 6)];
    let canvas = top(&sample_top("monitor"));
    for area in gutters {
        assert_plain(&canvas, area, BG);
    }
    // Both ends of each line are drawn inside its plot.
    let inked = |x: i32| (50..102).any(|y| canvas.pixel(x, y) == packed(DARK.accent));
    assert!(inked(22) && inked(181) && inked(218) && inked(377));
    let mut long = sample_top("monitor");
    let Top::Monitor(monitor) = &mut long.body else { panic!() };
    for gauge in monitor.panels.iter_mut().flat_map(|panel| panel.rows.iter_mut()) {
        (gauge.label, gauge.value) = ("A rather long label".into(), "A value far too long to fit".into());
    }
    for trace in monitor.graphs.iter_mut().flat_map(|graph| graph.traces.iter_mut()) {
        (trace.label, trace.value, trace.points) = ("A long label".into(), "A long value".into(), vec![255; 300]);
    }
    let canvas = top(&long);
    for area in gutters.into_iter().chain([(0, 24, 8, 192), (392, 24, 8, 192)]) {
        assert_plain(&canvas, area, BG);
    }
}

#[test]
fn the_system_overview_keeps_four_groups_apart() {
    let canvas = top(&sample_top("system"));
    for area in [(196, 24, 8, 194), (8, 119, 384, 3), (0, 18, 400, 6), (0, 217, 400, 5)] {
        assert_plain(&canvas, area, BG);
    }
}

#[test]
fn a_canvas_is_stored_as_a_screen_reads_it() {
    let mut canvas = Canvas::new(4, 3);
    canvas.rect(1, 0, 2, 2, 0xFFFFFF);
    canvas.blit(3, 2, 1, &[0x1234]);
    // Columns left to right, each from its bottom pixel up.
    let w = 0xFFFF;
    assert_eq!(canvas.pixels(), [0, 0, 0, 0, w, w, 0, w, w, 0x1234, 0, 0]);
    assert_eq!((canvas.pixel(1, 0), canvas.pixel(2, 1), canvas.pixel(1, 2), canvas.pixel(3, 2)), (w, w, 0, 0x1234));
    canvas.rect(-5, -5, 100, 100, 0);
    canvas.rect(2, 2, 5, 0, 0xFFFFFF);
    canvas.blit(-1, -1, 2, &[1, 2, 3, 4]);
    assert_eq!(canvas.pixels(), [0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn nand_access_and_debug_show_side_by_side() {
    let mut top_screen = sample_top("debug");
    top_screen.status.has_nand_access = false;
    let debug = top(&top_screen);
    top_screen.status.has_nand_access = true;
    let both = top(&top_screen);
    top_screen.status.is_debug = false;
    let nand = top(&top_screen);
    let tags = (70, 0, 160, 22);
    assert_ne!(pixels(&both, tags), pixels(&nand, tags));
    assert_ne!(pixels(&both, tags), pixels(&debug, tags));
    assert_ne!(pixels(&debug, tags), pixels(&nand, tags));
}

#[test]
fn a_check_setting_shows_its_last_run_under_its_value() {
    let has_line = |name: &str| {
        let line = pixels(&top(&sample_top(name)), (22, 148, 200, 10));
        line.iter().any(|pixel| *pixel != line[0])
    };
    assert!(has_line("updates-homebrew") && has_line("updates-homebrew-never"));
    assert!(!has_line("settings-home-log"));
    // Values are chips below; the card ends with the value.
    for name in ["settings-date", "settings-folder", "settings-home-log"] {
        assert_plain(&top(&sample_top(name)), (16, 145, 368, 68), PANEL);
    }
}

#[test]
fn a_note_sits_in_the_middle_of_the_top_screen() {
    for (name, noted) in samples::picture::noted() {
        let plain = top(&noted.top);
        let mut canvas = top(&noted.top);
        draw_note(&mut canvas, &noted.text, noted.tone);
        assert_same(&plain, &canvas, (0, 0, 400, 96));
        assert_same(&plain, &canvas, (0, 144, 400, 96));
        assert_ne!(pixels(&plain, (100, 107, 200, 26)), pixels(&canvas, (100, 107, 200, 26)), "{name}");
        // Centred, clear of the sides.
        assert_same(&plain, &canvas, (0, 96, 3, 48));
        assert_same(&plain, &canvas, (397, 96, 3, 48));
    }
    let noted = samples::picture::noted();
    let drawn = |name: &str| {
        let noted = &noted.iter().find(|(known, _)| *known == name).unwrap().1;
        let mut canvas = top(&noted.top);
        draw_note(&mut canvas, "Screenshot", noted.tone);
        canvas
    };
    // The failure is inked apart from the success.
    assert_ne!(
        pixels(&drawn("shot-saved"), (100, 107, 200, 26)),
        pixels(&drawn("shot-not-saved"), (100, 107, 200, 26))
    );
}

#[test]
fn a_note_sits_in_the_middle_of_the_touch_screen() {
    for (name, noted) in samples::picture::noted() {
        let plain = bottom(&noted.bottom);
        let mut canvas = bottom(&noted.bottom);
        draw_note(&mut canvas, &noted.text, noted.tone);
        assert_same(&plain, &canvas, (0, 0, 320, 96));
        assert_same(&plain, &canvas, (0, 144, 320, 96));
        assert_same(&plain, &canvas, (0, 96, 3, 48));
        assert_same(&plain, &canvas, (317, 96, 3, 48));
        assert_ne!(pixels(&plain, (16, 107, 288, 26)), pixels(&canvas, (16, 107, 288, 26)), "{name}");
    }
}

#[test]
fn the_screenshot_keys_sit_before_the_tabs_and_give_way() {
    let bar = |x: i32, w: i32| (x, 222, w, 18);
    for (name, shot) in [("titles-list", "titles-list-shot"), ("browse", "browse-shot"), ("home", "home-shot")] {
        let (plain, shooting) = (top(&sample_top(name)), top(&sample_top(shot)));
        assert_same(&plain, &shooting, bar(0, 200));
        assert_same(&plain, &shooting, bar(330, 70));
        assert!(pixels(&shooting, bar(215, 104)) != pixels(&plain, bar(215, 104)), "{shot}");
        assert_plain(&plain, bar(215, 104), BAR);
    }
    // Without tabs the keys end the line.
    let qr = top(&sample_top("qr-shot"));
    assert!(pixels(&qr, bar(330, 62)).iter().any(|pixel| *pixel != packed(BAR)));
    // A crowded line keeps what A and B do.
    let crowded = |shot: bool| TopScreen {
        hints: vec![Hint::fixed(&[Key::A], "Install and delete afterwards"), Hint::fixed(&[Key::B], "Back")],
        screenshot: shot.then_some(screenshot::ZL_ZR),
        ..sample_top("titles-list")
    };
    let (shown, kept) = (top(&crowded(false)), top(&crowded(true)));
    assert_same(&shown, &kept, bar(0, 400));
    assert!(pixels(&kept, bar(190, 40)).iter().any(|pixel| *pixel != packed(PANEL)), "B Back is drawn");
}

#[test]
fn the_bars_of_a_card_share_one_track() {
    let canvas = top(&sample_top("system"));
    let inks = [packed(DARK.progress), packed(DARK.track)];
    // The Load card's five rows; one has no bar.
    let ends = |row: i32| {
        let on_bar = |x: &i32| inks.contains(&canvas.pixel(*x, 52 + row * 13));
        ((204..392).find(on_bar), (204..392).rev().find(on_bar))
    };
    let first = ends(0);
    assert!(first.0.is_some() && first.0 < first.1);
    assert!([2, 3, 4].iter().all(|row| ends(*row) == first), "{:?}", (0..5).map(ends).collect::<Vec<_>>());
    assert_eq!(ends(1), (None, None));
}
