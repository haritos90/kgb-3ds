//! Every sample screen reaches a watching page bit for bit.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use server::mirror::{self, Header, Shape, Target, compare, decode, encode_changes, encode_whole, write_screen};
use support::samples;
use ui::model::{PinClock, Top, TopScreen};
use ui::palette::{Theme, ThemePalette};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_note, draw_top, pin_cover};
use ui::{Canvas, Language};

/// The largest keyframe screen a sample may make, in bytes.
const TOP_KEYFRAME_MOST: usize = 72 * 1024;
const BOTTOM_KEYFRAME_MOST: usize = 56 * 1024;

/// A sample screen as its canvas holds it.
struct Drawn {
    name: String,
    pixels: Vec<u16>,
}

fn kept(name: &str, canvas: &Canvas) -> Drawn {
    Drawn { name: name.to_string(), pixels: canvas.pixels().to_vec() }
}

fn tops() -> Vec<Drawn> {
    samples::texts::set_language(Language::DEFAULT);
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    let mut all: Vec<Drawn> = samples::tops()
        .iter()
        // The camera's picture is withheld, so no page gets it.
        .filter(|(_, model)| !matches!(model.body, Top::Scan(_)))
        .map(|(name, model)| {
            draw_top(&mut canvas, model);
            kept(name, &canvas)
        })
        .collect();
    all.extend(samples::picture::noted().into_iter().map(|(name, noted)| {
        draw_top(&mut canvas, &noted.top);
        draw_note(&mut canvas, &noted.text, noted.tone);
        kept(name, &canvas)
    }));
    all
}

fn bottoms() -> Vec<Drawn> {
    samples::texts::set_language(Language::DEFAULT);
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    let mut all: Vec<Drawn> = samples::bottoms()
        .iter()
        .map(|(name, model)| {
            draw_bottom(&mut canvas, model);
            kept(name, &canvas)
        })
        .collect();
    all.extend(samples::picture::noted().into_iter().map(|(name, noted)| {
        draw_bottom(&mut canvas, &noted.bottom);
        draw_note(&mut canvas, &noted.text, noted.tone);
        kept(name, &canvas)
    }));
    all
}

/// An answer holding one screen's spans; the other holds none.
fn answer(is_top: bool, spans: u32, coded: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    Header::default().write(&mut bytes);
    let (top, bottom) = if is_top { ((spans, coded), (0, &[][..])) } else { ((0, &[][..]), (spans, coded)) };
    write_screen(&mut bytes, top.0, [top.1]);
    write_screen(&mut bytes, bottom.0, [bottom.1]);
    bytes
}

#[test]
fn the_page_and_the_canvases_agree_on_the_screens() {
    let shape = |(w, h): (i32, i32)| Shape { w: w as usize, h: h as usize };
    assert_eq!((shape(TOP), shape(BOTTOM)), (mirror::TOP, mirror::BOTTOM));
}

/// Keyframes and changes of `screens` round-trip; gives the largest keyframe.
fn round_trip(shape: Shape, screens: &[Drawn], is_top: bool) -> (usize, String) {
    let (mut largest, mut page, mut shadow) = ((0, String::new()), vec![0; shape.pixels()], vec![0; shape.pixels()]);
    let (mut columns, mut coded) = (Vec::new(), Vec::new());
    for Drawn { name, pixels } in screens {
        coded.clear();
        let spans = encode_whole(shape, pixels, &mut coded);
        largest = largest.max((coded.len(), name.clone()));
        let mut fresh = vec![0; shape.pixels()];
        apply(&answer(is_top, spans, &coded), is_top, &mut fresh);
        assert!(&fresh == pixels, "{name}: its keyframe");
        coded.clear();
        compare(shape, &shadow, pixels, &mut columns);
        let spans = encode_changes(shape, &mut shadow, pixels, &columns, &mut coded);
        apply(&answer(is_top, spans, &coded), is_top, &mut page);
        assert!(&page == pixels, "{name}: the change from the sample before");
    }
    largest
}

/// Applies `bytes` to `page`, one of the two screens.
fn apply(bytes: &[u8], is_top: bool, page: &mut [u16]) {
    let (mut top, mut bottom) = (vec![0; mirror::TOP.pixels()], vec![0; mirror::BOTTOM.pixels()]);
    let mine = if is_top { &mut top } else { &mut bottom };
    mine.copy_from_slice(page);
    let target = Target { shape: mirror::TOP, pixels: &mut top };
    decode(bytes, target, Target { shape: mirror::BOTTOM, pixels: &mut bottom }).unwrap();
    page.copy_from_slice(if is_top { &top } else { &bottom });
}

#[test]
fn every_sample_round_trips_and_its_keyframe_stays_small() {
    let (top, top_name) = round_trip(mirror::TOP, &tops(), true);
    assert!(top <= TOP_KEYFRAME_MOST, "{top_name}: a top keyframe of {top} bytes");
    let (bottom, bottom_name) = round_trip(mirror::BOTTOM, &bottoms(), false);
    assert!(bottom <= BOTTOM_KEYFRAME_MOST, "{bottom_name}: a bottom keyframe of {bottom} bytes");
}

/// Home with PIN `pin`: drawn, then as pages get it.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn home_with(canvas: &mut Canvas, screen: &TopScreen, pin: &str) -> (Vec<u16>, Vec<u16>) {
    let mut screen = screen.clone();
    let Top::Home(home) = &mut screen.body else { panic!("not Home") };
    home.pin = Some(pin.to_string());
    draw_top(canvas, &screen);
    let (drawn, cover) = (canvas.pixels().to_vec(), pin_cover(canvas, &screen).unwrap());
    let mut seen = drawn.clone();
    cover.paint(&mut seen, TOP.1 as usize);
    (drawn, seen)
}

#[test]
fn no_pixel_a_page_sees_of_home_tells_one_pin_from_another() {
    samples::texts::set_language(Language::DEFAULT);
    let (_, home) = samples::tops().into_iter().find(|(name, _)| *name == "home").unwrap();
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    for theme in Theme::ALL {
        canvas.set_palette(theme.palette());
        for language in Language::ALL.into_iter().chain([Language::PSEUDO]) {
            canvas.set_language(language);
            // Six digits as the app has them; others in case.
            for length in [6, 1, 8] {
                let pins = ('0'..='9').map(|digit| digit.to_string().repeat(length));
                let mixed = "9081726354"[..length].to_string();
                let mut seen = pins.chain([mixed]).map(|pin| home_with(&mut canvas, &home, &pin));
                let (drawn, first) = seen.next().unwrap();
                assert!(drawn != first, "{theme:?} {language:?}: the cover lies over the PIN");
                for (drawn, covered) in seen {
                    assert!(covered == first && drawn != first, "{theme:?} {language:?} {length}");
                }
            }
        }
    }
}

#[test]
fn a_page_sees_the_time_left_beside_each_covered_pin() {
    samples::texts::set_language(Language::DEFAULT);
    let (_, home) = samples::tops().into_iter().find(|(name, _)| *name == "home").unwrap();
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    let mut seen = |(left, nand_left): (u8, u8)| {
        let mut screen = home.clone();
        let Top::Home(home) = &mut screen.body else { panic!("not Home") };
        home.clock = Some(PinClock { left, period: 30 });
        (home.nand_pin, home.nand_clock) = (Some("246810".into()), Some(PinClock { left: nand_left, period: 30 }));
        home_with(&mut canvas, &screen, "123456").1
    };
    assert_ne!(seen((18, 18)), seen((4, 18)), "the PIN's pie is covered");
    assert_ne!(seen((18, 18)), seen((18, 4)), "the NAND PIN's pie is covered");
}

/// Home with page PIN, NAND PIN and console-only log.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn home_with_nand(
    canvas: &mut Canvas,
    screen: &TopScreen,
    pin: Option<&str>,
    nand_pin: Option<&str>,
    logged_pin: Option<&str>,
) -> (Vec<u16>, Vec<u16>) {
    let mut screen = screen.clone();
    let Top::Home(home) = &mut screen.body else { panic!("not Home") };
    home.pin = pin.map(str::to_string);
    home.clock = pin.map(|_| PinClock { left: 18, period: 30 });
    home.nand_pin = nand_pin.map(str::to_string);
    home.nand_clock = nand_pin.map(|_| PinClock { left: 18, period: 30 });
    if let Some(logged) = logged_pin {
        let mut rows: Vec<_> = home.log.iter().take(2).cloned().collect();
        rows.push(ui::model::LogLine {
            time: "14:30:02".into(),
            label: ui::Label::LogNandPin,
            values: vec![logged.into()],
            count: None,
            tone: ui::model::Tone::Warn,
            is_console_only: true,
        });
        rows.extend(home.log.iter().skip(2).take(2).cloned());
        home.log = rows.into();
    }
    draw_top(canvas, &screen);
    let (drawn, cover) = (canvas.pixels().to_vec(), pin_cover(canvas, &screen).unwrap());
    let mut seen = drawn.clone();
    cover.paint(&mut seen, TOP.1 as usize);
    (drawn, seen)
}

#[test]
fn no_pixel_a_page_sees_of_home_tells_one_nand_pin_from_another() {
    samples::texts::set_language(Language::DEFAULT);
    let (_, home) = samples::tops().into_iter().find(|(name, _)| *name == "home").unwrap();
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    let variants: Vec<String> = ('0'..='9').map(|digit| digit.to_string().repeat(6)).chain(["908172".into()]).collect();
    for theme in Theme::ALL {
        canvas.set_palette(theme.palette());
        for language in Language::ALL.into_iter().chain([Language::PSEUDO]) {
            canvas.set_language(language);
            for (page_pin, show_nand, show_log) in
                [(Some("482913"), true, true), (None, true, true), (None, true, false), (None, false, true)]
            {
                let mut seen = variants.iter().map(|digits| {
                    let spaced = format!("{} {}", &digits[..3], &digits[3..]);
                    home_with_nand(
                        &mut canvas,
                        &home,
                        page_pin,
                        show_nand.then_some(digits.as_str()),
                        show_log.then_some(spaced.as_str()),
                    )
                });
                let (drawn, first) = seen.next().unwrap();
                assert!(drawn != first, "{theme:?} {language:?} {page_pin:?} {show_nand} {show_log}");
                for (drawn, covered) in seen {
                    assert!(
                        covered == first && drawn != first,
                        "{theme:?} {language:?} {page_pin:?} {show_nand} {show_log}"
                    );
                }
            }
        }
    }
}

/// Home with a console-only log row at `at`.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn home_with_log_row(
    canvas: &mut Canvas,
    screen: &TopScreen,
    (nand_pin, rows): (Option<&str>, usize),
    (at, time, payload): (usize, &str, &str),
) -> (Vec<u16>, Vec<u16>) {
    let mut screen = screen.clone();
    let Top::Home(home) = &mut screen.body else { panic!("not Home") };
    home.pin = None;
    home.clock = None;
    home.nand_pin = nand_pin.map(str::to_string);
    let mut lines: Vec<_> = (0..rows)
        .map(|row| ui::model::LogLine {
            time: format!("14:30:{row:02}"),
            label: ui::Label::LogDebugOn,
            values: Vec::new(),
            count: None,
            tone: ui::model::Tone::Muted,
            is_console_only: false,
        })
        .collect();
    lines[at] = ui::model::LogLine {
        time: time.into(),
        label: ui::Label::LogNandPin,
        values: vec![payload.into()],
        count: None,
        tone: ui::model::Tone::Warn,
        is_console_only: true,
    };
    home.log = lines.into();
    draw_top(canvas, &screen);
    let (drawn, cover) = (canvas.pixels().to_vec(), pin_cover(canvas, &screen).unwrap());
    let mut seen = drawn.clone();
    cover.paint(&mut seen, TOP.1 as usize);
    (drawn, seen)
}

#[test]
fn no_pixel_of_a_console_only_log_line_with_descenders_or_accents_leaks() {
    samples::texts::set_language(Language::DEFAULT);
    let (_, home) = samples::tops().into_iter().find(|(name, _)| *name == "home").unwrap();
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    let payloads = ["000 000", "gjpqy руф çý ÁÍÑ |", "jgpqyçýруф ÁÉÍÓÚÑЁЙ gjpqy руф çý ÁÍÑ gjpqy руф çý ÁÍÑ", ""];
    for theme in Theme::ALL {
        canvas.set_palette(theme.palette());
        for language in Language::ALL.into_iter().chain([Language::PSEUDO]) {
            canvas.set_language(language);
            for layout @ (_, rows) in [(None, 9usize), (Some("246810"), 7usize)] {
                for at in [0, rows / 2, rows - 1] {
                    for time in ["14:30:02", ""] {
                        let mut seen = payloads
                            .iter()
                            .map(|payload| home_with_log_row(&mut canvas, &home, layout, (at, time, payload)));
                        let (drawn, first) = seen.next().unwrap();
                        assert!(drawn != first, "{theme:?} {language:?} {rows} {at} {time:?}");
                        for (drawn, covered) in seen {
                            assert!(covered == first && drawn != first, "{theme:?} {language:?} {rows} {at} {time:?}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_covered_log_row_keeps_the_line_above_intact() {
    samples::texts::set_language(Language::DEFAULT);
    let (_, home) = samples::tops().into_iter().find(|(name, _)| *name == "home").unwrap();
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    let (h, ascent) = (TOP.1 as usize, ui::text::Text::Detail.face().ascent);
    for (nand_pin, rows, first_baseline) in [(None, 9usize, 107i32), (Some("246810"), 7usize, 133i32)] {
        let at = rows / 2;
        let baseline = first_baseline + at as i32 * 13;
        let (_, covered) = home_with_log_row(&mut canvas, &home, (nand_pin, rows), (at, "14:30:02", "gjpqy руф"));
        let mut plain = home.clone();
        let Top::Home(body) = &mut plain.body else { panic!("not Home") };
        body.pin = None;
        body.clock = None;
        body.nand_pin = nand_pin.map(str::to_string);
        let mut lines: Vec<_> = (0..rows)
            .map(|row| ui::model::LogLine {
                time: format!("14:30:{row:02}"),
                label: ui::Label::LogDebugOn,
                values: Vec::new(),
                count: None,
                tone: ui::model::Tone::Muted,
                is_console_only: false,
            })
            .collect();
        lines[at] = ui::model::LogLine {
            time: "14:30:02".into(),
            label: ui::Label::LogNandPin,
            values: vec![String::new()],
            count: None,
            tone: ui::model::Tone::Warn,
            is_console_only: false,
        };
        body.log = lines.into();
        draw_top(&mut canvas, &plain);
        let mut reference = canvas.pixels().to_vec();
        if let Some(cover) = pin_cover(&canvas, &plain) {
            cover.paint(&mut reference, h);
        }
        // Every row above this line's ascent stays untouched.
        let untouched_until = (baseline - ascent) as usize;
        for x in 0..TOP.0 as usize {
            for y in 0..untouched_until {
                let index = x * h + (h - 1 - y);
                assert_eq!(covered[index], reference[index], "rows={rows} x={x} y={y}");
            }
        }
    }
}
