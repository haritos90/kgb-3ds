//! Pictures round-trip bit for bit; damage is refused, unpanicked.

use super::*;

/// A xorshift generator, so every run repeats.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, most: usize) -> usize {
        (self.next() % most.max(1) as u64) as usize
    }
}

/// A picture like a screen: flat areas, runs, and noise.
fn picture(random: &mut Random, shape: Shape) -> Vec<u16> {
    let palette: Vec<u16> = (0..6).map(|_| random.next() as u16).collect();
    let mut pixels = vec![palette[0]; shape.pixels()];
    for _ in 0..random.below(40) {
        let (x, y) = (random.below(shape.w), random.below(shape.h));
        let (w, h) = (1 + random.below(shape.w - x), 1 + random.below(shape.h - y));
        let colour = palette[random.below(palette.len())];
        let is_noise = random.below(4) == 0;
        for column in x..x + w {
            for row in y..y + h {
                pixels[column * shape.h + row] = if is_noise { random.next() as u16 } else { colour };
            }
        }
    }
    pixels
}

/// Changes a few small areas, as an app frame does.
fn changed(random: &mut Random, shape: Shape, pixels: &[u16]) -> Vec<u16> {
    let mut next = pixels.to_vec();
    for _ in 0..random.below(6) {
        let (x, y) = (random.below(shape.w), random.below(shape.h));
        let (w, h) = (1 + random.below(30.min(shape.w - x)), 1 + random.below(60.min(shape.h - y)));
        for column in x..x + w {
            for row in y..y + h {
                if random.below(3) > 0 {
                    next[column * shape.h + row] = random.next() as u16;
                }
            }
        }
    }
    next
}

/// Both screens of one answer, as a page holds them.
struct Page {
    top: Vec<u16>,
    bottom: Vec<u16>,
}

impl Page {
    fn new() -> Page {
        Page { top: vec![0; TOP.pixels()], bottom: vec![0; BOTTOM.pixels()] }
    }

    fn read(&mut self, answer: &[u8]) -> Result<Header, Damage> {
        let top = Target { shape: TOP, pixels: &mut self.top };
        decode(answer, top, Target { shape: BOTTOM, pixels: &mut self.bottom })
    }
}

/// An answer of `header` and both screens' coded spans.
fn answer(header: &Header, top: (u32, &[u8]), bottom: (u32, &[u8])) -> Vec<u8> {
    let mut out = Vec::new();
    header.write(&mut out);
    write_screen(&mut out, top.0, [top.1]);
    write_screen(&mut out, bottom.0, [bottom.1]);
    out
}

fn whole(shape: Shape, pixels: &[u16]) -> (u32, Vec<u8>) {
    let mut out = Vec::new();
    (encode_whole(shape, pixels, &mut out), out)
}

/// The changes from `old` to `new`; `old` becomes `new`.
fn delta(shape: Shape, old: &mut [u16], new: &[u16]) -> (u32, Vec<u8>) {
    let (mut columns, mut out) = (Vec::new(), Vec::new());
    compare(shape, old, new, &mut columns);
    (encode_changes(shape, old, new, &columns, &mut out), out)
}

#[test]
fn random_pictures_and_changes_round_trip_bit_for_bit() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for _ in 0..12 {
        let (mut top, mut bottom) = (picture(&mut random, TOP), picture(&mut random, BOTTOM));
        let mut page = Page::new();
        let (top_whole, bottom_whole) = (whole(TOP, &top), whole(BOTTOM, &bottom));
        let keyframe = Header { number: 1, ..Header::default() };
        page.read(&answer(&keyframe, (top_whole.0, &top_whole.1), (bottom_whole.0, &bottom_whole.1))).unwrap();
        assert!(page.top == top && page.bottom == bottom);
        let (mut top_shadow, mut bottom_shadow) = (top.clone(), bottom.clone());
        for number in 2..10 {
            (top, bottom) = (changed(&mut random, TOP, &top), changed(&mut random, BOTTOM, &bottom));
            let (top_delta, bottom_delta) =
                (delta(TOP, &mut top_shadow, &top), delta(BOTTOM, &mut bottom_shadow, &bottom));
            assert!(top_shadow == top && bottom_shadow == bottom, "the shadow takes every change");
            let header = Header { number, ..Header::default() };
            let read = page.read(&answer(&header, (top_delta.0, &top_delta.1), (bottom_delta.0, &bottom_delta.1)));
            assert_eq!(read.unwrap().number, number);
            assert!(page.top == top && page.bottom == bottom, "picture {number}");
        }
    }
}

/// One column `pixels` long, coded whole and read back.
fn column_round_trip(pixels: &[u16]) -> (Vec<u16>, usize) {
    let shape = Shape { w: 1, h: pixels.len() };
    let (spans, coded) = whole(shape, pixels);
    let mut bytes = Vec::new();
    Header::default().write(&mut bytes);
    write_screen(&mut bytes, spans, [&coded[..]]);
    write_screen(&mut bytes, 0, []);
    let mut decoded = vec![0; pixels.len()];
    let none = Target { shape: Shape { w: 1, h: 1 }, pixels: &mut [0] };
    decode(&bytes, Target { shape, pixels: &mut decoded }, none).unwrap();
    (decoded, coded.len())
}

#[test]
fn runs_and_literals_split_at_their_limits() {
    let mut random = Random(7);
    let noise: Vec<u16> = (0..256u16).map(|at| at.wrapping_mul(7919) ^ 0x5555).collect();
    let cases: [Vec<u16>; 5] = [
        vec![9; 256],
        [vec![1; 129], vec![2; 127]].concat(),
        noise.clone(),
        [vec![3; 1], noise[..128].to_vec(), vec![4; 127]].concat(),
        (0..256).map(|_| random.below(3) as u16).collect(),
    ];
    for pixels in &cases {
        assert_eq!(&column_round_trip(pixels).0, pixels);
    }
    // 256 alike: runs of 129 and 127, three bytes each.
    assert_eq!(column_round_trip(&cases[0]).1, SPAN_HEAD_BYTES + 6);
    // 256 unlike: literals of 128 twice.
    assert_eq!(column_round_trip(&noise).1, SPAN_HEAD_BYTES + 2 + 2 * 256);
}

#[test]
fn a_span_ends_after_more_unchanged_pixels_than_its_gap() {
    let shape = Shape { w: 2, h: 40 };
    let old = vec![0u16; shape.pixels()];
    let mut new = old.clone();
    // Seven alike between changes join them; eight part them.
    for row in [0, 8, 17] {
        new[40 + row] = 5;
    }
    let mut shadow = old.clone();
    let (mut columns, mut out) = (Vec::new(), Vec::new());
    compare(shape, &shadow, &new, &mut columns);
    assert_eq!(columns, [1]);
    assert_eq!(encode_changes(shape, &mut shadow, &new, &columns, &mut out), 2);
    assert_eq!(shadow, new);
    assert_eq!(out[..4], [1, 0, 0, 8], "column 1 from 0, nine pixels");
}

#[test]
fn a_picture_unlike_its_shape_is_not_coded() {
    let mut out = Vec::new();
    assert_eq!(encode_whole(Shape { w: 2, h: 300 }, &[0; 600], &mut out), 0);
    assert_eq!(encode_whole(TOP, &[0; 10], &mut out), 0);
    let mut columns = vec![3];
    compare(TOP, &[0; 10], &[1; 10], &mut columns);
    assert!(out.is_empty() && columns.is_empty());
}

#[test]
fn a_header_keeps_every_flag_and_figure() {
    let marks = Marks { withheld: Withheld { top: true, bottom: false }, is_dark: true, is_closing: true };
    let readout = Readout { draw_us: 1, compare_us: 2, encode_us: 3, top_bytes: 4, bottom_bytes: 70_000 };
    let header = Header {
        flags: Flags { marks, is_keyframe: true, is_slowed: true },
        slide: Slide::Right,
        watchers: 2,
        number: 0xDEAD_BEEF,
        console_only: ConsoleOnly::ButtonTest,
        readout: Some(readout),
    };
    let bytes = answer(&header, (0, &[]), (0, &[]));
    assert_eq!(bytes.len(), header.size() + 2 * SCREEN_HEAD_BYTES);
    assert_eq!(&bytes[..HEADER_BYTES], &[VERSION, 0b111_1011, 2, 2, 0xEF, 0xBE, 0xAD, 0xDE, 3]);
    assert_eq!(Page::new().read(&bytes), Ok(header));
}

#[test]
fn every_console_only_reason_has_its_own_byte_and_word() {
    let reasons =
        [ConsoleOnly::None, ConsoleOnly::NandKeys, ConsoleOnly::Typing, ConsoleOnly::ButtonTest, ConsoleOnly::Scanning];
    for (byte, reason) in reasons.into_iter().enumerate() {
        assert_eq!(ConsoleOnly::of(byte as u8), Some(reason), "{}", reason.word());
        let header = Header { console_only: reason, ..Header::default() };
        let bytes = answer(&header, (0, &[]), (0, &[]));
        assert_eq!(bytes[HEADER_BYTES - 1], byte as u8, "{}", reason.word());
        assert_eq!(Page::new().read(&bytes), Ok(header));
    }
    assert_eq!(ConsoleOnly::of(reasons.len() as u8), None);
    assert_eq!(ConsoleOnly::Scanning.word(), "scanning");
}

/// A real answer: a keyframe of random screens.
fn sample_answer(random: &mut Random) -> Vec<u8> {
    let (top, bottom) = (whole(TOP, &picture(random, TOP)), whole(BOTTOM, &picture(random, BOTTOM)));
    answer(&Header { number: 3, ..Header::default() }, (top.0, &top.1), (bottom.0, &bottom.1))
}

#[test]
fn a_cut_or_padded_answer_is_refused_and_changes_nothing() {
    let mut random = Random(11);
    let bytes = sample_answer(&mut random);
    let mut page = Page::new();
    for end in (0..bytes.len()).step_by(37).chain([bytes.len() - 1]) {
        assert!(page.read(&bytes[..end]).is_err(), "cut at {end}");
    }
    assert!(page.top.iter().chain(&page.bottom).all(|pixel| *pixel == 0), "a refusal writes nothing");
    assert_eq!(page.read(&[bytes.as_slice(), &[0]].concat()), Err(Damage::Trailing));
    let mut other = bytes.clone();
    other[0] = VERSION + 1;
    assert_eq!(page.read(&other), Err(Damage::Header));
}

#[test]
fn random_damage_never_panics() {
    let mut random = Random(0xC0FF_EE00_1234_5678);
    let bytes = sample_answer(&mut random);
    let (mut refused, mut page) = (0, Page::new());
    for _ in 0..400 {
        let mut damaged = bytes.clone();
        match random.below(3) {
            0 => (0..=random.below(4)).for_each(|_| {
                let at = random.below(damaged.len());
                damaged[at] = random.next() as u8;
            }),
            1 => damaged.truncate(random.below(damaged.len())),
            _ => {
                let at = random.below(damaged.len());
                damaged.insert(at, random.next() as u8);
            }
        }
        refused += usize::from(page.read(&damaged).is_err());
    }
    assert!(refused > 250, "most damage is seen: {refused}");
    let garbage: Vec<u8> = (0..5000).map(|_| random.next() as u8).collect();
    assert!(page.read(&garbage).is_err());
}
