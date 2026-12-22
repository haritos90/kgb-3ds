use super::*;

const RED: u32 = 0xFF0000;
const BLUE: u32 = 0x0000FF;
const BLACK: u32 = 0;

/// A PNG: left half red, right half blue.
fn halves(width: u32, height: u32, color: png::ColorType) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(color);
    let alpha = color == png::ColorType::Rgba;
    let pixel = |x: u32| {
        let rgb = if x < width / 2 { [255, 0, 0] } else { [0, 0, 255] };
        rgb.into_iter().chain(alpha.then_some(255))
    };
    let data: Vec<u8> = (0..height).flat_map(|_| (0..width).flat_map(pixel)).collect();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    file
}

#[test]
fn decodes_png_and_fits_it_without_enlarging() {
    let picture = decode(&halves(800, 240, png::ColorType::Rgba), BLACK).unwrap();
    assert_eq!((picture.width, picture.height), (800, 240));
    // Twice too wide: halved, with bars above and below.
    let area = picture.fit(400, 240, BLACK);
    let at = |area: &[u16], x: usize, y: usize| area[y * 400 + x];
    assert_eq!((at(&area, 10, 100), at(&area, 390, 100)), (pack(RED), pack(BLUE)));
    assert_eq!((at(&area, 10, 59), at(&area, 10, 60), at(&area, 10, 180)), (0, pack(RED), 0));
    let small = decode(&halves(4, 2, png::ColorType::Rgb), BLACK).unwrap().fit(400, 240, BLACK);
    assert_eq!((at(&small, 198, 119), at(&small, 201, 120), at(&small, 197, 119)), (pack(RED), pack(BLUE), 0));
}

#[test]
fn decodes_bmp_bottom_up_and_top_down() {
    let file = |height: i32| {
        let mut bytes = b"BM".to_vec();
        bytes.extend([0; 8]);
        bytes.extend(54u32.to_le_bytes());
        bytes.extend(40u32.to_le_bytes());
        bytes.extend(1i32.to_le_bytes());
        bytes.extend(height.to_le_bytes());
        bytes.extend([1, 0, 24, 0]);
        bytes.extend([0; 24]);
        // Blue, green, red, then a pad byte per row.
        bytes.extend([0, 0, 255, 0, 255, 0, 0, 0]);
        bytes
    };
    let colors = |height| decode(&file(height), BLACK).unwrap().pixels;
    assert_eq!(colors(2), [pack(BLUE), pack(RED)]);
    assert_eq!(colors(-2), [pack(RED), pack(BLUE)]);
}

#[test]
fn refuses_what_it_cannot_show() {
    assert_eq!(decode(b"plain text", BLACK), Err(PictureError::Unsupported));
    assert_eq!(decode(&halves(1100, 1000, png::ColorType::Rgb), BLACK), Err(PictureError::TooLarge));
    let cut = &halves(64, 64, png::ColorType::Rgb)[..60];
    assert_eq!(decode(cut, BLACK), Err(PictureError::Damaged));
    assert_eq!(decode(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0], BLACK), Err(PictureError::Damaged));
    assert_eq!(decode(b"GIF89a", BLACK), Err(PictureError::Damaged));
}

/// A top-down one-row BMP with channel masks.
fn masked(depth: u16, masks: [u32; 3], pixels: &[u32]) -> Vec<u8> {
    let bytes = usize::from(depth / 8);
    let (width, data_at) = (pixels.len() as u32, 66u32);
    let stride = (width * u32::from(depth / 8)).div_ceil(4) * 4;
    let mut file = b"BM".to_vec();
    for word in [data_at + stride, 0, data_at, 40, width] {
        file.extend(word.to_le_bytes());
    }
    file.extend((-1i32).to_le_bytes());
    file.extend(1u16.to_le_bytes());
    file.extend(depth.to_le_bytes());
    for word in [3u32, stride, 0, 0, 0, 0].into_iter().chain(masks) {
        file.extend(word.to_le_bytes());
    }
    let mut row: Vec<u8> = pixels.iter().flat_map(|pixel| pixel.to_le_bytes()[..bytes].to_vec()).collect();
    row.resize(stride as usize, 0);
    file.extend(row);
    file
}

#[test]
fn a_masked_16_bit_bmp_decodes() {
    // As open_agb_firm saves.
    let picture = decode(&masked(16, [0xF800, 0x07C0, 0x003E], &[0xF800, 0x003E, 0x07C0]), BLACK).unwrap();
    assert_eq!((picture.width, picture.height), (3, 1));
    assert_eq!(picture.pixels, [pack(RED), pack(BLUE), pack(0x00FF00)]);
}

#[test]
fn a_masked_32_bit_bmp_takes_its_masks() {
    let rgba = [0xFF00_0000, 0x00FF_0000, 0x0000_FF00];
    let picture = decode(&masked(32, rgba, &[0xFF00_00FF, 0x0000_FFFF, 0x0080_40FF]), BLACK).unwrap();
    assert_eq!(picture.pixels, [pack(RED), pack(BLUE), pack(0x008040)]);
    let plain = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF];
    assert_eq!(decode(&masked(32, plain, &[0x00FF_0000, 0x0000_00FF]), BLACK).unwrap().pixels, [pack(RED), pack(BLUE)]);
}

#[test]
fn a_gif_frame_shows_its_palette_over_the_background() {
    let mut file = Vec::new();
    let palette = [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
    let mut encoder = gif::Encoder::new(&mut file, 3, 2, &palette).unwrap();
    let mut frame = gif::Frame { left: 1, width: 2, height: 2, transparent: Some(3), ..gif::Frame::default() };
    frame.buffer = vec![0, 3, 2, 1].into();
    encoder.write_frame(&frame).unwrap();
    drop(encoder);
    let gray = 0x404040;
    let picture = decode(&file, gray).unwrap();
    let (bg, green) = (pack(gray), pack(0x00FF00));
    assert_eq!(picture.pixels, [bg, pack(RED), bg, bg, pack(BLUE), green]);
}

#[test]
fn a_gif_frame_larger_than_any_picture_is_refused_before_its_pixels() {
    let mut file = b"GIF89a\x01\0\x01\0\x80\0\0".to_vec();
    file.extend([0, 0, 0, 255, 255, 255]);
    file.extend(b",\0\0\0\0");
    // A frame of 1500 by 1500, a one-pixel screen.
    file.extend([1500u16.to_le_bytes(), 1500u16.to_le_bytes()].concat());
    file.extend([0, 2, 0]);
    assert_eq!(decode(&file, BLACK), Err(PictureError::TooLarge));
    assert_eq!(decode_cover(&file, 76, BLACK), Err(PictureError::TooLarge));
}

/// A red one-pixel PNG, its profile `size` bytes.
fn profiled(size: usize) -> Vec<u8> {
    let mut file = Vec::new();
    let mut info = png::Info::with_size(1, 1);
    info.color_type = png::ColorType::Rgb;
    info.icc_profile = Some(vec![0; size].into());
    let mut writer = png::Encoder::with_info(&mut file, info).unwrap().write_header().unwrap();
    writer.write_image_data(&[255, 0, 0]).unwrap();
    writer.finish().unwrap();
    file
}

#[test]
fn a_png_shows_without_its_packed_colour_profile() {
    let file = profiled(1 << 20);
    assert!(file.len() < 1 << 13, "{} bytes", file.len());
    assert_eq!(decode(&file, BLACK).unwrap().pixels, [pack(RED)]);
    assert!(new_png(&file).read_info().unwrap().info().icc_profile.is_none(), "the profile was unpacked");
}

#[test]
fn a_png_row_wider_than_any_picture_is_refused_by_the_decoder() {
    let wide = halves(MAX_PIXELS as u32 * 2, 1, png::ColorType::Rgb);
    assert!(matches!(new_png(&wide).read_info(), Err(png::DecodingError::LimitsExceeded)));
    assert_eq!(decode(&wide, BLACK), Err(PictureError::TooLarge));
}

const ROOM: (usize, usize) = (400, 240);

fn at(area: &[u16], x: usize, y: usize) -> u16 {
    area[y * ROOM.0 + x]
}

#[test]
fn fill_enlarges_a_small_picture_to_the_screen_height() {
    // A GBA screen: 240 by 160 becomes 360 by 240.
    let picture = decode(&halves(240, 160, png::ColorType::Rgb), BLACK).unwrap();
    let area = picture.fill(ROOM.0, ROOM.1, BLACK);
    assert_eq!((at(&area, 19, 120), at(&area, 20, 120), at(&area, 20, 0)), (0, pack(RED), pack(RED)));
    assert_eq!((at(&area, 379, 239), at(&area, 380, 239)), (pack(BLUE), 0));
    // Real size leaves it small, centred.
    let real = picture.scaled(ROOM.0, ROOM.1, Scale::Real, BLACK);
    assert_eq!(
        (at(&real, 79, 120), at(&real, 80, 120), at(&real, 80, 39), at(&real, 80, 40)),
        (0, pack(RED), 0, pack(RED))
    );
    assert_eq!(picture.scaled(ROOM.0, ROOM.1, Scale::Fill, BLACK), area);
}

#[test]
fn fill_smooths_between_pixels() {
    let picture = decode(&halves(4, 2, png::ColorType::Rgb), BLACK).unwrap();
    // Twice as wide: 400 by 200, with bars.
    let area = picture.fill(ROOM.0, ROOM.1, BLACK);
    assert_eq!(
        (at(&area, 0, 19), at(&area, 0, 20), at(&area, 399, 219), at(&area, 0, 220)),
        (0, pack(RED), pack(BLUE), 0)
    );
    let (red, _, blue) = unpack(at(&area, 200, 120));
    assert!((100..156).contains(&red) && (100..156).contains(&blue), "a blend, not a step: {red} {blue}");
    let row: Vec<u32> = (0..ROOM.0).map(|x| unpack(at(&area, x, 120)).0).collect();
    assert!(row.windows(2).all(|pair| pair[0] >= pair[1]), "red fades left to right");
}

#[test]
fn fill_keeps_pictures_that_already_reach_an_edge() {
    for (width, height) in [(800, 240), (400, 100), (300, 240), (1000, 900)] {
        let picture = decode(&halves(width, height, png::ColorType::Rgb), BLACK).unwrap();
        let fitted = picture.fit(ROOM.0, ROOM.1, BLACK);
        assert_eq!(picture.fill(ROOM.0, ROOM.1, BLACK), fitted, "{width} by {height}");
        assert!(!can_fill(width as usize, height as usize, ROOM.0, ROOM.1));
    }
    assert!(can_fill(399, 239, ROOM.0, ROOM.1) && can_fill(1, 1, ROOM.0, ROOM.1));
    assert_eq!(
        (Scale::default(), Scale::Real.toggled(), Scale::Fill.toggled()),
        (Scale::Real, Scale::Fill, Scale::Real)
    );
}

#[test]
fn both_screens_stack_with_the_narrower_centred() {
    let (mut top, mut bottom) = (Canvas::new(4, 2), Canvas::new(2, 1));
    top.clear(RED);
    top.rect(0, 1, 1, 1, BLUE);
    bottom.clear(BLUE);
    let picture = Picture::from_screens(&top, &bottom, BLACK).unwrap();
    assert_eq!((picture.width, picture.height), (4, 3));
    let (red, blue) = (pack(RED), pack(BLUE));
    assert_eq!(picture.pixels, [red, red, red, red, blue, red, red, red, 0, blue, blue, 0]);
    assert_eq!(picture.rows().count(), 3);
}

#[test]
fn screens_no_block_can_hold_make_no_picture() {
    let mut top = Canvas::new(4, 2);
    (top.w, top.h) = (i32::MAX, i32::MAX);
    let refused = Picture::from_screens(&top, &Canvas::new(2, 0), BLACK).unwrap_err();
    assert_eq!(refused.kind(), std::io::ErrorKind::OutOfMemory);
}

/// MSB-first bits, `(value, count)` each, closed with ones.
fn packed(parts: &[(u32, u32)]) -> Vec<u8> {
    let mut bits: Vec<bool> =
        parts.iter().flat_map(|&(value, count)| (0..count).rev().map(move |i| value >> i & 1 == 1)).collect();
    bits.resize(bits.len().next_multiple_of(8), true);
    bits.chunks(8).map(|byte| byte.iter().fold(0, |all, bit| all << 1 | u8::from(*bit))).collect()
}

/// A JPEG segment: its marker, then its length and body.
fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
    let length = u16::try_from(body.len() + 2).unwrap().to_be_bytes();
    [&[0xFF, marker], length.as_slice(), body].concat()
}

/// A baseline JPEG of one gray block, 24 or 232.
fn block(level: u8, extra: &[Vec<u8>]) -> Vec<u8> {
    let table = |class: u8, symbols: &[u8], counts: &[u8]| {
        let counts = counts.iter().copied().chain(std::iter::repeat(0)).take(16);
        segment(0xC4, &[class].into_iter().chain(counts).chain(symbols.iter().copied()).collect::<Vec<u8>>())
    };
    let steps = [vec![0; 1], vec![8; 64]].concat();
    let frame = [8, 0, 8, 0, 8, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0];
    // Luma codes 0 and 10 mean no bits and seven.
    let difference = u32::from(level.wrapping_sub(128)) & 0x7F;
    let scan = packed(&[(0b10, 2), (difference, 7), (0, 1), (0, 2), (0, 2)]);
    [
        vec![0xFF, 0xD8],
        extra.concat(),
        segment(0xDB, &steps),
        segment(0xC0, &frame),
        table(0x00, &[0, 7], &[1, 1]),
        table(0x10, &[0], &[1]),
        segment(0xDA, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]),
        scan,
        vec![0xFF, 0xD9],
    ]
    .concat()
}

/// A camera's file: a JPEG, its index, a second JPEG.
fn mpo(first: u8, second: u8) -> Vec<u8> {
    let exif = segment(0xE1, b"Exif\0\0MM\0*\0\0\0\x08\0\0\0\0\0\0");
    let index = segment(0xE2, b"MPF\0MM\0*\0\0\0\x08\0\0\0\0\0\0");
    [block(first, &[exif, index]), block(second, &[])].concat()
}

fn red_of(picture: &Picture) -> u32 {
    unpack(picture.pixels[0]).0
}

#[test]
fn a_jpeg_block_decodes_to_its_gray() {
    let picture = decode(&block(232, &[]), BLACK).unwrap();
    assert_eq!((picture.width, picture.height, picture.pixels.len()), (8, 8, 64));
    assert!(red_of(&picture) > 220, "{}", red_of(&picture));
    assert!(red_of(&decode(&block(24, &[]), BLACK).unwrap()) < 40);
}

#[test]
fn an_mpo_shows_its_first_picture_alone() {
    let file = mpo(232, 24);
    let picture = decode(&file, BLACK).unwrap();
    assert_eq!((picture.width, picture.height), (8, 8));
    assert!(red_of(&picture) > 220, "the second picture was shown");
    // The same file the other way round.
    assert!(red_of(&decode(&mpo(24, 232), BLACK).unwrap()) < 40);
}

#[test]
fn a_cut_mpo_shows_what_whole_picture_it_holds() {
    let file = mpo(232, 24);
    let first = file.len() - block(24, &[]).len();
    // Cut inside the second picture: the first is whole.
    let inside = decode(&file[..file.len() - 9], BLACK).unwrap();
    assert!(red_of(&inside) > 220);
    // Cut inside the first picture, or to its marker alone.
    for cut in [first - 12, 40, 4] {
        assert_eq!(decode(&file[..cut], BLACK), Err(PictureError::Damaged), "cut at {cut}");
    }
}

#[test]
fn a_decoded_picture_holds_two_bytes_a_pixel_and_no_spare_room() {
    let bmp = masked(16, [0xF800, 0x07C0, 0x003E], &[0xF800; 37]);
    let gif = {
        let mut file = Vec::new();
        let mut encoder = gif::Encoder::new(&mut file, 5, 3, &[0, 0, 0, 255, 255, 255]).unwrap();
        encoder
            .write_frame(&gif::Frame { width: 5, height: 3, buffer: vec![1; 15].into(), ..Default::default() })
            .unwrap();
        drop(encoder);
        file
    };
    let files = [halves(37, 11, png::ColorType::Rgb), halves(3, 3, png::ColorType::Rgba), block(100, &[]), bmp, gif];
    for file in files {
        let picture = decode(&file, BLACK).unwrap();
        assert_eq!(picture.held_bytes(), picture.width * picture.height * 2, "{}x{}", picture.width, picture.height);
    }
}

#[test]
fn decode_cover_streams_large_png_preserves_aspect_and_scales_jpeg() {
    // 1400x1400 exceeds MAX_PIXELS yet streams cleanly into 76x76.
    let large = halves(1400, 1400, png::ColorType::Rgb);
    let cover = decode_cover(&large, 76, BLACK).unwrap();
    assert_eq!((cover.width, cover.height), (76, 76));
    assert_eq!(cover.pixels()[10 * 76 + 5], pack(RED));
    assert_eq!(cover.pixels()[10 * 76 + 70], pack(BLUE));

    // Non-square covers keep aspect ratio without letterbox padding.
    let wide = decode_cover(&halves(160, 80, png::ColorType::Rgb), 76, BLACK).unwrap();
    assert_eq!((wide.width, wide.height), (76, 38));
    let tall = decode_cover(&halves(80, 160, png::ColorType::Rgb), 76, BLACK).unwrap();
    assert_eq!((tall.width, tall.height), (38, 76));

    // Small JPEG cover scales smoothly up to 76x76.
    let small_jpg = decode_cover(&block(232, &[]), 76, BLACK).unwrap();
    assert_eq!((small_jpg.width, small_jpg.height), (76, 76));
    assert!(red_of(&small_jpg) > 220);

    // Dimensions over COVER_MAX_DIM and corrupt data are rejected cleanly.
    let too_wide = halves((COVER_MAX_DIM + 4) as u32, 4, png::ColorType::Rgb);
    assert_eq!(decode_cover(&too_wide, 76, BLACK), Err(PictureError::TooLarge));
    assert_eq!(decode_cover(b"not-an-image", 76, BLACK), Err(PictureError::Unsupported));
    assert_eq!(decode_cover(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0], 76, BLACK), Err(PictureError::Damaged));
}

/// Uniform gray JPEG with arbitrary dimensions and SOF marker.
fn uniform_jpeg(sof_marker: u8, width: u16, height: u16, level: u8) -> Vec<u8> {
    let table = |class: u8, symbols: &[u8], counts: &[u8]| {
        let counts = counts.iter().copied().chain(std::iter::repeat(0)).take(16);
        segment(0xC4, &[class].into_iter().chain(counts).chain(symbols.iter().copied()).collect::<Vec<u8>>())
    };
    let steps = [vec![0; 1], vec![8; 64]].concat();
    let [high_hi, high_lo] = height.to_be_bytes();
    let [wide_hi, wide_lo] = width.to_be_bytes();
    let frame = [8, high_hi, high_lo, wide_hi, wide_lo, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0];
    let diff = u16::from(level.wrapping_sub(128)) & 0x7F;
    let mcus = usize::from(width.div_ceil(8)) * usize::from(height.div_ceil(8));
    let total_bits = 14 + 6 * (mcus - 1);
    let mut scan = vec![0u8; total_bits.div_ceil(8)];
    let head = (0b10u16 << 14) | (diff << 7);
    scan[0] = (head >> 8) as u8;
    scan[1] = (head & 0xFF) as u8;
    let rem = total_bits % 8;
    if rem != 0 {
        *scan.last_mut().unwrap() |= (1u8 << (8 - rem)) - 1;
    }
    [
        vec![0xFF, 0xD8],
        segment(0xDB, &steps),
        segment(sof_marker, &frame),
        table(0x00, &[0, 7], &[1, 1]),
        table(0x10, &[0], &[1]),
        segment(0xDA, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]),
        scan,
        vec![0xFF, 0xD9],
    ]
    .concat()
}

/// Builds an Adam7 interlaced RGB PNG: left red, right blue.
fn interlaced_halves(width: usize, height: usize) -> Vec<u8> {
    const PASSES: [(usize, usize, usize, usize); 7] =
        [(0, 8, 0, 8), (4, 8, 0, 8), (0, 4, 4, 8), (2, 4, 0, 4), (0, 2, 2, 4), (1, 2, 0, 2), (0, 1, 1, 2)];
    let mut raw = Vec::new();
    for (x0, dx, y0, dy) in PASSES {
        for _ in (y0..height).step_by(dy) {
            if x0 >= width {
                break;
            }
            raw.push(0);
            for x in (x0..width).step_by(dx) {
                raw.extend(if x < width / 2 { [255, 0, 0] } else { [0, 0, 255] });
            }
        }
    }
    let mut zlib = vec![0x78, 0x01, 0x01];
    let len = u16::try_from(raw.len()).unwrap();
    zlib.extend(len.to_le_bytes());
    zlib.extend((!len).to_le_bytes());
    zlib.extend(&raw);
    let (mut sum1, mut sum2) = (1u32, 0u32);
    for &byte in &raw {
        sum1 = (sum1 + u32::from(byte)) % 65521;
        sum2 = (sum2 + sum1) % 65521;
    }
    zlib.extend(((sum2 << 16) | sum1).to_be_bytes());
    let chunk = |kind: &[u8; 4], data: &[u8]| -> Vec<u8> {
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in kind.iter().chain(data) {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        out.extend(kind);
        out.extend(data);
        out.extend((!crc).to_be_bytes());
        out
    };
    let mut ihdr = Vec::new();
    ihdr.extend((width as u32).to_be_bytes());
    ihdr.extend((height as u32).to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 1]);
    [b"\x89PNG\r\n\x1a\n".as_slice(), &chunk(b"IHDR", &ihdr), &chunk(b"IDAT", &zlib), &chunk(b"IEND", &[])].concat()
}

#[test]
fn decode_cover_enforces_jpeg_pixel_caps_and_downsamples() {
    // Baseline 2200x2200 exceeds COVER_MAX_PIXELS.
    let huge_base = uniform_jpeg(0xC0, 2200, 2200, 232);
    assert_eq!(decode_cover(&huge_base, 76, BLACK), Err(PictureError::TooLarge));

    // Progressive 1700x1700 exceeds COVER_PROG_MAX_PIXELS; baseline 1700x1700 fits.
    let big_prog = uniform_jpeg(0xC2, 1700, 1700, 232);
    assert_eq!(decode_cover(&big_prog, 76, BLACK), Err(PictureError::TooLarge));
    let big_base = uniform_jpeg(0xC0, 1700, 1700, 232);
    let decoded_big = decode_cover(&big_base, 76, BLACK).unwrap();
    assert_eq!((decoded_big.width, decoded_big.height), (76, 76));
    assert!(red_of(&decoded_big) > 220);

    // JPEG larger than 76px exercises box_downsample_raw with aspect preservation.
    let wide_jpg = uniform_jpeg(0xC0, 160, 120, 232);
    let down = decode_cover(&wide_jpg, 76, BLACK).unwrap();
    assert_eq!((down.width, down.height), (76, 57));
    assert!(red_of(&down) > 220);
}

#[test]
fn a_cover_whose_blocks_are_all_held_has_the_lower_cap() {
    let start = [0xFF, 0xD8];
    // The decoder passes over what a restart marker's length covers.
    let hidden = [&start[..], &[0xFF, 0xD0, 0, 4, 0xFF, 0xC0], &uniform_jpeg(0xC2, 1700, 1700, 232)[2..]].concat();
    assert_eq!(decode_cover(&hidden, 76, BLACK), Err(PictureError::TooLarge));

    // One component a scan: every block waits.
    let whole = segment(0xDA, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]);
    let in_scans = |side: u16| {
        let file = uniform_jpeg(0xC0, side, side, 232);
        let at = file.windows(whole.len()).position(|part| part == whole).unwrap();
        [&file[..at], &segment(0xDA, &[1, 1, 0, 0, 63, 0]), &file[at + whole.len()..]].concat()
    };
    assert_eq!(decode_cover(&in_scans(1700), 76, BLACK), Err(PictureError::TooLarge));
    assert!(decode_cover(&in_scans(80), 76, BLACK).is_ok());
}

#[test]
fn decode_cover_handles_interlaced_png_alpha_and_short_buffer() {
    // Interlaced PNG downsamples cleanly through box_downsample_raw.
    let interlaced = interlaced_halves(80, 80);
    let cover = decode_cover(&interlaced, 76, BLACK).unwrap();
    assert_eq!((cover.width, cover.height), (76, 76));
    assert_eq!(cover.pixels()[10 * 76 + 5], pack(RED));
    assert_eq!(cover.pixels()[10 * 76 + 70], pack(BLUE));

    // Transparent RGBA PNG blends over a non-black background.
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, 160, 160);
    encoder.set_color(png::ColorType::Rgba);
    let data: Vec<u8> =
        (0..160 * 160).flat_map(|idx| if idx % 160 < 80 { [255, 0, 0, 128] } else { [0, 0, 0, 0] }).collect();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    let green = 0x00FF00;
    let blended = decode_cover(&file, 76, green).unwrap();
    assert_eq!((blended.width, blended.height), (76, 76));
    assert_eq!(blended.pixels()[10 * 76 + 70], pack(green));
    let (red, mid_green, _) = unpack(blended.pixels()[10 * 76 + 5]);
    assert!((100..156).contains(&red) && (100..156).contains(&mid_green), "blend: {red} {mid_green}");

    // Short raw buffer returns Damaged instead of panicking.
    let short = cover::box_downsample_raw(&[0u8; 10], (80, 80), (76, 76), Layout::Rgb, BLACK);
    assert_eq!(short, Err(PictureError::Damaged));
}
