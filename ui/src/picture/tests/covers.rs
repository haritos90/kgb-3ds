use super::*;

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
