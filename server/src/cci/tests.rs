use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::package::EXHEADER_HASH_AT;
use super::source::{Cartridge, EXHEADER_AT, EXHEADER_BYTES, ImageFile, Partition, Source};
use super::*;
use crate::bytes::{u16_be, u32_be, u32_le, u64_be};
use crate::cia::{self, Header};
use crate::config::Settings;
use crate::files::tripwire::{Act, Moment, Op, Snag, power_lost_at_write};
use crate::host::{HostFs, HostSystem};
use crate::lock::LockExt;
use crate::platform::{Media, Titles};

const TITLE: u64 = 0x0004000000030600;
const SAVE_BYTES: u32 = 0x80000;
const GAME_BODY: usize = 0x3000;
const MANUAL_BYTES: usize = 0x1200;
const FIRST_PARTITION_AT: usize = 0x4000;
const SMDH_NAME_AT: usize = 8 + 0x200;

fn put(bytes: &mut [u8], at: usize, field: &[u8]) {
    bytes[at..at + field.len()].copy_from_slice(field);
}

/// A plain extended header; "SD application" as asked.
fn exheader(is_sd: bool) -> Vec<u8> {
    let mut exheader: Vec<u8> = (0..EXHEADER_BYTES).map(|i| (i * 7) as u8).collect();
    exheader[0x0D] = if is_sd { 0x02 } else { 0x00 };
    put(&mut exheader, 0x1C0, &u64::from(SAVE_BYTES).to_le_bytes());
    exheader
}

fn icon(name: &str) -> Vec<u8> {
    let mut icon = vec![0u8; smdh::SIZE];
    put(&mut icon, 0, b"SMDH");
    let wide: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    put(&mut icon, SMDH_NAME_AT, &wide);
    icon
}

/// A game NCCH: header, extended header, ExeFS with an icon.
fn game(exheader: &[u8], is_plain: bool, name: &str) -> Vec<u8> {
    let mut ncch = vec![0x5Au8; GAME_BODY];
    ncch[..0x200].fill(0);
    put(&mut ncch, 0x100, b"NCCH");
    put(&mut ncch, EXHEADER_HASH_AT, &Sha256::digest(exheader));
    put(&mut ncch, 0x180, &(EXHEADER_BYTES as u32).to_le_bytes());
    ncch[0x188 + 7] = if is_plain { 0x04 } else { 0x00 };
    put(&mut ncch, EXHEADER_AT as usize, exheader);
    let exefs = 0xA00;
    put(&mut ncch, 0x1A0, &((exefs / 0x200) as u32).to_le_bytes());
    ncch[exefs..exefs + 0x200].fill(0);
    put(&mut ncch, exefs, b"icon");
    put(&mut ncch, exefs + 12, &(smdh::SIZE as u32).to_le_bytes());
    let icon = icon(name);
    ncch.resize(exefs + 0x200 + icon.len() + 0x200, 0x5A);
    put(&mut ncch, exefs + 0x200, &icon);
    ncch.resize(ncch.len().next_multiple_of(0x200), 0x5A);
    ncch
}

/// An NCSD image by slot; `beyond` points past the end.
fn ncsd(partitions: &[(usize, Vec<u8>)], beyond: Option<usize>) -> Vec<u8> {
    let mut image = vec![0u8; FIRST_PARTITION_AT];
    put(&mut image, 0x100, b"NCSD");
    put(&mut image, 0x108, &TITLE.to_le_bytes());
    put(&mut image, 0x310, &0x0410u16.to_le_bytes());
    for (slot, bytes) in partitions {
        let at = image.len();
        put(&mut image, 0x120 + slot * 8, &((at / 0x200) as u32).to_le_bytes());
        put(&mut image, 0x124 + slot * 8, &((bytes.len() / 0x200) as u32).to_le_bytes());
        image.extend_from_slice(bytes);
    }
    if let Some(slot) = beyond {
        let end = (image.len() / 0x200) as u32;
        put(&mut image, 0x120 + slot * 8, &end.to_le_bytes());
        put(&mut image, 0x124 + slot * 8, &16u32.to_le_bytes());
    }
    image
}

fn game_length() -> usize {
    game(&exheader(false), true, "").len()
}

fn decrypted() -> Vec<u8> {
    let manual: Vec<u8> = (0..MANUAL_BYTES).map(|i| (i % 251) as u8).collect();
    ncsd(&[(0, game(&exheader(false), true, "Skyglider: Resort")), (1, manual)], Some(7))
}

fn chain() -> Vec<u8> {
    (0..certs::CHAIN_BYTES).map(|i| (i % 13) as u8).collect()
}

/// A fresh folder under `target` holding `files`.
fn folder(name: &str, files: &[(&str, &[u8])]) -> (PathBuf, HostFs) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/cci-unit").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    files.iter().for_each(|(file, bytes)| std::fs::write(root.join(file), bytes).unwrap());
    let fs = HostFs::new(&root).unwrap();
    (root, fs)
}

fn log(state: &State) -> Vec<String> {
    state
        .with_log_page(Some(0), 50, |page| page.lines.map(|line| line.text(lang::Language::DEFAULT.locale())).collect())
}

#[test]
fn a_decrypted_image_becomes_the_cia_godmode9_builds() {
    let image = decrypted();
    let (root, fs) = folder("decrypted", &[("Skyglider.3ds", &image)]);
    let state = State::new(Settings::default());
    convert_image(&fs, &state, "/Skyglider.3ds", &chain(), Output::File("/Skyglider.cia"));
    let cia = std::fs::read(root.join("Skyglider.cia")).unwrap();
    let header = Header::parse(&cia).unwrap();
    assert_eq!(header.total(), cia.len() as u64);
    assert_eq!((cia::cia_title(&cia), cia::cia_version(&cia)), (Some(TITLE), Some(0x0410)));
    assert_eq!(&cia[0x2040..0x2040 + certs::CHAIN_BYTES], chain().as_slice());
    assert_eq!(cia[0x20], 0b1100_0000, "contents 0 and 1, no update");
    let tmd = &cia[header.tmd_offset() as usize..];
    let body = &tmd[0x140..];
    assert_eq!((u32_be(tmd, 0), u32_le(body, 0x5A), u16_be(body, 0x9E)), (Some(0x10004), Some(SAVE_BYTES), Some(2)));
    let chunks = &tmd[0xB04..0xB04 + 2 * 0x30];
    assert_eq!(&body[0xC4 + 4..0xC4 + 0x24], Sha256::digest(chunks).as_slice());
    assert_eq!(&body[0xA4..0xC4], Sha256::digest(&body[0xC4..0xC4 + 0x900]).as_slice());
    let contents = header.content_offset() as usize;
    let game_bytes = u64_be(chunks, 8).unwrap() as usize;
    assert_eq!(game_bytes, game_length());
    let game = &cia[contents..contents + game_bytes];
    assert_eq!(&chunks[0x10..0x30], Sha256::digest(game).as_slice());
    let ticket = &cia[header.ticket_offset() as usize + 0x140..];
    assert_eq!((u64_be(ticket, 0x9C), u16_be(ticket, 0xA6)), (Some(TITLE), Some(0x0410)));
    assert_eq!(game[0x20D], 0x02, "SD application set");
    assert_eq!(&game[EXHEADER_HASH_AT..EXHEADER_HASH_AT + 0x20], Sha256::digest(exheader(true)).as_slice());
    let manual = &cia[contents + game_bytes..contents + game_bytes + MANUAL_BYTES];
    assert_eq!(manual, &image[FIRST_PARTITION_AT + game_bytes..FIRST_PARTITION_AT + game_bytes + MANUAL_BYTES]);
    let icon = cia::read_icon(&fs, "/Skyglider.cia").unwrap().unwrap();
    assert_eq!(smdh::names(&icon, 1).unwrap().name, "Skyglider: Resort");
    assert!(log(&state).iter().any(|line| line.starts_with("CONVERT Skyglider.3ds")));
    assert!(state.transfers().is_empty());
}

#[test]
fn the_look_names_the_cia_and_its_size() {
    let (_root, fs) = folder("look", &[("Skyglider.3ds", &decrypted())]);
    let facts = inspect(&fs, "/Skyglider.3ds", 1).unwrap();
    assert_eq!(facts.name.as_deref(), Some("Skyglider: Resort"));
    assert_eq!(file_name(facts.name.as_deref(), "/Skyglider.3ds"), "Skyglider Resort.cia");
    assert_eq!(facts.bytes, 0x2DC0 + 0xB80 + (game_length() + MANUAL_BYTES) as u64 + 0x3AC0);
    assert_eq!(file_name(Some(" ..\n"), "/roms/Dash Karts 7.cci"), "Dash Karts 7.cia");
    assert_eq!(file_name(None, "Ware"), "Ware.cia");
    // A stem too long for `.cia` is cut to fit.
    for letter in ["x", "\u{6f22}"] {
        let named = file_name(Some(&letter.repeat(300)), &format!("/roms/{}", letter.repeat(255)));
        assert!(
            paths::is_valid_name(&named) && named[named.len() - CIA_EXTENSION.len()..] == *CIA_EXTENSION,
            "{named}"
        );
        assert_eq!(paths::units(&named), paths::MAX_NAME_UNITS);
    }
}

#[test]
fn encrypted_and_damaged_images_are_refused_with_the_way_out() {
    let encrypted = ncsd(&[(0, game(&exheader(false), false, "Game"))], None);
    let mut tampered = decrypted();
    tampered[FIRST_PARTITION_AT + EXHEADER_AT as usize + 0x40] ^= 1;
    let cut = decrypted()[..FIRST_PARTITION_AT + 0x400].to_vec();
    let files: [(&str, &[u8]); 4] =
        [("enc.3ds", &encrypted), ("tampered.3ds", &tampered), ("cut.3ds", &cut), ("zip.3ds", b"PK\x03\x04")];
    let (root, fs) = folder("refused", &files);
    let failure =
        |name: &str| inspect(&fs, &format!("/{name}"), 1).map_err(|error| Failure::carried(&error)).unwrap_err();
    assert_eq!(failure("enc.3ds"), Some(Failure::ImageEncrypted));
    assert!(["tampered.3ds", "cut.3ds", "zip.3ds"].iter().all(|name| failure(name) == Some(Failure::ImageDamaged)));
    let state = State::new(Settings::default());
    convert_image(&fs, &state, "/enc.3ds", &chain(), Output::File("/enc.cia"));
    assert!(!root.join("enc.cia").exists());
    assert!(log(&state).iter().any(|line| line.contains("encrypted cartridge image")));
}

#[test]
fn an_existing_file_or_a_short_chain_leaves_nothing_new() {
    let (root, fs) = folder("exists", &[("a.3ds", &decrypted()), ("a.cia", b"mine")]);
    let state = State::new(Settings::default());
    convert_image(&fs, &state, "/a.3ds", &chain(), Output::File("/a.cia"));
    assert_eq!(std::fs::read(root.join("a.cia")).unwrap(), b"mine");
    convert_image(&fs, &state, "/a.3ds", &chain()[1..], Output::File("/b.cia"));
    assert!(!root.join("b.cia").exists());
    let lines = log(&state);
    assert!(lines.iter().any(|line| line.contains("console certificates not found")), "{lines:?}");
    // A name that cannot be looked up is not free.
    let at: Moment = Box::new(|op| (op == Op::Stat("/a.cia")).then_some(Act::Fail));
    let fs = Snag { inner: fs, state: state.clone(), at };
    convert_image(&fs, &state, "/a.3ds", &chain(), Output::File("/a.cia"));
    assert_eq!(std::fs::read(root.join("a.cia")).unwrap(), b"mine");
}

/// A large game's cartridge, zeros past its header.
struct Large {
    cartridge: Cartridge,
    head: Vec<u8>,
}

impl Source for Large {
    fn cartridge(&self) -> &Cartridge {
        &self.cartridge
    }

    fn read_at(&mut self, index: u16, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        buffer.fill(0);
        if index == 0 && offset < self.head.len() as u64 {
            let n = buffer.len().min(self.head.len() - offset as usize);
            buffer[..n].copy_from_slice(&self.head[offset as usize..offset as usize + n]);
        }
        Ok(buffer.len())
    }
}

#[test]
fn a_cia_past_the_fat_limit_can_only_install() {
    let exheader = exheader(true);
    let head = game(&exheader, true, "Big")[..0x600].to_vec();
    let partitions = vec![Partition { index: 0, bytes: 5 << 30 }];
    let cartridge = Cartridge { title: TITLE, version: 0, partitions, exheader: Some(exheader), icon: None };
    let mut large = Large { cartridge, head };
    let plan = Plan::new(&mut large).unwrap();
    assert!(plan.patches.is_empty() && plan.meta.is_none());
    let (_root, fs) = folder("large", &[]);
    let state = State::new(Settings::default());
    let refused = planned_room(&fs, &state, &plan, Output::File("/big.cia")).err().unwrap();
    assert_eq!(Failure::carried(&refused), Some(Failure::CiaTooLarge));
}

#[test]
fn a_cancelled_hash_pass_stops_at_once() {
    let (_root, fs) = folder("cancel", &[("a.3ds", &decrypted())]);
    let mut image = ImageFile::open(fs.open("/a.3ds").unwrap()).unwrap();
    let plan = Plan::new(&mut image).unwrap();
    let state = State::new(Settings::default());
    let active = state.begin(job("a.3ds"), 0, Reach::Anywhere);
    active.transfer.cancel();
    let stopped = stream::hash(&mut image, &plan, &active.transfer).unwrap_err();
    assert_eq!(stopped.kind(), io::ErrorKind::Interrupted);
}

#[test]
fn a_cut_conversion_names_no_part_file_and_the_next_start_clears_it() {
    let (root, fs) = folder("whole", &[("a.3ds", &decrypted())]);
    convert_image(&fs, &State::new(Settings::default()), "/a.3ds", &chain(), Output::File("/a.cia"));
    let whole = std::fs::read(root.join("a.cia")).unwrap();
    for at in 0.. {
        let (root, inner) = folder("cuts", &[("a.3ds", &decrypted())]);
        card::ensure_dirs(&inner, card::dirs::APP).unwrap();
        let state = State::new(Settings::default());
        let fs = Snag { inner, state: state.clone(), at: power_lost_at_write(at) };
        convert_image(&fs, &state, "/a.3ds", &chain(), Output::File("/a.cia"));
        let named = std::fs::read(root.join("a.cia")).ok();
        assert!(named.is_none_or(|bytes| bytes == whole), "cut at {at}");

        files::recover(&fs.inner, &fs.inner, &State::new(Settings::default()));

        let mut left: Vec<_> = std::fs::read_dir(&root).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        left.retain(|name| name != "a.cia");
        left.sort();
        assert_eq!(left, ["3ds", "a.3ds"], "cut at {at}");
        assert!(!root.join("3ds/kgb/parts-v1").exists(), "cut at {at}");
        if fs.stat("/a.3ds").is_ok() {
            assert!(at > 3 && root.join("a.cia").exists(), "cut at {at}");
            break;
        }
    }
}

#[test]
fn a_stopped_conversion_leaves_no_file() {
    let (root, fs) = folder("stopped", &[("a.3ds", &decrypted())]);
    let state = State::new(Settings::default());
    let fs = files::tripwire::Tripwire { inner: fs, state: state.clone(), at: ".a.cia.kgb-copy" };
    convert_image(&fs, &state, "/a.3ds", &chain(), Output::File("/a.cia"));
    assert!(!root.join("a.cia").exists() && root.join("a.3ds").exists() && state.transfers().is_empty());
    assert_eq!(log(&state).last().map(String::as_str), Some("CONVERT a.3ds: cancelled, nothing kept"));
}

#[test]
fn installing_directly_streams_the_same_cia() {
    let (root, fs) = folder("direct", &[("a.3ds", &decrypted())]);
    let fs = Arc::new(fs);
    let state = State::new(Settings::default());
    convert_image(fs.as_ref(), &state, "/a.3ds", &chain(), Output::File("/a.cia"));
    let written = std::fs::read(root.join("a.cia")).unwrap();
    let system = Arc::new(HostSystem::default());
    let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
    let output = Output::Install { installer: &installer, name: "a.cia", chosen: None };
    convert_image(fs.as_ref(), &state, "/a.3ds", &chain(), output);
    let deadline = Instant::now() + Duration::from_secs(5);
    while state.installs_ok() == 0 {
        assert!(Instant::now() < deadline, "{:?}", log(&state));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*system.installed.locked(), written);
    assert_eq!(system.titles(false).unwrap()[0].id, TITLE);
    installer.stop();
}

/// A certificate: its signature block, then issuer, key type, name.
fn certificate(signature: u32, issuer: &str, key: u32, name: &str, body: usize) -> Vec<u8> {
    let signature_bytes = cia::sig_size(&signature.to_be_bytes()).unwrap();
    let mut cert = vec![0x33u8; signature_bytes + body];
    put(&mut cert, 0, &signature.to_be_bytes());
    let at = signature_bytes;
    cert[at..at + 0x88].fill(0);
    put(&mut cert, at, issuer.as_bytes());
    put(&mut cert, at + 0x40, &key.to_be_bytes());
    put(&mut cert, at + 0x44, name.as_bytes());
    cert
}

#[test]
fn the_chain_is_picked_from_the_certificate_store_in_order() {
    let ca = certificate(0x10003, "Root", 1, "CA00000003", 0x1C0);
    let xs = certificate(0x10004, "Root-CA00000003", 1, "XS0000000c", 0x1C0);
    let cp = certificate(0x10004, "Root-CA00000003", 1, "CP0000000b", 0x1C0);
    let dev = certificate(0x10004, "Root-CA00000004", 1, "XS00000009", 0x1C0);
    let store = |certs: &[&Vec<u8>]| {
        let body: Vec<u8> = certs.iter().flat_map(|cert| cert.iter().copied()).collect();
        [&b"CERT"[..], &[0; 4], &(body.len() as u32).to_le_bytes(), &[0xEE; 4], &body].concat()
    };
    let whole = store(&[&cp, &dev, &ca, &xs]);
    let short = store(&[&cp, &ca]);
    let (_root, fs) = folder("certs", &[("certs", &whole), ("short", &short)]);
    let read = |name: &str| certs::chain_in(fs.open(name).unwrap().as_mut());
    assert_eq!(read("/certs").unwrap(), [ca, xs, cp].concat());
    assert_eq!(Failure::carried(&read("/short").unwrap_err()), Some(Failure::CertificatesMissing));
}

#[test]
fn cia_stream_writes_strictly_aligned_blocks_from_offset_zero() {
    use crate::platform::FileWrite;
    use crate::pump::BUFFER_SIZE;

    struct Recorded {
        offset: u64,
        writes: Vec<(u64, usize)>,
        data: Vec<u8>,
    }

    impl FileWrite for Recorded {
        fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.writes.push((self.offset, bytes.len()));
            self.data.extend_from_slice(bytes);
            self.offset += bytes.len() as u64;
            Ok(())
        }

        fn finish(self: Box<Self>) -> io::Result<()> {
            Ok(())
        }
    }

    let big_manual: Vec<u8> = (0..BUFFER_SIZE * 3 + 0x1200).map(|i| (i % 251) as u8).collect();
    let image = ncsd(&[(0, game(&exheader(false), true, "Big")), (1, big_manual)], None);
    let (_root, fs) = folder("cia-align", &[("big.3ds", &image)]);
    let mut source = ImageFile::open(fs.open("/big.3ds").unwrap()).unwrap();
    let state = State::new(Settings::default());
    let active = state.begin(job("big.3ds"), 0, Reach::Anywhere);
    let plan = Plan::new(&mut source).unwrap();
    let hashes = stream::hash(&mut source, &plan, &active.transfer).unwrap();
    let stub = plan.stub(&chain(), &hashes).unwrap();
    assert_ne!(stub.len() % 512, 0, "stub is not sector-aligned");
    let mut cia = CiaStream::new(&mut source, &plan, stub);
    let mut recorded = Recorded { offset: 0, writes: Vec::new(), data: Vec::new() };
    cia.write_to(&mut recorded, &active.transfer).unwrap();
    assert_eq!(recorded.data.len() as u64, plan.total());
    assert!(recorded.writes.len() >= 3);
    for &(offset, len) in &recorded.writes[..recorded.writes.len() - 1] {
        assert_eq!(offset % BUFFER_SIZE as u64, 0, "misaligned CIA write at {offset}");
        assert_eq!(len, BUFFER_SIZE, "short mid-stream CIA write: {len}");
    }
    let (last_offset, last_len) = *recorded.writes.last().unwrap();
    assert_eq!(last_offset % BUFFER_SIZE as u64, 0);
    assert!(last_len > 0 && last_len <= BUFFER_SIZE);
}

#[test]
fn an_image_of_the_app_installs_only_as_the_console_chose_it() {
    let (_root, fs) = folder("own", &[("a.3ds", &decrypted())]);
    let (fs, state) = (Arc::new(fs), State::new(Settings::default()));
    let mut system = HostSystem::default();
    (system.own, system.replaces) = (Some((TITLE, Media::Sd)), true);
    let system = Arc::new(system);
    let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
    let seen = inspect(fs.as_ref(), "/a.3ds", 1).unwrap().package;
    let other = Identity { title: TITLE + 0x100, ..seen };
    for (chosen, ending) in [
        (None, Some("CONVERT a.3ds: KGB package not signed")),
        (Some(other), Some("CONVERT a.3ds: package is not the signed release")),
        (Some(seen), None),
    ] {
        let output = Output::Install { installer: &installer, name: "a.cia", chosen };
        convert_image(fs.as_ref(), &state, "/a.3ds", &chain(), output);
        assert_eq!(system.installed.locked().is_empty(), ending.is_some(), "{chosen:?}");
        assert!(ending.is_none_or(|line| log(&state).last().is_some_and(|last| last == line)), "{:?}", log(&state));
    }
    installer.stop();
}
