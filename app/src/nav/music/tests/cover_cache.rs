use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use server::card::dirs;
use server::config::Theme;
use server::lock::LockExt;
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use server::time::Formats;
use ui::model::{Key, Tab, Top, Touch};
use ui::palette::{MATTE, ThemePalette};

use super::top;
use crate::tests::{Bench, answered, card, settled, wav};
use crate::whole::FsExt;

/// Minimal valid 8x8 baseline JPEG with uniform gray level.
fn tiny_jpeg(level: u8) -> Vec<u8> {
    let segment = |marker: u8, body: &[u8]| -> Vec<u8> {
        let len = (body.len() as u16 + 2).to_be_bytes();
        [&[0xFF, marker], len.as_slice(), body].concat()
    };
    let table = |class: u8, symbols: &[u8], counts: &[u8]| {
        let counts = counts.iter().copied().chain(std::iter::repeat(0)).take(16);
        segment(0xC4, &[class].into_iter().chain(counts).chain(symbols.iter().copied()).collect::<Vec<u8>>())
    };
    let diff = u32::from(level.wrapping_sub(128)) & 0x7F;
    let parts = [(0b10u32, 2u32), (diff, 7), (0, 1), (0, 2), (0, 2)];
    let mut bits: Vec<bool> =
        parts.iter().flat_map(|&(value, count)| (0..count).rev().map(move |i| value >> i & 1 == 1)).collect();
    bits.resize(bits.len().next_multiple_of(8), true);
    let scan: Vec<u8> =
        bits.chunks(8).map(|chunk| chunk.iter().fold(0, |acc, bit| (acc << 1) | u8::from(*bit))).collect();
    let steps = [vec![0u8; 1], vec![8u8; 64]].concat();
    let frame = [8, 0, 8, 0, 8, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0];
    [
        vec![0xFF, 0xD8],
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

struct CountingSd {
    inner: Arc<dyn Fs>,
    stats: AtomicUsize,
    lists: AtomicUsize,
    cover_opens: AtomicUsize,
}

impl CountingSd {
    fn new(name: &str) -> Arc<CountingSd> {
        Arc::new(CountingSd {
            inner: card(name),
            stats: AtomicUsize::new(0),
            lists: AtomicUsize::new(0),
            cover_opens: AtomicUsize::new(0),
        })
    }

    fn reset(&self) {
        self.stats.store(0, Ordering::Relaxed);
        self.lists.store(0, Ordering::Relaxed);
        self.cover_opens.store(0, Ordering::Relaxed);
    }

    fn counts(&self) -> (usize, usize, usize) {
        (
            self.stats.load(Ordering::Relaxed),
            self.lists.load(Ordering::Relaxed),
            self.cover_opens.load(Ordering::Relaxed),
        )
    }
}

impl Fs for CountingSd {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        if server::paths::is_same(path, "/music") || server::paths::is_inside("/music", path) {
            self.stats.fetch_add(1, Ordering::Relaxed);
        }
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        if server::paths::is_same(path, "/music") || server::paths::is_inside("/music", path) {
            self.lists.fetch_add(1, Ordering::Relaxed);
        }
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        let is_image = std::path::Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("png"));
        if is_image {
            self.cover_opens.fetch_add(1, Ordering::Relaxed);
        }
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

fn setup_bench(sd: Arc<CountingSd>) -> Bench {
    sd.inner.mkdirs(dirs::APP).unwrap();
    answered().save(sd.inner.as_ref(), Formats::default()).unwrap();
    sd.inner.mkdirs("/3ds").unwrap();
    sd.inner.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    sd.inner.mkdirs("/music/Deep/Sub").unwrap();
    sd.inner.write_all("/music/Deep/Sub/01.wav", &wav()).unwrap();
    sd.inner.write_all("/music/Deep/Sub/02.wav", &wav()).unwrap();
    sd.inner.write_all("/music/Deep/Sub/03.wav", &wav()).unwrap();
    let mut bench = Bench::on(sd);
    bench.tap(Touch::Tab(Tab::Home));
    bench.nav.music.covers.set_audio_active(Some(Arc::new(AtomicBool::new(false))));
    for _ in 0..3 {
        bench.nav.tick(&bench.app, true);
    }
    bench.tap(Touch::Tab(Tab::Music));
    bench
}

#[test]
fn cover_loader_caches_negative_folders_invalidates_path_and_reuses_shared_art() {
    let sd = CountingSd::new("cover-loader-counting");
    let mut bench = setup_bench(sd.clone());

    // Enter /music/Deep/Sub and play track 1.
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);

    sd.reset();
    let Top::Playing(first) = top(&mut bench) else { panic!("not Playing") };
    assert!(first.cover.is_none());
    assert_eq!(sd.counts(), (0, 3, 0), "3 ancestor dirs listed once each, 0 stats");
    assert_eq!(bench.nav.music.covers.folder_cache_len(), 1);

    // Later tracks in same coverless folder do zero probes.
    bench.press(Key::Down);
    settled(&bench.app);
    sd.reset();
    let Top::Playing(second) = top(&mut bench) else { panic!("not Playing") };
    assert!(second.cover.is_none());
    assert_eq!(sd.counts(), (0, 0, 0), "negative folder cache avoids all syscalls");

    bench.press(Key::Down);
    settled(&bench.app);
    sd.reset();
    let Top::Playing(third) = top(&mut bench) else { panic!("not Playing") };
    assert!(third.cover.is_none());
    assert_eq!(sd.counts(), (0, 0, 0), "third track also does zero folder probes");

    // Adding folder.jpg and invalidating path picks up cover immediately.
    sd.inner.write_all("/music/Deep/Sub/folder.jpg", &tiny_jpeg(200)).unwrap();
    bench.nav.music.covers.invalidate_path("/music/Deep/Sub/folder.jpg", "/music");
    sd.reset();
    let Top::Playing(with_art) = top(&mut bench) else { panic!("not Playing") };
    let art_a = with_art.cover.expect("newly added folder.jpg picked up");
    assert_eq!(sd.counts(), (0, 1, 1), "1 list and 1 JPEG read");

    // Sibling track reuses decoded Arc with zero probes.
    bench.press(Key::Up);
    settled(&bench.app);
    sd.reset();
    let Top::Playing(reused) = top(&mut bench) else { panic!("not Playing") };
    let art_b = reused.cover.expect("shared folder cover reused");
    assert!(Arc::ptr_eq(&art_a, &art_b), "exact Arc reused across album tracks");
    assert_eq!(sd.counts(), (0, 0, 0), "0 lists, 0 stats, 0 JPEG opens on track switch");

    bench.app.music.quit();
}

fn wait_for_cover(bench: &mut Bench) -> ui::model::Playing {
    let limit = Instant::now() + Duration::from_secs(2);
    loop {
        if let Top::Playing(playing) = top(bench)
            && playing.cover.is_some()
        {
            return playing;
        }
        assert!(Instant::now() < limit, "cover never arrived after wait");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn cancelled_prime_wait_does_not_poison_track_cache_on_return() {
    let sd = CountingSd::new("cover-cancel-no-poison");
    sd.inner.mkdirs("/music/Deep/Sub").unwrap();
    sd.inner.write_all("/music/Deep/Sub/folder.jpg", &tiny_jpeg(210)).unwrap();
    let mut bench = setup_bench(sd);
    bench.nav.music.covers.set_audio_active(Some(Arc::new(AtomicBool::new(true))));

    // Enter /music/Deep/Sub, then enable async lanes before playback.
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    bench.press(Key::A);
    settled(&bench.app);
    let Top::Playing(first) = top(&mut bench) else { panic!("not Playing") };
    assert!(first.cover.is_none(), "async cover load still in prime wait");

    // Leave Playing (B) then return (A) within COVER_PRIME_WAIT.
    bench.press(Key::B);
    bench.screens();
    bench.press(Key::A);
    let playing = wait_for_cover(&mut bench);
    assert!(playing.cover.is_some(), "returning track must not be poisoned with None");

    // Rapid Next then Prev keeps track 2 unpoisoned.
    bench.nav.music.covers.clear();
    bench.press(Key::Down);
    settled(&bench.app);
    let Top::Playing(t2_loading) = top(&mut bench) else { panic!("not Playing") };
    assert!(t2_loading.cover.is_none());
    bench.press(Key::Down);
    settled(&bench.app);
    bench.screens();
    bench.press(Key::Up);
    settled(&bench.app);
    let back = wait_for_cover(&mut bench);
    assert!(back.cover.is_some(), "track 2 cover stays intact after rapid skip");

    bench.app.music.quit();
}

#[test]
fn unrelated_invalidation_keeps_in_flight_cover_and_corrupt_jpeg_caches_negative() {
    let sd = CountingSd::new("cover-unrelated-and-corrupt");
    sd.inner.mkdirs("/music/Deep/Sub").unwrap();
    sd.inner.write_all("/music/Deep/Sub/folder.jpg", &tiny_jpeg(180)).unwrap();
    let mut bench = setup_bench(sd.clone());

    // Enter /music/Deep/Sub and hold lane_pause while track 1 decodes.
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let guard = pause.locked();
    bench.press(Key::A);
    settled(&bench.app);
    let Top::Playing(loading) = top(&mut bench) else { panic!("not Playing") };
    assert!(loading.cover.is_none());

    // Unrelated invalidation must not discard active in-flight decode.
    bench.nav.music.covers.invalidate_path("/music/Other/cover.jpg", "/music");
    drop(guard);
    let limit = Instant::now() + Duration::from_secs(2);
    while !bench.nav.music.covers.has_result() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(bench.nav.music.covers.has_result());
    let Top::Playing(loaded) = top(&mut bench) else { panic!("not Playing") };
    assert!(loaded.cover.is_some(), "unrelated invalidation kept in-flight decode");

    // Corrupt JPEG with valid magic caches folder negative for siblings.
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    let corrupt_jpg = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0xDE, 0xAD, 0xBE, 0xEF];
    sd.inner.write_all("/music/Deep/Sub/folder.jpg", &corrupt_jpg).unwrap();
    bench.nav.music.covers.invalidate_path("/music/Deep/Sub/folder.jpg", "/music");

    sd.reset();
    let Top::Playing(bad_first) = top(&mut bench) else { panic!("not Playing") };
    assert!(bad_first.cover.is_none(), "corrupt JPEG yields None");
    assert_eq!(sd.counts(), (0, 3, 1), "scans all 3 ancestor dirs before caching negative");

    bench.press(Key::Down);
    settled(&bench.app);
    sd.reset();
    let Top::Playing(bad_second) = top(&mut bench) else { panic!("not Playing") };
    assert!(bad_second.cover.is_none());
    assert_eq!(sd.counts(), (0, 0, 0), "corrupt folder cover cached negative for sibling");

    bench.app.music.quit();
}

/// Minimal valid 8x8 RGBA PNG: top half transparent, bottom opaque.
fn transparent_rgba_png(bottom_rgb: [u8; 3]) -> Vec<u8> {
    let (width, height) = (8u32, 8u32);
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0);
        for _ in 0..width {
            if y < height / 2 {
                raw.extend([0, 0, 0, 0]);
            } else {
                raw.extend([bottom_rgb[0], bottom_rgb[1], bottom_rgb[2], 255]);
            }
        }
    }
    let mut zlib = vec![0x78, 0x01, 0x01];
    let len = u16::try_from(raw.len()).unwrap();
    zlib.extend(len.to_le_bytes());
    zlib.extend((!len).to_le_bytes());
    zlib.extend(&raw);
    let (mut s1, mut s2) = (1u32, 0u32);
    for &byte in &raw {
        s1 = (s1 + u32::from(byte)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    zlib.extend(((s2 << 16) | s1).to_be_bytes());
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
    ihdr.extend(width.to_be_bytes());
    ihdr.extend(height.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    [b"\x89PNG\r\n\x1a\n".as_slice(), &chunk(b"IHDR", &ihdr), &chunk(b"IDAT", &zlib), &chunk(b"IEND", &[])].concat()
}

#[test]
fn cover_loader_falls_back_from_corrupt_cover_to_sibling_and_parent() {
    let sd = CountingSd::new("cover-loader-fallback");
    let corrupt_jpg = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0xDE, 0xAD, 0xBE, 0xEF];
    let sibling_jpg = tiny_jpeg(210);
    let parent_jpg = tiny_jpeg(50);
    sd.inner.mkdirs("/music/Deep/Sub").unwrap();
    sd.inner.write_all("/music/Deep/Sub/cover.jpg", &corrupt_jpg).unwrap();
    sd.inner.write_all("/music/Deep/Sub/folder.jpg", &sibling_jpg).unwrap();
    sd.inner.write_all("/music/Deep/folder.jpg", &parent_jpg).unwrap();
    let mut bench = setup_bench(sd.clone());

    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);

    // Corrupt cover.jpg falls back to valid sibling folder.jpg.
    let Top::Playing(sibling) = top(&mut bench) else { panic!("not Playing") };
    let sibling_art = sibling.cover.expect("fell back to sibling folder.jpg");
    let expected_sibling = ui::picture::decode_cover(&sibling_jpg, ui::screens::COVER_SIZE as usize, MATTE).unwrap();
    assert_eq!(sibling_art.pixels()[0], expected_sibling.pixels()[0]);

    // Corrupt both local candidates falls back to valid parent folder.jpg.
    sd.inner.write_all("/music/Deep/Sub/folder.jpg", &corrupt_jpg).unwrap();
    bench.nav.music.covers.invalidate_path("/music/Deep/Sub/folder.jpg", "/music");
    let Top::Playing(parent) = top(&mut bench) else { panic!("not Playing") };
    let parent_art = parent.cover.expect("fell back to parent folder.jpg");
    let expected_parent = ui::picture::decode_cover(&parent_jpg, ui::screens::COVER_SIZE as usize, MATTE).unwrap();
    assert_eq!(parent_art.pixels()[0], expected_parent.pixels()[0]);

    // Corrupt embedded MP3 APIC falls back cleanly to sibling folder.jpg.
    let mut apic = vec![0u8];
    apic.extend_from_slice(b"image/jpeg\0\x03\0");
    apic.extend_from_slice(&corrupt_jpg);
    let mut body = b"APIC".to_vec();
    body.extend((apic.len() as u32).to_be_bytes());
    body.extend([0, 0]);
    body.extend(&apic);
    let len = body.len() as u32;
    let safe = [(len >> 21) as u8 & 0x7F, (len >> 14) as u8 & 0x7F, (len >> 7) as u8 & 0x7F, len as u8 & 0x7F];
    let mut mp3 = [b"ID3\x03\0\0".as_slice(), &safe, &body].concat();
    mp3.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
    sd.inner.write_all("/music/Deep/Sub/bad-apic.mp3", &mp3).unwrap();
    sd.inner.write_all("/music/Deep/Sub/folder.jpg", &sibling_jpg).unwrap();
    bench.nav.music.covers.invalidate_path("/music/Deep/Sub/folder.jpg", "/music");
    bench.nav.music.covers.sync(&bench.app, Some("/music/Deep/Sub/bad-apic.mp3"), "/music");
    let embedded_fallback =
        bench.nav.music.covers.current(Some("/music/Deep/Sub/bad-apic.mp3")).expect("fell back from bad APIC");
    assert_eq!(embedded_fallback.pixels()[0], expected_sibling.pixels()[0]);
    bench.app.music.quit();
}

fn rgb565(color: u32) -> u16 {
    let (red, green, blue) = ((color >> 16) & 0xFF, (color >> 8) & 0xFF, color & 0xFF);
    ((red >> 3) << 11 | (green >> 2) << 5 | blue >> 3) as u16
}

#[test]
fn transparent_png_uses_theme_frame_matte_and_theme_switch_redecodes() {
    let sd = CountingSd::new("cover-theme-matte");
    let png = transparent_rgba_png([240, 32, 32]);
    sd.inner.mkdirs("/music/Deep/Sub").unwrap();
    sd.inner.write_all("/music/Deep/Sub/cover.png", &png).unwrap();
    let mut bench = setup_bench(sd.clone());
    bench.app.update_settings(|settings| settings.theme = Theme::Light);

    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);

    // Transparent pixels composite onto Light frame, not black MATTE.
    let Top::Playing(light_first) = top(&mut bench) else { panic!("not Playing") };
    let light_art = light_first.cover.expect("light PNG cover decoded");
    let light_frame = rgb565(Theme::Light.palette().frame);
    let dark_frame = rgb565(Theme::Dark.palette().frame);
    assert_eq!(light_art.pixels()[0], light_frame);
    assert_ne!(light_art.pixels()[0], rgb565(MATTE));
    assert_ne!(light_art.pixels()[light_art.pixels().len() - 1], light_frame);

    // Switching Light -> Dark invalidates decoded cache, keeping folder path.
    bench.app.update_settings(|settings| settings.theme = Theme::Dark);
    sd.reset();
    let Top::Playing(dark_next) = top(&mut bench) else { panic!("not Playing") };
    let dark_art = dark_next.cover.expect("dark PNG cover re-decoded");
    assert!(!Arc::ptr_eq(&light_art, &dark_art));
    assert_eq!(dark_art.pixels()[0], dark_frame);
    assert_eq!(sd.counts(), (0, 0, 1), "keeps folder path and re-reads only PNG");

    // Switching Dark -> Light re-decodes back onto Light frame.
    bench.app.update_settings(|settings| settings.theme = Theme::Light);
    sd.reset();
    let Top::Playing(back_light) = top(&mut bench) else { panic!("not Playing") };
    let back_art = back_light.cover.expect("light PNG cover re-decoded again");
    assert!(!Arc::ptr_eq(&dark_art, &back_art));
    assert_eq!(back_art.pixels()[0], light_frame);
    assert_eq!(sd.counts(), (0, 0, 1));

    // Mid-flight theme switch discards old-matte decode and re-decodes fresh.
    bench.app.update_settings(|settings| settings.theme = Theme::Dark);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let guard = pause.locked();
    let Top::Playing(dark_loading) = top(&mut bench) else { panic!("not Playing") };
    assert!(dark_loading.cover.is_none());
    bench.app.update_settings(|settings| settings.theme = Theme::Light);
    bench.screens();
    drop(guard);
    let limit = Instant::now() + Duration::from_secs(2);
    while !bench.nav.music.covers.has_result() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(bench.nav.music.covers.has_result());
    let guard_next = pause.locked();
    let Top::Playing(discarded) = top(&mut bench) else { panic!("not Playing") };
    assert!(discarded.cover.is_none(), "stale old-matte decode discarded");
    drop(guard_next);
    let reloaded = wait_for_cover(&mut bench);
    assert_eq!(reloaded.cover.unwrap().pixels()[0], light_frame);
    bench.app.music.quit();
}
