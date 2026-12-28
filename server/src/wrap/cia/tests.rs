use std::io;
use std::path::PathBuf;

use sha2::{Digest, Sha256};

use super::*;
use crate::bytes::{u16_be, u32_be, u32_le, u64_be, u64_le};
use crate::cia::{self, Header};
use crate::failure::Failure;
use crate::host::HostFs;
use crate::ncch::Encryption;
use crate::platform::{Blocks, FileRead, INSTALL_BLOCK, InstallSink};
use crate::smdh::{Flag, IconSize, details, icon};
use crate::storage::RomFs;
use crate::title_id;
use crate::titles::forwarder;
use crate::wrap::kct::tests::{MemFile, build_kct_bytes, sample_exheader, valid_meta};
use crate::wrap::kct::{FLAG_BLZ_COMPRESSED, FLAG_HAS_EXHEADER_ACDESC, STREAM_BUFFER_BYTES};
use crate::wrap::{banner, process_name, product_code};

fn sample_icon() -> Box<[u16; smdh::LARGE_PIXELS]> {
    let mut pixels = vec![0u16; smdh::LARGE_PIXELS];
    for y in 0..smdh::LARGE_SIDE {
        for x in 0..smdh::LARGE_SIDE {
            pixels[y * smdh::LARGE_SIDE + x] = (((x & 31) as u16) << 11) | (((y & 63) as u16) << 5) | 0x05;
        }
    }
    pixels.into_boxed_slice().try_into().unwrap()
}

fn sample_kct_bytes() -> Vec<u8> {
    let services = ["APT:U", "fs:USER", "ps:ps", "soc:U"];
    let exheader = sample_exheader(&services, 0x03);
    let meta = valid_meta(2, "APT:U,fs:USER,ps:ps,soc:U");
    // Exceeds one 64 KiB chunk to test multi-chunk streaming.
    let code: Vec<u8> = (0..(STREAM_BUFFER_BYTES + 2_345)).map(|i| (i % 251) as u8).collect();
    build_kct_bytes(2, FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC, &meta, &exheader, &code, 150_000)
}

#[test]
fn assembles_valid_cia_round_tripping_cia_ncch_smdh_banner_and_romfs() {
    let kct_bytes = sample_kct_bytes();
    let mut file = MemFile(kct_bytes);
    let kct = Kct::read_from(&mut file).unwrap();
    let id = 0x0004_0000_0F12_3400;
    let pixels = sample_icon();
    let chain = unsigned_cert_chain();
    let spec = Spec {
        title_id: id,
        version: kct.header.core_ver,
        process_name: process_name(&kct.meta.core, id),
        product_code: product_code(&kct.meta.core, id),
        rom_path: "/roms/gb/Starlight Harbor.gb",
        short_title: "Starlight Harbor",
        long_title: "Starlight Harbor DX",
        publisher: "Game Boy",
        icon: &pixels,
        banner: None,
        banner_backdrop: [50, 80, 140],
        exefs_logo: None,
        cert_chain: &chain,
    };

    let mut out = Vec::new();
    let built = assemble(&kct, &mut file, &spec, &mut out).unwrap();
    assert_eq!(built.total_bytes, out.len() as u64);
    assert_eq!((built.title_id, built.version), (id, 2));

    // Verify CIA header, Ticket, TMD, and content hash.
    let header = Header::parse(&out).unwrap();
    assert_eq!(header.total(), out.len() as u64);
    assert_eq!(header.content, built.ncch_bytes);
    assert_eq!((cia::cia_title(&out), cia::cia_version(&out)), (Some(id), Some(2)));
    assert_eq!(cia::contents(&out), 1);

    let mut content_sizes = Vec::new();
    assert_eq!(cia::each_content(&out, &mut |size| content_sizes.push(size)), Some(built.ncch_bytes));
    assert_eq!(content_sizes, [built.ncch_bytes]);

    let ticket = &out[header.ticket_offset() as usize + 0x140..];
    assert_eq!((u64_be(ticket, 0x9C), u16_be(ticket, 0xA6)), (Some(id), Some(2)));
    assert_eq!(ticket[0x190], 0x01);

    let tmd = &out[header.tmd_offset() as usize..];
    let tmd_body = &tmd[0x140..];
    assert_eq!((u32_be(tmd, 0), u16_be(tmd_body, 0x9E)), (Some(0x0001_0004), Some(1)));
    let chunk = &tmd[0xB04..0xB34];
    assert_eq!(u64_be(chunk, 8), Some(built.ncch_bytes));
    assert_eq!(&chunk[0x10..0x30], built.ncch_sha256.as_slice());

    // Verify NCCH header, ExHeader, ExeFS hashes, banner, icon, and RomFS.
    let ncch_at = header.content_offset() as usize;
    let ncch = &out[ncch_at..ncch_at + built.ncch_bytes as usize];
    assert_eq!(Sha256::digest(ncch).as_slice(), built.ncch_sha256.as_slice());
    assert_eq!(&ncch[0x100..0x104], b"NCCH");
    assert_eq!(Encryption::of_header(ncch), Some(Encryption::Decrypted));
    assert_eq!(u64_le(ncch, 0x108), Some(id));
    assert_eq!(u64_le(ncch, 0x118), Some(id));
    assert_eq!(u32_le(ncch, 0x180), Some(0x400));
    assert_eq!(&ncch[0x160..0x180], Sha256::digest(&ncch[0x200..0x600]).as_slice());
    assert_eq!(&ncch[0x200..0x208], b"GAF1234\0");
    assert_eq!(u64_le(ncch, 0x200 + 0x1C8), Some(id));
    assert_eq!(u64_le(ncch, 0x200 + 0x200), Some(id));
    assert_eq!(u64_le(ncch, 0x200 + 0x600), Some(id));

    let exefs_at = (u32_le(ncch, 0x1A0).unwrap() as usize) * 0x200;
    assert_eq!(&ncch[0x1C0..0x1E0], Sha256::digest(&ncch[exefs_at..exefs_at + 0x200]).as_slice());
    let banner_off = u32_le(ncch, exefs_at + 16 + 8).unwrap() as usize;
    let banner_len = u32_le(ncch, exefs_at + 16 + 12).unwrap() as usize;
    let bnr = &ncch[exefs_at + 0x200 + banner_off..exefs_at + 0x200 + banner_off + banner_len];
    assert!(banner::unpack_common_cgfx(bnr).is_ok());

    let romfs_at = (u32_le(ncch, 0x1B0).unwrap() as usize) * 0x200;
    assert_eq!(romfs_at % 0x1000, 0);
    assert_eq!(&ncch[0x1E0..0x200], Sha256::digest(&ncch[romfs_at..romfs_at + 0x200]).as_slice());
    let level3 = ncch[romfs_at + 0x1000..].to_vec();
    let probed = forwarder::from_romfs(Box::new(MemFile(level3.clone()))).unwrap().unwrap();
    assert_eq!(probed.path, "/roms/gb/Starlight Harbor.gb");
    assert_eq!(
        probed.runner,
        crate::platform::Runner::Core(crate::platform::CoreInfo {
            key: "gambatte".into(),
            version: Some(2),
            mode: crate::platform::CoreMode::Own,
        })
    );
    let _romfs = RomFs::new(Box::new(MemFile(level3)));

    // Verify through KGB's own CIA file readers on HostFs.
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target"), PathBuf::from);
    let root = target.join("wrap-cia-unit");
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("starlight.cia"), &out).unwrap();
    let fs = HostFs::new(&root).unwrap();
    let inside = cia::read_inside(&fs, "/starlight.cia").unwrap();
    assert_eq!(inside.product_code.as_deref(), Some("CTR-H-GAF1234"));
    assert_eq!(inside.encryption, Some(Encryption::Decrypted));
    let meta_icon = cia::read_icon(&fs, "/starlight.cia").unwrap().unwrap();
    let smdh_details = details(&meta_icon, 1).unwrap();
    assert_eq!(smdh_details.short_name, "Starlight Harbor");
    assert_eq!(smdh_details.flags, [Flag::Visible, Flag::RecordsUsage]);
    assert_eq!(icon(&meta_icon, IconSize::Large).unwrap().as_slice(), pixels.as_slice());
    std::fs::remove_dir_all(&root).ok();
}

struct FlipOnSecondPass {
    bytes: Vec<u8>,
    code_end: u64,
    flipped: bool,
}

impl FileRead for FlipOnSecondPass {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let start = offset as usize;
        let rest = self.bytes.get(start..).unwrap_or_default();
        let take = rest.len().min(buffer.len());
        buffer[..take].copy_from_slice(&rest[..take]);
        if self.flipped && start + take == self.bytes.len() && take > 0 {
            buffer[take - 1] ^= 0xAA;
        }
        if offset + take as u64 >= self.code_end {
            self.flipped = true;
        }
        Ok(take)
    }
}

#[test]
fn rejects_tampered_code_in_pass_one_before_writing_and_in_pass_two() {
    let mut tampered = sample_kct_bytes();
    *tampered.last_mut().unwrap() ^= 0x55;
    let mut file = MemFile(tampered);
    let kct = Kct::read_from(&mut file).unwrap();
    let id = 0x0004_0000_0F22_2200;
    let pixels = sample_icon();
    let chain = unsigned_cert_chain();
    let spec = Spec {
        title_id: id,
        version: 2,
        process_name: process_name("gambatte", id),
        product_code: product_code("gambatte", id),
        rom_path: "/roms/gb/Pebble Quest.gb",
        short_title: "Pebble Quest",
        long_title: "Pebble Quest",
        publisher: "Game Boy",
        icon: &pixels,
        banner: None,
        banner_backdrop: [30, 60, 90],
        exefs_logo: None,
        cert_chain: &chain,
    };
    let mut out = Vec::new();
    let err = assemble(&kct, &mut file, &spec, &mut out).unwrap_err();
    assert_eq!(Failure::carried(&err), Some(Failure::HashMismatch));
    assert!(out.is_empty(), "must write zero bytes when Pass 1 fails");

    // Flip one byte only on the second pass.
    let valid = sample_kct_bytes();
    let len = valid.len() as u64;
    let mut flakey = FlipOnSecondPass { bytes: valid, code_end: len, flipped: false };
    let kct = Kct::read_from(&mut flakey).unwrap();
    flakey.flipped = false;
    let mut out = Vec::new();
    let err = assemble(&kct, &mut flakey, &spec, &mut out).unwrap_err();
    assert_eq!(Failure::carried(&err), Some(Failure::HashMismatch));
}

#[test]
fn streams_identically_through_blocks_install_sink_and_matches_total_size() {
    use std::sync::{Arc, Mutex};

    struct CaptureSink {
        writes: Arc<Mutex<Vec<usize>>>,
        data: Arc<Mutex<Vec<u8>>>,
    }
    impl InstallSink for CaptureSink {
        fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
            self.writes.lock().unwrap().push(buffer.len());
            self.data.lock().unwrap().extend_from_slice(buffer);
            Ok(())
        }

        fn finish(self: Box<Self>) -> io::Result<()> {
            Ok(())
        }

        fn cancel(self: Box<Self>) {}
    }

    let kct_bytes = sample_kct_bytes();
    let mut file = MemFile(kct_bytes);
    let kct = Kct::read_from(&mut file).unwrap();
    let id = 0x0004_0000_0F33_3300;
    let pixels = sample_icon();
    let bnr = banner::from_icon(&pixels, [20, 40, 80]);
    let chain = unsigned_cert_chain();
    let spec = Spec {
        title_id: id,
        version: 2,
        process_name: process_name("gambatte", id),
        product_code: product_code("gambatte", id),
        rom_path: "/roms/gb/Clockwork Meadow.gb",
        short_title: "Clockwork Meadow",
        long_title: "Clockwork Meadow",
        publisher: "Game Boy",
        icon: &pixels,
        banner: Some(&bnr),
        banner_backdrop: [20, 40, 80],
        exefs_logo: None,
        cert_chain: &chain,
    };

    let expected_total = total_size(&kct, bnr.len(), 0x4000, 0).unwrap();
    assert!(total_size(&kct, usize::MAX, 0x4000, 0).is_err());
    assert!(ncch_layout(0xFFFF_F000, 0x1000, 0x4000, 0).is_err());
    let mut direct = Vec::new();
    let report = assemble(&kct, &mut file, &spec, &mut direct).unwrap();
    assert_eq!(report.total_bytes, expected_total);

    let writes = Arc::new(Mutex::new(Vec::new()));
    let data = Arc::new(Mutex::new(Vec::new()));
    let capture = Box::new(CaptureSink { writes: writes.clone(), data: data.clone() });
    let mut blocks = Blocks::new(capture);
    let mut sink_writer = SinkWriter(&mut blocks);
    let streamed = assemble(&kct, &mut file, &spec, &mut sink_writer).unwrap();
    Box::new(blocks).finish().unwrap();

    assert_eq!(streamed, report);
    assert_eq!(*data.lock().unwrap(), direct);
    let sizes = writes.lock().unwrap();
    assert!(!sizes.is_empty());
    for &len in &sizes[..sizes.len() - 1] {
        assert_eq!(len, INSTALL_BLOCK);
    }
}

#[test]
fn rejects_unsafe_title_ids_version_mismatch_blank_fields_and_bad_logo() {
    let kct_bytes = sample_kct_bytes();
    let mut file = MemFile(kct_bytes);
    let kct = Kct::read_from(&mut file).unwrap();
    let id = 0x0004_0000_0F12_3400;
    let pixels = sample_icon();
    let chain = unsigned_cert_chain();
    let base = || Spec {
        title_id: id,
        version: kct.header.core_ver,
        process_name: process_name(&kct.meta.core, id),
        product_code: product_code(&kct.meta.core, id),
        rom_path: "/roms/gb/Starlight Harbor.gb",
        short_title: "Starlight Harbor",
        long_title: "Starlight Harbor",
        publisher: "Game Boy",
        icon: &pixels,
        banner: None,
        banner_backdrop: [20, 40, 80],
        exefs_logo: None,
        cert_chain: &chain,
    };

    for bad_id in
        [title_id::OWN, 0x0004_0002_0F12_3400, 0x0004_0000_0005_5D00, 0x0004_0000_0F12_3456, 0x0004_0000_0FF4_0000]
    {
        let mut spec = base();
        spec.title_id = bad_id;
        assert!(assemble(&kct, &mut file, &spec, &mut Vec::new()).is_err(), "{bad_id:016X}");
    }

    for bad_ver in [0u16, 1, 3] {
        let mut spec = base();
        spec.version = bad_ver;
        assert!(assemble(&kct, &mut file, &spec, &mut Vec::new()).is_err(), "ver {bad_ver}");
    }

    let mut blank_proc = base();
    blank_proc.process_name = *b"        ";
    assert!(assemble(&kct, &mut file, &blank_proc, &mut Vec::new()).is_err());

    for bad_code in [*b"                ", *b"CTR-P-GAF1234\0\0\0", *b"CTR-H-\0\0\0\0\0\0\0\0\0\0"] {
        let mut spec = base();
        spec.product_code = bad_code;
        assert!(assemble(&kct, &mut file, &spec, &mut Vec::new()).is_err());
    }

    let huge_logo = vec![0u8; (64 * 1024) + 1];
    let mut bad_logo = base();
    bad_logo.exefs_logo = Some(&huge_logo);
    assert!(assemble(&kct, &mut file, &bad_logo, &mut Vec::new()).is_err());
}

#[test]
fn keeps_ticket_id_stable_across_core_version_updates() {
    let build_for_ver = |ver: u16| -> (u64, Option<u16>) {
        let services = ["APT:U", "fs:USER", "ps:ps"];
        let exheader = sample_exheader(&services, 0x03);
        let meta = valid_meta(ver, "APT:U,fs:USER,ps:ps");
        let kct_bytes =
            build_kct_bytes(ver, FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC, &meta, &exheader, b"code", 16);
        let mut file = MemFile(kct_bytes);
        let kct = Kct::read_from(&mut file).unwrap();
        let id = 0x0004_0000_0F12_3400;
        let pixels = sample_icon();
        let chain = unsigned_cert_chain();
        let spec = Spec {
            title_id: id,
            version: ver,
            process_name: process_name(&kct.meta.core, id),
            product_code: product_code(&kct.meta.core, id),
            rom_path: "/roms/gb/Starlight Harbor.gb",
            short_title: "Starlight Harbor",
            long_title: "Starlight Harbor",
            publisher: "Game Boy",
            icon: &pixels,
            banner: None,
            banner_backdrop: [20, 40, 80],
            exefs_logo: None,
            cert_chain: &chain,
        };
        let mut out = Vec::new();
        assemble(&kct, &mut file, &spec, &mut out).unwrap();
        let header = Header::parse(&out).unwrap();
        let ticket = &out[header.ticket_offset() as usize + 0x140..];
        (u64_be(ticket, 0x90).unwrap(), cia::cia_version(&out))
    };

    let (tik_v2, ver2) = build_for_ver(2);
    let (tik_v3, ver3) = build_for_ver(3);
    assert_eq!((ver2, ver3), (Some(2), Some(3)));
    assert_eq!(tik_v2, tik_v3);
}
