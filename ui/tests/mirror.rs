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

/// `screen` as drawn, then as pages get it.
fn as_seen(canvas: &mut Canvas, screen: &TopScreen) -> (Vec<u16>, Vec<u16>) {
    draw_top(canvas, screen);
    let drawn = canvas.pixels().to_vec();
    let mut seen = drawn.clone();
    if let Some(cover) = pin_cover(canvas, screen) {
        cover.paint(&mut seen, TOP.1 as usize);
    }
    (drawn, seen)
}

/// Home with PIN `pin`: drawn, then as pages get it.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn home_with(canvas: &mut Canvas, screen: &TopScreen, pin: &str) -> (Vec<u16>, Vec<u16>) {
    let mut screen = screen.clone();
    let Top::Home(home) = &mut screen.body else { panic!("not Home") };
    home.pin = Some(pin.to_string());
    as_seen(canvas, &screen)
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

/// `screen` with `pin` for every PIN: drawn, then as seen.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn seen_with(canvas: &mut Canvas, screen: &TopScreen, pin: &str) -> (Vec<u16>, Vec<u16>) {
    let mut screen = screen.clone();
    let Top::Home(home) = &mut screen.body else { panic!("not Home") };
    [&mut home.pin, &mut home.nand_pin].into_iter().flatten().for_each(|shown| *shown = pin.to_string());
    as_seen(canvas, &screen)
}

#[test]
fn every_state_of_the_server_card_covers_each_pin_it_shows() {
    samples::texts::set_language(Language::DEFAULT);
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    let (mut shown, mut without) = (0, 0);
    for (name, screen) in samples::tops() {
        let Top::Home(home) = &screen.body else { continue };
        let has_pin = home.pin.is_some() || home.nand_pin.is_some();
        for theme in Theme::ALL {
            canvas.set_palette(theme.palette());
            let (first, first_seen) = seen_with(&mut canvas, &screen, "482913");
            let (other, other_seen) = seen_with(&mut canvas, &screen, "077605");
            assert_eq!(first != other, has_pin, "{theme:?} {name}: the digits are not where they show");
            assert!(first_seen == other_seen, "{theme:?} {name}: a page can tell one PIN from another");
        }
        *(if has_pin { &mut shown } else { &mut without }) += 1;
    }
    assert!(shown >= 20 && without >= 1, "{shown} samples with a PIN, {without} without");
}

/// Home with page PIN and NAND PIN.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn home_with_nand(canvas: &mut Canvas, screen: &TopScreen, pin: Option<&str>, nand_pin: &str) -> (Vec<u16>, Vec<u16>) {
    let mut screen = screen.clone();
    let Top::Home(home) = &mut screen.body else { panic!("not Home") };
    let clock = Some(PinClock { left: 18, period: 30 });
    (home.pin, home.clock) = (pin.map(str::to_string), clock.filter(|_| pin.is_some()));
    (home.nand_pin, home.nand_clock) = (Some(nand_pin.to_string()), clock);
    as_seen(canvas, &screen)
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
            for page_pin in [Some("482913"), None] {
                let mut seen = variants.iter().map(|digits| home_with_nand(&mut canvas, &home, page_pin, digits));
                let (drawn, first) = seen.next().unwrap();
                assert!(drawn != first, "{theme:?} {language:?} {page_pin:?}");
                for (drawn, covered) in seen {
                    assert!(covered == first && drawn != first, "{theme:?} {language:?} {page_pin:?}");
                }
            }
        }
    }
}
