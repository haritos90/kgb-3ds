//! Rasterises fonts into glyph tables; writes palettes and card places.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a failure here stops the build")]

#[path = "../tools/tsv.rs"]
#[expect(dead_code, reason = "the other build scripts use the rest")]
mod tsv;

mod card;
mod themes;

#[path = "src/font/ink.rs"]
mod ink;

#[path = "../tools/keyboard.rs"]
mod keyboard;

mod keyboard_layout;

use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::{env, fs};

use keyboard::KeyboardFile;
use keyboard_layout::Cap;
use themes::Value;

const THEMES: &str = "themes.tsv";
const CARD: &str = "title_card.tsv";
const KEYBOARDS: &str = "../lang/keyboards";

/// Every face: Latin, Cyrillic, common punctuation, arrows.
const BASE: &[(u32, u32)] = &[
    (0x20, 0x7E),
    (0xA0, 0xFF),
    (0x131, 0x131),
    (0x152, 0x153),
    (0x400, 0x45F),
    (0x2013, 0x2014),
    (0x2018, 0x201D),
    (0x2022, 0x2022),
    (0x2026, 0x2026),
    (0x20AC, 0x20AC),
    (0x2122, 0x2122),
    (0x2190, 0x2193),
    (0x2212, 0x2212),
];

const LATIN_EXTENDED_A: (u32, u32) = (0x100, 0x17F);

/// Faces that draw names: Greek, symbols, numerals, circled digits.
const SYMBOLS: &[(u32, u32)] = &[
    (0x386, 0x3CE),
    (0x2010, 0x2015),
    (0x201E, 0x201E),
    (0x2020, 0x2021),
    (0x2030, 0x2033),
    (0x2039, 0x203A),
    (0x2116, 0x2116),
    (0x2160, 0x216F),
    (0x221E, 0x221E),
    (0x2248, 0x2248),
    (0x2252, 0x2252),
    (0x2260, 0x2260),
    (0x2264, 0x2265),
    (0x2460, 0x2473),
    (0x25CB, 0x25CB),
    (0x2605, 0x2606),
    (0x2661, 0x2661),
    (0x2665, 0x2665),
    (0x266A, 0x266B),
];

/// What a face carries beyond the base.
#[derive(Clone, Copy)]
enum Coverage {
    Base,
    Latin,
    Names,
}

impl Coverage {
    fn chars(self) -> BTreeSet<u32> {
        let extra: &[(u32, u32)] = if matches!(self, Self::Base) { &[] } else { &[LATIN_EXTENDED_A] };
        let symbols = if matches!(self, Self::Names) { SYMBOLS } else { &[] };
        BASE.iter().chain(extra).chain(symbols).flat_map(|&(first, last)| first..=last).collect()
    }
}

/// Draws the characters a face's own font lacks.
const FALLBACK: &str = "NotoSansSymbols2-Regular.ttf";

/// Faces by font, size and fallback; `font.rs` assigns roles.
const FACES: &[(&str, &str, f32, Coverage, &str)] = &[
    ("REGULAR_11", "Inter-Regular.ttf", 11.0, Coverage::Names, "System"),
    ("SEMIBOLD_11", "Inter-SemiBold.ttf", 11.0, Coverage::Names, "System"),
    ("REGULAR_13", "Inter-Regular.ttf", 13.0, Coverage::Names, "System"),
    ("REGULAR_10", "Inter-Regular.ttf", 10.0, Coverage::Names, "System"),
    ("REGULAR_12", "Inter-Regular.ttf", 12.0, Coverage::Names, "System"),
    ("REGULAR_15", "Inter-Regular.ttf", 15.0, Coverage::Names, "System"),
    ("REGULAR_18", "Inter-Regular.ttf", 18.0, Coverage::Names, "System"),
    ("REGULAR_21", "Inter-Regular.ttf", 21.0, Coverage::Names, "System"),
    ("SEMIBOLD_13", "Inter-SemiBold.ttf", 13.0, Coverage::Names, "System"),
    ("SEMIBOLD_16", "Inter-SemiBold.ttf", 16.0, Coverage::Names, "System"),
    ("SEMIBOLD_24", "Inter-SemiBold.ttf", 24.0, Coverage::Latin, "System"),
    ("SEMIBOLD_10", "Inter-SemiBold.ttf", 10.0, Coverage::Base, "System"),
    ("SEMIBOLD_9", "Inter-SemiBold.ttf", 9.0, Coverage::Base, "Mark"),
];

/// Faces of the editor's text, keys, strip and page key.
const KEYBOARD_FACES: [&str; 3] = ["REGULAR_13", "SEMIBOLD_13", "SEMIBOLD_16"];

/// Glyph advances count sixteenths of a pixel.
const SIXTEENTHS: f32 = 16.0;
const DIGITS: std::ops::RangeInclusive<char> = '0'..='9';

/// Characters no font carries, drawn as their nearest neighbour.
const SUBSTITUTES: &[(char, char)] = &[('\u{2252}', '\u{2248}')];

fn load(file: &str, size_px: f32) -> fontdue::Font {
    println!("cargo::rerun-if-changed=fonts/{file}");
    let bytes = fs::read(format!("fonts/{file}")).unwrap();
    fontdue::Font::from_bytes(bytes, fontdue::FontSettings { scale: size_px, ..Default::default() }).unwrap()
}

/// Two pixels per byte, the first in the high half.
fn pack(bitmap: &[u8]) -> impl Iterator<Item = u8> + '_ {
    let level = |alpha: &u8| ink::level(*alpha);
    bitmap.chunks(2).map(move |pair| level(&pair[0]) << 4 | pair.get(1).map_or(0, level))
}

/// ASCII glyphs lead the table in order.
fn assert_ascii_leads(name: &str, chars: &[u32]) {
    let (first, last) = BASE[0];
    assert!(chars.iter().zip(first..=last).all(|(have, want)| *have == want), "{name} lacks ASCII at its head");
}

/// A screen value as Rust: a colour or a share.
fn literal(at: &str, value: Value) -> String {
    match value {
        Value::Colour { rgb, alpha: None } => format!("0x{rgb:06X}"),
        Value::Share(share) => share.to_string(),
        Value::Colour { alpha: Some(_), .. } => panic!("{at}: screens blend by shares, not alpha"),
    }
}

/// `Palette`, one per theme, the picture constants, and `ThemePalette`.
fn palettes() -> String {
    let table = themes::read(THEMES);
    let rows: Vec<&themes::Row> = table.on(themes::SCREEN).collect();
    let mut code = String::from("/// A colour or share of 255 for every role.\n");
    code.push_str("#[derive(Clone, Copy, PartialEq, Eq, Debug)]\npub struct Palette {\n");
    rows.iter().for_each(|row| writeln!(code, "    pub {}: u32,", row.role).unwrap());
    code.push_str("}\n\n");
    for (i, key) in table.keys.iter().enumerate() {
        writeln!(code, "pub static {}: Palette = Palette {{", key.to_uppercase()).unwrap();
        rows.iter().for_each(|row| writeln!(code, "    {}: {},", row.role, literal(&row.at, row.values[i])).unwrap());
        code.push_str("};\n\n");
    }
    for row in table.on(themes::PICTURE) {
        assert!(row.values.iter().all(|value| *value == row.values[0]), "{}: a picture's value is one", row.at);
        writeln!(code, "pub const {}: u32 = {};", row.role.to_uppercase(), literal(&row.at, row.values[0])).unwrap();
    }
    code.push_str(
        "\nimpl ThemePalette for Theme {\n    fn palette(self) -> &'static Palette {\n        match self {\n",
    );
    for key in &table.keys {
        writeln!(code, "            Theme::{} => &{},", tsv::camel(key), key.to_uppercase()).unwrap();
    }
    code.push_str("        }\n    }\n}\n");
    code
}

/// Every keyboard file, English first; a fault stops the build.
fn keyboards() -> Vec<KeyboardFile> {
    println!("cargo::rerun-if-changed={KEYBOARDS}");
    let keyboards = keyboard::read_all(Path::new(KEYBOARDS)).unwrap_or_else(|why| panic!("{why}"));
    keyboards.iter().for_each(|each| println!("cargo::rerun-if-changed={KEYBOARDS}/{}", each.file()));
    keyboards
}

/// Every keyboard's characters; one no font draws stops the build.
fn keyboard_chars(keyboards: &[KeyboardFile]) -> BTreeSet<u32> {
    let faces = FACES.iter().filter(|face| KEYBOARD_FACES.contains(&face.0));
    let fonts: Vec<(fontdue::Font, fontdue::Font)> =
        faces.map(|&(_, file, size_px, _, _)| (load(file, size_px), load(FALLBACK, size_px))).collect();
    let can_draw = |character: char| {
        let has = |font: &fontdue::Font| font.lookup_glyph_index(character) != 0;
        fonts.iter().all(|(own, fallback)| has(own) || has(fallback))
    };
    let chars = keyboard::drawn(keyboards, can_draw).unwrap_or_else(|why| panic!("{KEYBOARDS}/{why}"));
    chars.into_iter().map(u32::from).collect()
}

/// A key as Rust: what it types and its room.
fn key_def(key: keyboard_layout::LaidKey) -> String {
    let action = match key.cap {
        Cap::Char(character) => format!("Char({character:?})"),
        Cap::Shift => "KeyAction::Shift".to_string(),
    };
    format!("KeyDef {{ action: {action}, span: {}, skip: {} }}", key.span, key.skip)
}

/// One keyboard's `Letters`, its rows laid out by the rule.
fn letters_of(keyboard: &KeyboardFile) -> String {
    let file = keyboard.file();
    let rows = keyboard_layout::lay_out(&keyboard.rows, keyboard.has_case)
        .unwrap_or_else(|why| panic!("{KEYBOARDS}/{file}: {}", why.message()));
    let rows: Vec<String> = rows
        .into_iter()
        .map(|row| {
            let keys: Vec<String> = row.keys.into_iter().map(key_def).collect();
            format!("KeyRow {{ parts: {}, keys: &[{}] }}", row.parts, keys.join(", "))
        })
        .collect();
    let capitals = keyboard.capitals().into_iter();
    let capitals = capitals.map(|each| format!("Capital {{ letter: {:?}, capital: {:?} }}", each.letter, each.capital));
    let capitals: Vec<String> = capitals.collect();
    let held: Vec<String> = keyboard
        .held
        .iter()
        .map(|held| {
            let offered: Vec<String> = held.offered.iter().map(|each| format!("Char({each:?})")).collect();
            format!("HeldLetter {{ letter: {:?}, offered: &[{}] }}", held.letter, offered.join(", "))
        })
        .collect();
    format!(
        "Letters {{ code: {:?}, label: {:?}, has_case: {}, rows: [{}], capitals: &[{}], held: &[{}] }}",
        keyboard.code,
        keyboard.label,
        keyboard.has_case,
        rows.join(", "),
        capitals.join(", "),
        held.join(", ")
    )
}

/// `LETTERS`, one per keyboard file, English first.
fn letters(keyboards: &[KeyboardFile]) -> String {
    let all: Vec<String> = keyboards.iter().map(letters_of).collect();
    format!("pub static LETTERS: [Letters; {}] = [\n    {},\n];\n", all.len(), all.join(",\n    "))
}

fn main() {
    println!("cargo::rerun-if-changed=src/font/ink.rs");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(out.join("palette.rs"), palettes()).unwrap();
    println!("cargo::rerun-if-changed={CARD}");
    println!("cargo::rerun-if-changed=src/model/card/keys.rs");
    let places = card::places(CARD, &fs::read_to_string(CARD).unwrap());
    fs::write(out.join("card.rs"), card::code(&places)).unwrap();
    let keyboards = keyboards();
    fs::write(out.join("letters.rs"), letters(&keyboards)).unwrap();
    let typed = keyboard_chars(&keyboards);
    let mut code = String::new();
    for (name, file, size_px, coverage, fallback_mode) in FACES {
        let font = load(file, *size_px);
        let fallback = load(FALLBACK, *size_px);
        let lm = font.horizontal_line_metrics(*size_px).unwrap();
        let sixteenths = |ch: char| (font.metrics(ch, *size_px).advance_width * SIXTEENTHS).round() as u32;
        let own_font = |ch: char| if font.lookup_glyph_index(ch) == 0 { &fallback } else { &font };
        // Digits share the widest one's advance, so numbers hold still.
        let cell = DIGITS.map(sixteenths).max().unwrap();
        let mut data = Vec::new();
        let mut glyphs = String::new();
        let mut chars = Vec::new();
        let mut wanted = coverage.chars();
        if KEYBOARD_FACES.contains(name) {
            wanted.extend(&typed);
        }
        for character in wanted {
            let Some(ch) = char::from_u32(character) else { continue };
            let shape = SUBSTITUTES.iter().find(|&&(from, _)| from == ch).map_or(ch, |&(_, to)| to);
            let source = own_font(shape);
            if source.lookup_glyph_index(shape) == 0 {
                continue;
            }
            let (metrics, bitmap) = source.rasterize(shape, *size_px);
            let off = data.len();
            data.extend(pack(&bitmap));
            chars.push(character);
            let top = metrics.ymin + metrics.height as i32;
            let own = (metrics.advance_width * SIXTEENTHS).round() as u32;
            let (advance, inset) = if DIGITS.contains(&ch) { (cell, (cell - own) / 2) } else { (own, 0) };
            writeln!(
                glyphs,
                "Glyph {{ ch: {}, w: {}, h: {}, left: {}, top: {}, advance: {advance}, inset: {}, off: {off} }},",
                u16::try_from(character).unwrap(),
                u8::try_from(metrics.width).unwrap(),
                u8::try_from(metrics.height).unwrap(),
                i8::try_from(metrics.xmin).unwrap(),
                i8::try_from(top).unwrap(),
                u8::try_from(inset).unwrap()
            )
            .unwrap();
        }
        assert_ascii_leads(name, &chars);
        fs::write(out.join(format!("{name}.bin")), &data).unwrap();
        writeln!(
            code,
            "static {name}: Face = Face {{ size_px: {}, ascent: {}, line: {}, \
             data: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{name}.bin\")), glyphs: &[{glyphs}], \
             fallback: Fallback::{fallback_mode} }};",
            *size_px as i32,
            lm.ascent.round() as i32,
            lm.new_line_size.round() as i32
        )
        .unwrap();
    }
    fs::write(out.join("faces.rs"), code).unwrap();
}
