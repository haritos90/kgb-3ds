//! Data-safety, path-limit, torn-restore and NAND-guard tests.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::{DSIWARE, GAME, Rig, V1, V2, backup_file, cia_version, dsiware_cia, seed_dsiware_title, seed_sd_title};
use crate::config::Settings;
use crate::failure::Failure;
use crate::host::{HostFs, HostSystem};
use crate::install::Installer;
use crate::platform::{Media, Titles};
use crate::state::{Outcome, SaveNote, State};
use crate::title_id;

#[test]
fn truncated_cia_between_title_and_version_never_deletes_installed_game_or_save() {
    let rig = Rig::new("truncated-no-version", None);
    seed_sd_title(&rig, GAME, V2, Some(("slot.bin", b"irreplaceable-save")));
    let truncated = cia_version(GAME, V2)[..0x21E0].to_vec();
    rig.installer.install_from(&mut truncated.as_slice(), "cut.cia", truncated.len() as u64);
    let done = rig.last_install();
    assert_eq!(done.failure.map(|fault| fault.failure), Some(Failure::InvalidCiaHeader));
    assert!(rig.modes().is_empty(), "truncated CIA must never invoke begin_install");
    assert_eq!(rig.system.installed_version(GAME, Media::Sd), Some(V2));
    assert_eq!(fs::read(rig.sd_save(GAME).join("slot.bin")).unwrap(), b"irreplaceable-save");
}

#[test]
fn an_install_refused_behind_the_home_menu_touches_nothing() {
    let rig = Rig::new("behind-home", None);
    seed_sd_title(&rig, GAME, V2, Some(("slot.bin", b"precious")));
    rig.system.is_behind_home.store(true, Ordering::Release);
    let package = cia_version(GAME, V1);
    rig.installer.install_from(&mut package.as_slice(), "old.cia", package.len() as u64);
    let done = rig.last_install();
    assert_eq!(done.failure.map(|fault| fault.failure), Some(Failure::AppInBackground));
    assert!(!done.is_old_gone && done.save_backup.is_none() && rig.modes().is_empty());
    assert_eq!(rig.system.installed_version(GAME, Media::Sd), Some(V2));
    assert!(!rig.root.join("3ds/kgb/saves/3ds").exists(), "no backup is left");
    rig.system.is_behind_home.store(false, Ordering::Release);
    rig.installer.install_from(&mut package.as_slice(), "old.cia", package.len() as u64);
    assert_eq!(rig.last_install().failure, None);
}

#[test]
fn dsiware_partial_size_mismatch_or_missing_writes_no_file_to_twl_nand() {
    let rig = Rig::new("dsiware-no-torn", None);
    let old_public = vec![0x11u8; 256];
    let old_private = vec![0x22u8; 512];
    seed_dsiware_title(&rig, DSIWARE, V1, &[("public.sav", &old_public), ("private.sav", &old_private)]);
    // public.sav matches, private.sav grows: neither may overwrite.
    let changed = dsiware_cia(DSIWARE, V1, 256, 1024, false);
    rig.installer.install_from(&mut changed.as_slice(), "blocks.cia", changed.len() as u64);
    let done = rig.last_install();
    assert_eq!(done.outcome(), Outcome::Warning);
    assert_eq!(done.warning.as_ref().map(|fault| fault.failure), Some(Failure::SaveSizeChanged));
    let path = done.save_backup.expect("backup path kept");
    assert_eq!(backup_file(&rig, &path, "public.sav"), old_public);
    assert_eq!(backup_file(&rig, &path, "private.sav"), old_private);
    assert_eq!(fs::read(rig.twl_data(DSIWARE).join("public.sav")).unwrap(), vec![0u8; 256]);
    assert_eq!(fs::read(rig.twl_data(DSIWARE).join("private.sav")).unwrap(), vec![0u8; 1024]);
    // public.sav matches, private.sav missing: neither may overwrite.
    seed_dsiware_title(&rig, DSIWARE, V1, &[("public.sav", &old_public), ("private.sav", &old_private)]);
    let missing = dsiware_cia(DSIWARE, V1, 256, 0, false);
    rig.installer.install_from(&mut missing.as_slice(), "blocks2.cia", missing.len() as u64);
    let done2 = rig.last_install();
    assert_eq!(done2.warning.as_ref().map(|fault| fault.failure), Some(Failure::SaveMissing));
    assert_eq!(fs::read(rig.twl_data(DSIWARE).join("public.sav")).unwrap(), vec![0u8; 256]);
    assert!(!rig.twl_data(DSIWARE).join("private.sav").exists());
}

#[test]
fn long_package_name_stays_within_3ds_255_utf16_path_limit() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/reinstall-saves-unit/path-limit");
    fs::remove_dir_all(&root).ok();
    let (sd, saves, twl) = (root.join("sd"), root.join("saves"), root.join("twl"));
    fs::create_dir_all(&sd).unwrap();
    fs::create_dir_all(&saves).unwrap();
    fs::create_dir_all(&twl).unwrap();
    let host_fs = Arc::new(HostFs::new(&sd).unwrap().with_path_units(255));
    let mut system = HostSystem::default();
    system.saves = Some(saves.clone());
    system.twl_nand = Some(twl.clone());
    // Empty title names force fallback to the long `.cia` filename.
    system.add_title(crate::platform::Title {
        id: DSIWARE,
        media: Some(Media::Nand),
        version: V1,
        ..Default::default()
    });
    system.add_title(crate::platform::Title { id: GAME, media: Some(Media::Sd), version: V2, ..Default::default() });
    let twl_data = twl.join("title/00030004").join(format!("{:08x}", title_id::low(DSIWARE))).join("data");
    fs::create_dir_all(&twl_data).unwrap();
    let old_pub = vec![0x5Au8; 256];
    fs::write(twl_data.join("public.sav"), &old_pub).unwrap();
    let sd_save = saves.join(title_id::hex(GAME).to_string());
    fs::create_dir_all(&sd_save).unwrap();
    fs::write(sd_save.join("slot.bin"), b"deep-save").unwrap();
    let system = Arc::new(system);
    let state = State::new(Settings::default());
    let installer = Installer::start(system.clone(), host_fs, state.clone()).unwrap();
    let long_name = format!("{}.cia", "A".repeat(215));
    let dsi_pkg = dsiware_cia(DSIWARE, V1, 256, 0, false);
    installer.install_from(&mut dsi_pkg.as_slice(), &long_name, dsi_pkg.len() as u64);
    let dsi_done = state.finished_installs().pop().unwrap();
    assert_eq!((dsi_done.failure, dsi_done.warning, dsi_done.save), (None, None, SaveNote::Restored));
    assert_eq!(fs::read(twl_data.join("public.sav")).unwrap(), old_pub);
    let sd_pkg = cia_version(GAME, V1);
    installer.install_from(&mut sd_pkg.as_slice(), &long_name, sd_pkg.len() as u64);
    let sd_done = state.finished_installs().pop().unwrap();
    assert_eq!((sd_done.failure, sd_done.warning, sd_done.save), (None, None, SaveNote::Restored));
    assert_eq!(fs::read(sd_save.join("slot.bin")).unwrap(), b"deep-save");
}

#[test]
fn dsiware_nand_helpers_refuse_system_twl_titles_and_arbitrary_paths() {
    use std::io;

    use crate::install::saves::twl_data_dir;
    use crate::saves::write_dsiware_file;
    use crate::storage::Storage;

    assert_eq!(twl_data_dir(0x0004_8005_4238_3841), None);
    assert_eq!(twl_data_dir(0x0004_800F_484E_4841), None);
    assert_eq!(twl_data_dir(GAME), None);
    assert_eq!(twl_data_dir(DSIWARE).as_deref(), Some("/:twlnand/title/00030004/4b4a4f4a/data"));
    let rig = Rig::new("nand-allowlist", None);
    fs::write(rig.root.join("src.sav"), b"data").unwrap();
    let sd = HostFs::new(&rig.root).unwrap();
    let twl = HostFs::new(&rig.twl).unwrap().on(Storage::TwlNand);
    for bad in [
        "/:twlnand/title/00030005/42383841/data/public.sav",
        "/:twlnand/title/00030004/4B4A4F4A/data/public.sav",
        "/:twlnand/title/00030004/4b4a4f4a/data/other.sav",
        "/:twlnand/title/00030004/4b4a4f4a/content/00000000.app",
        "/:twlnand/title/00030004/4b4a4f4a/data/../public.sav",
        "/:ctrnand/title/00030004/4b4a4f4a/data/public.sav",
    ] {
        let err = write_dsiware_file(&sd, &twl, "/src.sav", bad, 4).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{bad}");
    }
}
