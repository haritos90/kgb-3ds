//! Reinstall save preservation across HTTP PUT, ranged upload and links.

use std::fs;
use std::path::{Path, PathBuf};

use server::config::Settings;
use server::host::{HostSystem, Site};
use server::platform::{Media, Title};
use server::title_id;

use crate::fixture::{Fixture, cia, wait_until};

const GAME: u64 = 0x0004_0000_0005_5D00;
const DSIWARE: u64 = 0x0004_8004_4B4A_4F4A;
const V1: u16 = 0x0400;
const V2: u16 = 0x0800;

fn cia_ver(title: u64, version: u16, content: usize) -> Vec<u8> {
    let mut bytes = cia(title, content);
    bytes[0x221C..0x221E].copy_from_slice(&version.to_be_bytes());
    bytes
}

fn dsiware_cia(title: u64, version: u16, public: u32, content: usize) -> Vec<u8> {
    let mut bytes = cia_ver(title, version, content);
    bytes[0x2180 + 0x5A..0x2180 + 0x68].fill(0);
    bytes[0x2180 + 0x5A..0x2180 + 0x5E].copy_from_slice(&public.to_le_bytes());
    bytes
}

fn temp_dirs(tag: &str) -> (PathBuf, PathBuf) {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/reinstall-loopback").join(tag);
    fs::remove_dir_all(&base).ok();
    let (saves, twl) = (base.join("saves"), base.join("twl"));
    fs::create_dir_all(&saves).unwrap();
    fs::create_dir_all(&twl).unwrap();
    (saves, twl)
}

fn seed_dsiware(system: &HostSystem, twl: &Path, title: u64, version: u16, public: &[u8]) {
    system.add_title(Title {
        id: title,
        media: Some(Media::Nand),
        version,
        name: "Puzzle Blocks".into(),
        ..Title::default()
    });
    let data = twl.join("title/00030004").join(format!("{:08x}", title_id::low(title))).join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("public.sav"), public).unwrap();
}

#[test]
fn http_reinstall_of_sd_game_keeps_save_and_reports_save_field() {
    let (saves, twl) = temp_dirs("sd-kept");
    let mut system = HostSystem::default();
    system.saves = Some(saves.clone());
    system.twl_nand = Some(twl);
    system.add_title(Title {
        id: GAME,
        media: Some(Media::Sd),
        version: V1,
        name: "Lantern Bay".into(),
        ..Title::default()
    });
    let save_dir = saves.join(title_id::hex(GAME).to_string());
    fs::create_dir_all(&save_dir).unwrap();
    fs::write(save_dir.join("slot.bin"), b"kept-over-http").unwrap();
    let fixture = Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, system, None);
    let put = fixture.call("PUT", "/:api/install/game.cia", &[], &cia_ver(GAME, V2, 0x400));
    assert_eq!(put.status, 201, "{}", put.text());
    assert!(put.text().contains(r#""save":"kept""#), "{}", put.text());
    assert_eq!(fs::read(save_dir.join("slot.bin")).unwrap(), b"kept-over-http");
    let recent = fixture.call("GET", "/:api/recent", &[], b"").text().to_string();
    assert!(recent.contains(r#""save":"kept""#), "{recent}");
}

#[test]
fn http_reinstall_of_dsiware_is_never_blocked_and_handles_matching_and_changed_sizes() {
    let (saves, twl) = temp_dirs("dsiware-http");
    let mut system = HostSystem::default();
    system.saves = Some(saves);
    system.twl_nand = Some(twl.clone());
    let old_save = vec![0x42u8; 256];
    seed_dsiware(&system, &twl, DSIWARE, V1, &old_save);
    let fixture = Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, system, None);
    let put_ok = fixture.call("PUT", "/:api/install/blocks.cia", &[], &dsiware_cia(DSIWARE, V1, 256, 0x400));
    assert_eq!(put_ok.status, 201, "{}", put_ok.text());
    assert!(put_ok.text().contains(r#""save":"restored""#), "{}", put_ok.text());
    let sav_path = twl.join("title/00030004").join(format!("{:08x}", title_id::low(DSIWARE))).join("data/public.sav");
    assert_eq!(fs::read(&sav_path).unwrap(), old_save);
    let put_changed = fixture.call("PUT", "/:api/install/blocks-v2.cia", &[], &dsiware_cia(DSIWARE, V2, 512, 0x400));
    assert_eq!(put_changed.status, 201, "{}", put_changed.text());
    assert!(put_changed.text().contains(r#""save":"backup_kept""#), "{}", put_changed.text());
    assert!(put_changed.text().contains(r#""save_backup":"/3ds/kgb/saves/dsiware/"#), "{}", put_changed.text());
    assert_eq!(fs::read(&sav_path).unwrap(), vec![0u8; 512]);
    let recent = fixture.call("GET", "/:api/recent", &[], b"").text().to_string();
    assert!(recent.contains(r#""code":"save_size_changed""#) && recent.contains(r#""state":"warning""#), "{recent}");
}

#[test]
fn cancelled_ranged_dsiware_reinstall_and_link_reinstall_preserve_saves() {
    let (saves, twl) = temp_dirs("dsiware-ranged-link");
    let mut system = HostSystem::default();
    system.saves = Some(saves);
    system.twl_nand = Some(twl.clone());
    let old_save = vec![0x7Au8; 256];
    seed_dsiware(&system, &twl, DSIWARE, V1, &old_save);
    let link_url = "http://192.168.1.20/files/blocks.cia";
    let big = dsiware_cia(DSIWARE, V1, 256, 0x6000);
    system.sites.serve(link_url, Site::Body { bytes: dsiware_cia(DSIWARE, V1, 256, 0x400), length: None });
    let fixture = Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, system, None);
    // Park half of a ranged DSiWare reinstall, then delete.
    let total = big.len();
    let range = format!("bytes 0-{}/{total}", 0x4000 - 1);
    let part = fixture.call("PUT", "/:api/install/part.cia", &[("Content-Range", &range)], &big[..0x4000]);
    assert_eq!(part.status, 202, "{}", part.text());
    let del = fixture.call("DELETE", "/:api/install/part.cia", &[], b"");
    assert_eq!(del.status, 204, "{}", del.text());
    let recent = fixture.call("GET", "/:api/recent", &[], b"").text().to_string();
    assert!(
        recent.contains(r#""save":"backup_kept""#) && recent.contains(r#""save_backup":"/3ds/kgb/saves/dsiware/"#),
        "{recent}"
    );
    // Re-seed and reinstall over a link; save restores.
    seed_dsiware(&fixture.system, &twl, DSIWARE, V1, &old_save);
    let queued = fixture.call("POST", "/:api/install", &[("Content-Type", "text/plain")], link_url.as_bytes());
    assert_eq!(queued.status, 202, "{}", queued.text());
    wait_until(|| fixture.state.installs_ok() == 1 && !fixture.state.is_installing());
    let sav_path = twl.join("title/00030004").join(format!("{:08x}", title_id::low(DSIWARE))).join("data/public.sav");
    assert_eq!(fs::read(&sav_path).unwrap(), old_save);
}

#[test]
fn restarted_ranged_dsiware_reinstall_carries_backup_and_restores_save() {
    let (saves, twl) = temp_dirs("dsiware-ranged-restart");
    let mut system = HostSystem::default();
    system.saves = Some(saves);
    system.twl_nand = Some(twl.clone());
    let old_save = vec![0x6Bu8; 256];
    seed_dsiware(&system, &twl, DSIWARE, V1, &old_save);
    let big = dsiware_cia(DSIWARE, V1, 256, 0x6000);
    let fixture = Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, system, None);
    let range = format!("bytes 0-{}/{}", 0x4000 - 1, big.len());
    let first = fixture.call("PUT", "/:api/install/restart.cia", &[("Content-Range", &range)], &big[..0x4000]);
    assert_eq!(first.status, 202, "{}", first.text());
    let token = first.headers["x-kgb-upload"].clone();
    // Restart from byte 0 before expiry; carried backup still restores.
    let second = fixture.call("PUT", "/:api/install/restart.cia", &[("X-KGB-Upload", &token)], &big);
    assert_eq!(second.status, 201, "{}", second.text());
    assert!(second.text().contains(r#""save":"restored""#), "{}", second.text());
    let sav_path = twl.join("title/00030004").join(format!("{:08x}", title_id::low(DSIWARE))).join("data/public.sav");
    assert_eq!(fs::read(&sav_path).unwrap(), old_save);
}
