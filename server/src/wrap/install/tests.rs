mod batch;
mod hardening;
mod mock;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use mock::{FlipOnPass, MockInstalls, large_kct_bytes, temp_fs};
use sha2::{Digest, Sha256};

use super::*;
use crate::bytes::u32_le;
use crate::cia::{self, Header};
use crate::platform::{INSTALL_BLOCK, Media, Package};
use crate::smdh::{Flag, IconSize, details, icon};
use crate::title_id;
use crate::titles::forwarder;
use crate::wrap::cia::unsigned_cert_chain;
use crate::wrap::kct::FLAG_NEW_3DS_ONLY;
use crate::wrap::kct::tests::MemFile;
use crate::wrap::{banner, smdh};

fn sample_request(title_id: u64, mode: InstallMode, is_new_3ds: bool, cert_chain: &[u8]) -> WrapRequest<'_> {
    WrapRequest {
        title_id,
        rom_path: "/roms/gb/Starlight Harbor.gb".to_string(),
        short_name: "Starlight Harbor".to_string(),
        long_name: "Starlight Harbor DX".to_string(),
        publisher: "Game Boy".to_string(),
        icon_rgb8: None,
        system_hint: "gb",
        mode,
        is_new_3ds,
        cert_chain,
    }
}

#[test]
fn streams_cia_through_128kib_blocks_with_zero_temp_files_and_valid_contents() {
    let (root, fs) = temp_fs("stream-replace");
    std::fs::create_dir_all(root.join("roms/gb")).unwrap();
    std::fs::write(root.join("roms/gb/Starlight Harbor.gb"), b"ROM-BYTES").unwrap();

    let kct_bytes = large_kct_bytes(2, 0);
    let mut kct_file = MemFile(kct_bytes);
    let kct = Kct::read_from(&mut kct_file).unwrap();
    let chain = unsigned_cert_chain();
    let id = 0x0004_0000_0F12_3400;
    let req = sample_request(id, InstallMode::Replace, false, &chain);
    let mock = MockInstalls::default();

    let res = install_wrapped(&fs, &mock, &kct, &mut kct_file, &req, &|| false).unwrap();
    assert_eq!(mock.awaits.load(Ordering::SeqCst), 1);
    let calls = mock.snapshot();
    assert_eq!(calls.len(), 1);
    let call = &calls[0];
    assert_eq!(
        (call.package, call.title_id, call.media, call.mode),
        (Package::Cia, id, Media::Sd, InstallMode::Replace)
    );
    assert!(call.finished && !call.cancelled);
    assert!(call.writes.len() >= 2);
    for &chunk in &call.writes[..call.writes.len() - 1] {
        assert_eq!(chunk, INSTALL_BLOCK);
    }
    assert_eq!(call.data.len() as u64, res.total_bytes);
    assert_eq!((res.title_id, res.version), (id, 2));

    // Verify streamed CIA contents and RomFS round-trip cleanly.
    let header = Header::parse(&call.data).unwrap();
    assert_eq!(header.total(), res.total_bytes);
    assert_eq!((cia::cia_title(&call.data), cia::cia_version(&call.data)), (Some(id), Some(2)));
    let ncch_at = header.content_offset() as usize;
    let ncch = &call.data[ncch_at..ncch_at + header.content as usize];
    assert_eq!(Sha256::digest(ncch).as_slice(), res.ncch_sha256.as_slice());
    let exefs_at = (u32_le(ncch, 0x1A0).unwrap() as usize) * 0x200;
    let bnr_off = u32_le(ncch, exefs_at + 24).unwrap() as usize;
    let bnr_len = u32_le(ncch, exefs_at + 28).unwrap() as usize;
    let bnr = &ncch[exefs_at + 0x200 + bnr_off..exefs_at + 0x200 + bnr_off + bnr_len];
    let cwav_at = u32_le(bnr, 0x84).unwrap() as usize;
    assert!(bnr_len <= banner::MAX_BANNER_BYTES && cwav_at % 16 == 0 && &bnr[cwav_at..cwav_at + 4] == b"CWAV");
    assert!(banner::unpack_common_cgfx(bnr).is_ok());

    let romfs_at = (u32_le(ncch, 0x1B0).unwrap() as usize) * 0x200;
    let level3 = ncch[romfs_at + 0x1000..].to_vec();
    let probed = forwarder::from_romfs(Box::new(MemFile(level3))).unwrap().unwrap();
    assert_eq!(probed.path, "/roms/gb/Starlight Harbor.gb");
    assert_eq!(
        probed.runner,
        crate::platform::Runner::Core(crate::platform::CoreInfo {
            key: "gambatte".into(),
            version: Some(2),
            mode: crate::platform::CoreMode::Own,
        })
    );

    // No staged CIA files created on SD.
    let entries: Vec<_> = std::fs::read_dir(&root).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(entries, ["roms"]);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn uses_overwrite_mode_and_supports_custom_or_fallback_icons() {
    let (root, fs) = temp_fs("overwrite-icons");
    std::fs::create_dir_all(root.join("roms/gb")).unwrap();
    std::fs::write(root.join("roms/gb/Starlight Harbor.gb"), b"ROM").unwrap();

    // Fallback icon is deterministic, heap-built, and makes valid CBMD.
    let icon_a = fallback_icon_rgb8("gb", "Starlight Harbor");
    let icon_b = fallback_icon_rgb8("gb", "Starlight Harbor");
    let icon_snes = fallback_icon_rgb8("snes", "Starlight Harbor");
    assert_eq!(icon_a.len(), ICON_RGB8_BYTES);
    assert_eq!(icon_a, icon_b);
    assert_ne!(icon_a, icon_snes);
    assert_eq!(fallback_icon_rgb8("", "").len(), ICON_RGB8_BYTES);

    let custom_rgb: Vec<u8> = (0..ICON_RGB8_BYTES).map(|i| ((i * 7) % 256) as u8).collect();
    let kct_bytes = large_kct_bytes(3, 0);
    let mut kct_file = MemFile(kct_bytes);
    let kct = Kct::read_from(&mut kct_file).unwrap();
    let chain = unsigned_cert_chain();
    let id = 0x0004_0000_0F22_2200;
    let mut req = sample_request(id, InstallMode::Overwrite, true, &chain);
    req.icon_rgb8 = Some(&custom_rgb);
    let mock = MockInstalls::default();

    install_wrapped(&fs, &mock, &kct, &mut kct_file, &req, &|| false).unwrap();
    let calls = mock.snapshot();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].mode, InstallMode::Overwrite);

    // Custom RGB888 icon round-trips through CIA Meta SMDH.
    let header = Header::parse(&calls[0].data).unwrap();
    let meta_at = cia::align64(header.content_offset() + header.content) as usize;
    let smdh_bytes = &calls[0].data[meta_at + 0x400..meta_at + 0x400 + smdh::SIZE];
    let info = details(smdh_bytes, 1).unwrap();
    assert_eq!(info.short_name, "Starlight Harbor");
    assert_eq!(info.flags, [Flag::Visible, Flag::RecordsUsage]);
    let large = icon(smdh_bytes, IconSize::Large).unwrap();
    let expected_first = ((u16::from(custom_rgb[0]) >> 3) << 11)
        | ((u16::from(custom_rgb[1]) >> 2) << 5)
        | (u16::from(custom_rgb[2]) >> 3);
    assert_eq!(large[0], expected_first);

    // Banner unpacks as valid CGFX within size cap.
    let ncch_at = header.content_offset() as usize;
    let ncch = &calls[0].data[ncch_at..ncch_at + header.content as usize];
    let exefs_at = (u32_le(ncch, 0x1A0).unwrap() as usize) * 0x200;
    let bnr_off = u32_le(ncch, exefs_at + 24).unwrap() as usize;
    let bnr_len = u32_le(ncch, exefs_at + 28).unwrap() as usize;
    assert!(bnr_len <= banner::MAX_BANNER_BYTES);
    assert!(
        banner::unpack_common_cgfx(&ncch[exefs_at + 0x200 + bnr_off..exefs_at + 0x200 + bnr_off + bnr_len]).is_ok()
    );

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn fails_closed_before_opening_am_on_invalid_inputs_or_hardware() {
    let (root, fs) = temp_fs("fail-closed");
    std::fs::create_dir_all(root.join("roms/gb")).unwrap();
    std::fs::write(root.join("roms/gb/Starlight Harbor.gb"), b"ROM").unwrap();
    std::fs::create_dir_all(root.join("roms/folder")).unwrap();

    let mut kct_o3ds_file = MemFile(large_kct_bytes(2, 0));
    let kct_o3ds = Kct::read_from(&mut kct_o3ds_file).unwrap();
    let mut kct_n3ds_file = MemFile(large_kct_bytes(2, FLAG_NEW_3DS_ONLY));
    let kct_n3ds = Kct::read_from(&mut kct_n3ds_file).unwrap();

    let chain = unsigned_cert_chain();
    let id = 0x0004_0000_0F12_3400;
    let mock = MockInstalls::default();

    let bad_id = sample_request(title_id::OWN, InstallMode::Replace, true, &chain);
    assert_eq!(
        install_wrapped(&fs, &mock, &kct_o3ds, &mut kct_o3ds_file, &bad_id, &|| false),
        Err(Failure::InvalidTitleId)
    );

    let old_hw = sample_request(id, InstallMode::Replace, false, &chain);
    assert_eq!(
        install_wrapped(&fs, &mock, &kct_n3ds, &mut kct_n3ds_file, &old_hw, &|| false),
        Err(Failure::NeedsNewConsole)
    );

    let mut missing_rom = sample_request(id, InstallMode::Replace, true, &chain);
    missing_rom.rom_path = "/roms/gb/missing.gb".to_string();
    assert_eq!(
        install_wrapped(&fs, &mock, &kct_o3ds, &mut kct_o3ds_file, &missing_rom, &|| false),
        Err(Failure::NotFound)
    );

    let mut folder_rom = sample_request(id, InstallMode::Replace, true, &chain);
    folder_rom.rom_path = "/roms/folder".to_string();
    assert_eq!(
        install_wrapped(&fs, &mock, &kct_o3ds, &mut kct_o3ds_file, &folder_rom, &|| false),
        Err(Failure::NotAFile)
    );

    let mut bad_icon = sample_request(id, InstallMode::Replace, true, &chain);
    bad_icon.icon_rgb8 = Some(&[1, 2, 3]);
    assert_eq!(
        install_wrapped(&fs, &mock, &kct_o3ds, &mut kct_o3ds_file, &bad_icon, &|| false),
        Err(Failure::InvalidRequest)
    );

    let bad_certs = sample_request(id, InstallMode::Replace, true, &[0u8; 32]);
    assert_eq!(
        install_wrapped(&fs, &mock, &kct_o3ds, &mut kct_o3ds_file, &bad_certs, &|| false),
        Err(Failure::CertificatesMissing)
    );

    let ok_req = sample_request(id, InstallMode::Replace, true, &chain);
    assert_eq!(install_wrapped(&fs, &mock, &kct_o3ds, &mut kct_o3ds_file, &ok_req, &|| true), Err(Failure::Cancelled));
    *mock.await_error.lock().unwrap() = Some(io::ErrorKind::Interrupted);
    assert_eq!(install_wrapped(&fs, &mock, &kct_o3ds, &mut kct_o3ds_file, &ok_req, &|| false), Err(Failure::Failed));
    *mock.await_error.lock().unwrap() = None;

    assert!(mock.snapshot().is_empty(), "AM must never be opened on pre-check failures");

    // New-3DS-only KCT succeeds on New 3DS with New3dsOnly SMDH flag.
    let ok_n3ds = sample_request(id, InstallMode::Replace, true, &chain);
    install_wrapped(&fs, &mock, &kct_n3ds, &mut kct_n3ds_file, &ok_n3ds, &|| false).unwrap();
    let calls = mock.snapshot();
    let header = Header::parse(&calls[0].data).unwrap();
    let meta_at = cia::align64(header.content_offset() + header.content) as usize;
    let info = details(&calls[0].data[meta_at + 0x400..meta_at + 0x400 + smdh::SIZE], 1).unwrap();
    assert_eq!(info.flags, [Flag::Visible, Flag::RecordsUsage, Flag::New3dsOnly]);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn cancels_and_never_finishes_sink_on_toctou_write_error_or_mid_stream_stop() {
    let (root, fs) = temp_fs("sink-cancel");
    std::fs::create_dir_all(root.join("roms/gb")).unwrap();
    std::fs::write(root.join("roms/gb/Starlight Harbor.gb"), b"ROM").unwrap();

    let chain = unsigned_cert_chain();
    let id = 0x0004_0000_0F12_3400;
    let req = sample_request(id, InstallMode::Replace, true, &chain);

    // Pass-2 TOCTOU hash mismatch cancels sink after partial writes.
    let valid = large_kct_bytes(2, 0);
    let end = valid.len() as u64;
    let kct = Kct::read_from(&mut MemFile(valid.clone())).unwrap();
    let mut flakey_p2 = FlipOnPass { bytes: valid.clone(), code_end: end, passes_done: 0, target_pass: 3 };
    let mock_toctou = MockInstalls::default();
    assert_eq!(install_wrapped(&fs, &mock_toctou, &kct, &mut flakey_p2, &req, &|| false), Err(Failure::HashMismatch));
    let calls = mock_toctou.snapshot();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].cancelled && !calls[0].finished && !calls[0].writes.is_empty());

    // Pass-1 TOCTOU after pre-verify cancels sink with zero writes.
    let mut flakey_p1 = FlipOnPass { bytes: valid.clone(), code_end: end, passes_done: 0, target_pass: 2 };
    let mock_p1 = MockInstalls::default();
    assert_eq!(install_wrapped(&fs, &mock_p1, &kct, &mut flakey_p1, &req, &|| false), Err(Failure::HashMismatch));
    let calls = mock_p1.snapshot();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].cancelled && !calls[0].finished && calls[0].writes.is_empty());

    // Pre-corrupted code fails closed before opening AM.
    let mut bad_pre = valid.clone();
    *bad_pre.last_mut().unwrap() ^= 0x55;
    let mut file_pre = MemFile(bad_pre);
    let kct_pre = Kct::read_from(&mut file_pre).unwrap();
    let mock_pre = MockInstalls::default();
    assert_eq!(install_wrapped(&fs, &mock_pre, &kct_pre, &mut file_pre, &req, &|| false), Err(Failure::HashMismatch));
    assert!(mock_pre.snapshot().is_empty());

    // Sink write error cancels sink and never calls finish.
    let mut file_err = MemFile(valid.clone());
    let mock_err = MockInstalls::default();
    mock_err.fail_write_on_call.store(1, Ordering::SeqCst);
    *mock_err.fail_write_kind.lock().unwrap() = Some(io::ErrorKind::StorageFull);
    assert_eq!(install_wrapped(&fs, &mock_err, &kct, &mut file_err, &req, &|| false), Err(Failure::StorageFull));
    let calls = mock_err.snapshot();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].cancelled && !calls[0].finished);

    // Mid-stream cancellation cancels sink and never calls finish.
    let mut file_stop = MemFile(valid);
    let stop_flag = Arc::new(AtomicBool::new(false));
    let mock_stop = MockInstalls::default();
    *mock_stop.stop_after_write_call.lock().unwrap() = Some((1, stop_flag.clone()));
    let check_stop = || stop_flag.load(Ordering::SeqCst);
    assert_eq!(install_wrapped(&fs, &mock_stop, &kct, &mut file_stop, &req, &check_stop), Err(Failure::Cancelled));
    let calls = mock_stop.snapshot();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].cancelled && !calls[0].finished);

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn progress_callback_tracks_monotonic_bytes_to_total() {
    let (root, fs) = temp_fs("stream-progress");
    std::fs::create_dir_all(root.join("roms/gb")).unwrap();
    std::fs::write(root.join("roms/gb/Starlight Harbor.gb"), b"ROM-BYTES").unwrap();

    let mut kct_file = MemFile(large_kct_bytes(3, 0));
    let kct = Kct::read_from(&mut kct_file).unwrap();
    let chain = unsigned_cert_chain();
    let req = sample_request(0x0004_0000_0F12_3500, InstallMode::Replace, false, &chain);
    let mock = MockInstalls::default();
    let seen = std::sync::Mutex::new(Vec::<(u64, u64)>::new());
    let on_progress = |done: u64, total: u64| seen.lock().unwrap().push((done, total));

    let res = install_wrapped_with_progress(&fs, &mock, &kct, &mut kct_file, &req, &|| false, &on_progress).unwrap();
    let steps = seen.into_inner().unwrap();
    assert!(steps.len() >= 2);
    assert_eq!(steps.first().copied(), Some((0, res.total_bytes)));
    assert_eq!(steps.last().copied(), Some((res.total_bytes, res.total_bytes)));
    assert!(steps.windows(2).all(|pair| pair[0].0 <= pair[1].0 && pair[0].1 == pair[1].1));

    std::fs::remove_dir_all(&root).ok();
}
