//! Renders every sample screen to PNG files.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failure here stops the run")]

use std::fs::File;
use std::io::BufWriter;

use server::time::DateFormat;
use ui::palette::{Theme, ThemePalette};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_note, draw_top, pin_cover};
use ui::{Canvas, Language};

#[path = "../tests/samples/mod.rs"]
mod samples;

fn save(canvas: &Canvas, path: &str) {
    save_pixels(canvas.pixels(), (canvas.w, canvas.h), path);
}

/// Saves a screen's `pixels`, kept as a canvas keeps them.
fn save_pixels(pixels: &[u16], (w, h): (i32, i32), path: &str) {
    let mut enc = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    let mut writer = enc.write_header().unwrap();
    let rows = (0..h).flat_map(|y| (0..w).map(move |x| pixels[(x * h + h - 1 - y) as usize]));
    let data: Vec<u8> = rows
        .flat_map(|pixel| {
            let (red, green, blue) = ((pixel >> 11) & 31, (pixel >> 5) & 63, pixel & 31);
            [(red << 3 | red >> 2) as u8, (green << 2 | green >> 4) as u8, (blue << 3 | blue >> 2) as u8]
        })
        .collect();
    writer.write_image_data(&data).unwrap();
}

#[expect(clippy::large_unopt_stack_frames, reason = "host-only preview renderer")]
fn render(out: &str, theme: Theme, language: Language) {
    std::fs::create_dir_all(out).unwrap();
    samples::texts::set_language(language);
    let mut top = Canvas::new(TOP.0, TOP.1);
    top.set_palette(theme.palette());
    top.set_language(language);
    for (name, model) in samples::tops() {
        draw_top(&mut top, &model);
        save(&top, &format!("{out}/{name}-top.png"));
        // As a watching page sees it, the page PIN covered.
        if let Some(cover) = pin_cover(&top, &model).filter(|_| WATCHED.contains(&name)) {
            let mut seen = top.pixels().to_vec();
            cover.paint(&mut seen, TOP.1 as usize);
            save_pixels(&seen, TOP, &format!("{out}/{name}-watched-top.png"));
        }
    }
    for (name, noted) in samples::picture::noted() {
        draw_top(&mut top, &noted.top);
        draw_note(&mut top, &noted.text, noted.tone);
        save(&top, &format!("{out}/{name}-top.png"));
    }
    let mut bottom = Canvas::new(BOTTOM.0, BOTTOM.1);
    bottom.set_palette(theme.palette());
    bottom.set_language(language);
    for (name, noted) in samples::picture::noted() {
        draw_bottom(&mut bottom, &noted.bottom);
        draw_note(&mut bottom, &noted.text, noted.tone);
        save(&bottom, &format!("{out}/{name}-bottom.png"));
    }
    for (name, model) in samples::bottoms() {
        draw_bottom(&mut bottom, &model);
        save(&bottom, &format!("{out}/{name}-bottom.png"));
    }
    // Screens full of numbers, in the marks their samples name.
    let marked = samples::numbers::locale();
    top.set_locale(marked);
    bottom.set_locale(marked);
    for (name, model) in samples::numbers::tops() {
        draw_top(&mut top, &model);
        save(&top, &format!("{out}/{name}-top.png"));
    }
    for (name, model) in samples::numbers::bottoms() {
        draw_bottom(&mut bottom, &model);
        save(&bottom, &format!("{out}/{name}-bottom.png"));
    }
}

/// Samples also drawn as a watching page sees them.
const WATCHED: [&str; 5] = ["home", "pin-home-full", "pin-home-ending", "home-both-pins", "home-nand-pin-only"];
/// Asks for the pseudo-language alone, in the default theme.
const PSEUDO_ARGUMENT: &str = "pseudo";
/// Names a font file to stand in for the console's.
const SYSTEM_FONT: &str = "SYSTEM_FONT";

fn main() {
    if let Some(path) = std::env::var_os(SYSTEM_FONT) {
        ui::font::system::install(Box::new(std::fs::read(path).unwrap())).unwrap();
    }
    let mut arguments = std::env::args().skip(1);
    let out = arguments.next().expect("output folder");
    match arguments.next() {
        Some(pseudo) if pseudo == PSEUDO_ARGUMENT => return render(&out, Theme::DEFAULT, Language::PSEUDO),
        Some(pattern) => samples::dates::set(DateFormat::from_pattern(&pattern).expect("a date pattern")),
        None => {}
    }
    // Default language and theme at the top, others in subfolders.
    let sub = |folder: &str, name: &str, is_default: bool| {
        if is_default { folder.to_string() } else { format!("{folder}/{name}") }
    };
    for language in Language::ALL {
        let folder = sub(&out, language.code(), language == Language::DEFAULT);
        for theme in Theme::ALL {
            render(&sub(&folder, theme.key(), theme == Theme::DEFAULT), theme, language);
        }
    }
}
