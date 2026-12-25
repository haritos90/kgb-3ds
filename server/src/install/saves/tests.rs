//! Save preservation across 3DS SD and DSiWare reinstalls.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::super::Installer;
use super::super::prefix::cia;
use crate::config::Settings;
use crate::failure::Failure;
use crate::host::{HostFs, HostSystem};
use crate::platform::{InstallMode, Installs, Media, Package, Space, Title, Titles};
use crate::pump::Source;
use crate::state::{FinishedInstall, Outcome, SaveNote, State};
use crate::title_id;

mod errands;
mod safety;

const GAME: u64 = 0x0004_0000_0005_5D00;
const UPDATE: u64 = 0x0004_000E_0005_5D00;
const DSIWARE: u64 = 0x0004_8004_4B4A_4F4A;
const V1: u16 = 0x0400;
const V2: u16 = 0x0800;
const BANNER_SAV_BYTES: usize = 0x23C0;
/// The log line of a deleted title that nothing replaced.
const GONE: &str = "INSTALL old.cia: old version no longer installed";

struct Rig {
    root: PathBuf,
    saves: PathBuf,
    twl: PathBuf,
    system: Arc<HostSystem>,
    state: Arc<State>,
    installer: Arc<Installer>,
}

impl Rig {
    fn new(name: &str, space: Option<Space>) -> Rig {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/reinstall-saves-unit").join(name);
        fs::remove_dir_all(&root).ok();
        let (sd, saves, twl) = (root.join("sd"), root.join("saves"), root.join("twl"));
        fs::create_dir_all(&sd).unwrap();
        fs::create_dir_all(&saves).unwrap();
        fs::create_dir_all(&twl).unwrap();
        let mut host_fs = HostFs::new(&sd).unwrap();
        if let Some(space) = space {
            host_fs = host_fs.with_space(space);
        }
        let fs = Arc::new(host_fs);
        let mut system = HostSystem::default();
        system.saves = Some(saves.clone());
        system.twl_nand = Some(twl.clone());
        let system = Arc::new(system);
        let state = State::new(Settings::default());
        let installer = Installer::start(system.clone(), fs, state.clone()).unwrap();
        Rig { root: sd, saves, twl, system, state, installer }
    }

    fn last_install(&self) -> FinishedInstall {
        self.state.finished_installs().pop().expect("a finished install")
    }

    fn logged(&self) -> Vec<String> {
        self.state
            .with_log_since(0, |fresh| fresh.lines.map(|line| line.text(lang::Language::DEFAULT.locale())).collect())
    }

    fn modes(&self) -> Vec<InstallMode> {
        self.system.install_modes.lock().unwrap().clone()
    }

    fn sd_save(&self, title: u64) -> PathBuf {
        self.saves.join(title_id::hex(title).to_string())
    }

    fn twl_data(&self, title: u64) -> PathBuf {
        self.twl.join("title/00030004").join(format!("{:08x}", title_id::low(title))).join("data")
    }

    fn sd_path(&self, virtual_path: &str) -> PathBuf {
        self.root.join(virtual_path.trim_start_matches('/'))
    }
}

/// Builds a minimal CIA with `version`.
fn cia_version(title: u64, version: u16) -> Vec<u8> {
    let mut bytes = cia(title);
    bytes[0x221C..0x221E].copy_from_slice(&version.to_be_bytes());
    bytes
}

/// Builds a DSiWare CIA declaring `public`, `private` and `banner` saves.
fn dsiware_cia(title: u64, version: u16, public: u32, private: u32, has_banner: bool) -> Vec<u8> {
    let mut bytes = cia_version(title, version);
    let body = 0x2180;
    bytes[body + 0x5A..body + 0x5E].copy_from_slice(&public.to_le_bytes());
    bytes[body + 0x5E..body + 0x62].copy_from_slice(&private.to_le_bytes());
    if has_banner {
        bytes[body + 0x66] |= 0x02;
    }
    bytes
}

fn seed_sd_title(rig: &Rig, title: u64, version: u16, save: Option<(&str, &[u8])>) {
    rig.system.add_title(Title {
        id: title,
        media: Some(Media::Sd),
        version,
        name: "Lantern Bay".into(),
        ..Title::default()
    });
    if let Some((file, bytes)) = save {
        let dir = rig.sd_save(title);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(file), bytes).unwrap();
    }
}

fn seed_dsiware_title(rig: &Rig, title: u64, version: u16, files: &[(&str, &[u8])]) {
    rig.system.add_title(Title {
        id: title,
        media: Some(Media::Nand),
        version,
        name: "Puzzle Blocks".into(),
        ..Title::default()
    });
    if !files.is_empty() {
        let data = rig.twl_data(title);
        fs::create_dir_all(&data).unwrap();
        for (name, bytes) in files {
            fs::write(data.join(name), bytes).unwrap();
        }
    }
}

/// Feeds `cut_at` bytes, then stops with `BrokenPipe`.
struct CutSource {
    bytes: Vec<u8>,
    at: usize,
    cut_at: usize,
}

impl io::Read for CutSource {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.at >= self.cut_at {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let end = (self.at + buffer.len()).min(self.cut_at).min(self.bytes.len());
        let n = end - self.at;
        buffer[..n].copy_from_slice(&self.bytes[self.at..end]);
        self.at += n;
        Ok(n)
    }
}

impl Source for CutSource {}

fn backup_file(rig: &Rig, backup_dir: &str, name: &str) -> Vec<u8> {
    fs::read(rig.sd_path(backup_dir).join("save").join(name)).unwrap()
}

fn backup_ini(rig: &Rig, backup_dir: &str) -> String {
    fs::read_to_string(rig.sd_path(backup_dir).join("backup.ini")).unwrap()
}

fn has_backups_under(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some())
}

#[test]
fn sd_same_and_higher_version_overwrite_in_place_and_keep_save() {
    let rig = Rig::new("sd-overwrite", None);
    seed_sd_title(&rig, GAME, V1, Some(("slot.bin", b"progress-v1")));
    for (version, name) in [(V1, "same.cia"), (V2, "update.cia")] {
        let package = cia_version(GAME, version);
        rig.installer.install_from(&mut package.as_slice(), name, package.len() as u64);
        let done = rig.last_install();
        assert_eq!((done.failure, done.warning, done.save, done.save_backup), (None, None, SaveNote::Kept, None));
        assert_eq!(fs::read(rig.sd_save(GAME).join("slot.bin")).unwrap(), b"progress-v1");
    }
    assert_eq!(rig.modes(), [InstallMode::Overwrite, InstallMode::Overwrite]);
    assert_eq!(rig.system.installed_version(GAME, Media::Sd), Some(V2));
    assert!(!has_backups_under(&rig.root.join("3ds/kgb/saves/3ds")));
    assert!(rig.logged().iter().any(|line| line == "INSTALL same.cia: save data kept"));
    assert!(rig.logged().iter().any(|line| line == "INSTALL update.cia: save data kept"));
}

#[test]
fn sd_overwrite_failure_mid_transfer_and_lower_version_keep_old_title_and_save() {
    let rig = Rig::new("sd-overwrite-cut", None);
    seed_sd_title(&rig, GAME, V2, Some(("slot.bin", b"safe-bytes")));
    let mut package = cia_version(GAME, V2);
    package.resize(0x10_000, 0xAA);
    let mut cut = CutSource { bytes: package.clone(), at: 0, cut_at: 0x3000 };
    rig.installer.install_from(&mut cut, "cut.cia", package.len() as u64);
    let cut = rig.last_install();
    assert!(cut.failure.is_some() && !cut.is_old_gone);
    assert_eq!(rig.system.installed_version(GAME, Media::Sd), Some(V2));
    assert_eq!(fs::read(rig.sd_save(GAME).join("slot.bin")).unwrap(), b"safe-bytes");
    // Host fake rejects lower-version Overwrite, keeping old title and save.
    let lower = cia_version(GAME, V1);
    let mut sink = rig.system.begin_install(Package::Cia, GAME, Media::Sd, InstallMode::Overwrite).unwrap();
    sink.write(&lower).unwrap();
    assert_eq!(sink.finish().unwrap_err().kind(), io::ErrorKind::InvalidData);
    assert_eq!(rig.system.installed_version(GAME, Media::Sd), Some(V2));
    assert_eq!(fs::read(rig.sd_save(GAME).join("slot.bin")).unwrap(), b"safe-bytes");
}

#[test]
fn sd_update_and_dlc_overwrite_without_claiming_save_data() {
    let rig = Rig::new("sd-update-overwrite", None);
    rig.system.add_title(Title { id: UPDATE, media: Some(Media::Sd), version: V1, ..Title::default() });
    let package = cia_version(UPDATE, V2);
    rig.installer.install_from(&mut package.as_slice(), "patch.cia", package.len() as u64);
    let done = rig.last_install();
    assert_eq!((done.failure, done.save), (None, SaveNote::None));
    assert_eq!(rig.modes(), [InstallMode::Overwrite]);
}

#[test]
fn sd_downgrade_backs_up_formats_and_restores_save() {
    let rig = Rig::new("sd-downgrade-ok", None);
    seed_sd_title(&rig, GAME, V2, Some(("slot.bin", b"my-save-data")));
    let package = cia_version(GAME, V1);
    rig.installer.install_from(&mut package.as_slice(), "old.cia", package.len() as u64);
    let done = rig.last_install();
    assert_eq!((done.failure, done.warning, done.save, done.save_backup), (None, None, SaveNote::Restored, None));
    assert_eq!(rig.modes(), [InstallMode::Replace]);
    assert_eq!(rig.system.installed_version(GAME, Media::Sd), Some(V1));
    assert_eq!(fs::read(rig.sd_save(GAME).join("slot.bin")).unwrap(), b"my-save-data");
    assert!(rig.logged().iter().any(|line| line == "INSTALL old.cia: save backed up and restored"));
    let backups: Vec<PathBuf> =
        fs::read_dir(rig.root.join("3ds/kgb/saves/3ds")).unwrap().map(|entry| entry.unwrap().path()).collect();
    assert_eq!(backups.len(), 1);
}

#[test]
fn a_title_whose_version_cannot_be_read_counts_as_installed() {
    let rig = Rig::new("version-unread", None);
    seed_sd_title(&rig, GAME, V2, Some(("slot.bin", b"my-save-data")));
    rig.system.fail_version.store(true, Ordering::Release);
    assert!(rig.system.read_version(GAME, Media::Sd).is_err());
    assert_eq!(rig.system.installed_version(GAME, Media::Sd), None);
    let package = cia_version(GAME, V2);
    rig.installer.install_from(&mut package.as_slice(), "same.cia", package.len() as u64);
    let done = rig.last_install();
    assert_eq!((done.failure, done.save), (None, SaveNote::Restored));
    assert_eq!(fs::read(rig.sd_save(GAME).join("slot.bin")).unwrap(), b"my-save-data");
    assert!(has_backups_under(&rig.root.join("3ds/kgb/saves/3ds")));
}

#[test]
fn sd_downgrade_without_save_installs_without_backup() {
    let rig = Rig::new("sd-downgrade-empty", None);
    seed_sd_title(&rig, GAME, V2, None);
    let package = cia_version(GAME, V1);
    rig.installer.install_from(&mut package.as_slice(), "old.cia", package.len() as u64);
    let done = rig.last_install();
    assert_eq!((done.failure, done.warning, done.save), (None, None, SaveNote::None));
    assert!(!has_backups_under(&rig.root.join("3ds/kgb/saves/3ds")));
}

#[test]
fn sd_downgrade_aborts_before_delete_when_backup_cannot_fit() {
    let rig = Rig::new("sd-downgrade-full", Some(Space { free: 64 * 1024, total: 1024 * 1024 }));
    seed_sd_title(&rig, GAME, V2, Some(("slot.bin", b"precious")));
    let package = cia_version(GAME, V1);
    rig.installer.install_from(&mut package.as_slice(), "old.cia", package.len() as u64);
    let done = rig.last_install();
    assert_eq!((done.failure.map(|fault| fault.failure), done.is_old_gone), (Some(Failure::SdFull), false));
    assert!(rig.modes().is_empty(), "old title must never be deleted if backup failed");
    assert_eq!(rig.system.installed_version(GAME, Media::Sd), Some(V2));
    assert_eq!(fs::read(rig.sd_save(GAME).join("slot.bin")).unwrap(), b"precious");
}

#[test]
fn sd_downgrade_keeps_backup_and_warns_when_restore_fails() {
    let rig = Rig::new("sd-downgrade-restore-fail", None);
    seed_sd_title(&rig, GAME, V2, Some(("slot.bin", b"precious")));
    rig.system.fail_format_save.store(true, Ordering::Release);
    let package = cia_version(GAME, V1);
    rig.installer.install_from(&mut package.as_slice(), "old.cia", package.len() as u64);
    let done = rig.last_install();
    assert_eq!(done.outcome(), Outcome::Warning);
    assert_eq!(done.warning.as_ref().map(|fault| fault.failure), Some(Failure::SaveNotRestored));
    assert_eq!(done.save, SaveNote::BackupKept);
    let path = done.save_backup.expect("backup path recorded");
    assert_eq!(backup_file(&rig, &path, "slot.bin"), b"precious");
    assert!(backup_ini(&rig, &path).contains("origin=before-install"));
    assert!(rig.logged().iter().any(|line| line.contains(&path) && line.contains("save not restored")));
}

#[test]
fn sd_downgrade_keeps_backup_when_install_fails_mid_transfer() {
    let rig = Rig::new("sd-downgrade-cut", None);
    seed_sd_title(&rig, GAME, V2, Some(("slot.bin", b"keep-me")));
    let mut package = cia_version(GAME, V1);
    package.resize(0x10_000, 0x55);
    let mut cut = CutSource { bytes: package.clone(), at: 0, cut_at: 0x3000 };
    rig.installer.install_from(&mut cut, "old.cia", package.len() as u64);
    let done = rig.last_install();
    assert!(done.failure.is_some());
    assert_eq!(done.save, SaveNote::BackupKept);
    let path = done.save_backup.expect("backup path recorded on mid-install failure");
    assert_eq!(backup_file(&rig, &path, "slot.bin"), b"keep-me");
    assert!(done.is_old_gone);
    let told = [GONE.to_string(), format!("INSTALL old.cia: save backup kept in {path}")];
    assert!(rig.logged().windows(2).any(|lines| lines == told));
}

#[test]
fn an_install_that_cannot_begin_tells_that_the_old_version_went() {
    let rig = Rig::new("sd-downgrade-unbegun", None);
    seed_sd_title(&rig, GAME, V2, None);
    // A file in the save folder's place: deleting it fails.
    fs::write(rig.sd_save(GAME), b"").unwrap();
    let package = cia_version(GAME, V1);
    rig.installer.install_from(&mut package.as_slice(), "old.cia", package.len() as u64);
    let done = rig.last_install();
    assert!(done.failure.is_some() && done.is_old_gone);
    assert_eq!(rig.system.installed_version(GAME, Media::Sd), None);
    assert!(rig.logged().iter().any(|line| line == GONE));
}

#[test]
fn a_replacing_install_that_ends_well_tells_of_no_loss() {
    let rig = Rig::new("sd-downgrade-quiet", None);
    seed_sd_title(&rig, GAME, V2, None);
    let package = cia_version(GAME, V1);
    rig.installer.install_from(&mut package.as_slice(), "old.cia", package.len() as u64);
    assert!(!rig.last_install().is_old_gone && !rig.logged().iter().any(|line| line == GONE));
}

#[test]
fn dsiware_reinstall_restores_matching_saves_at_same_higher_and_lower_versions() {
    let rig = Rig::new("dsiware-ok", None);
    let public = vec![0x11u8; 256];
    let private = vec![0x22u8; 512];
    let banner = vec![0x33u8; BANNER_SAV_BYTES];
    seed_dsiware_title(
        &rig,
        DSIWARE,
        V2,
        &[("public.sav", &public), ("private.sav", &private), ("banner.sav", &banner)],
    );
    for version in [V2, V2 + 0x10, V1] {
        let package = dsiware_cia(DSIWARE, version, 256, 512, true);
        rig.installer.install_from(&mut package.as_slice(), "blocks.cia", package.len() as u64);
        let done = rig.last_install();
        assert_eq!((done.failure, done.warning, done.save), (None, None, SaveNote::Restored));
        assert_eq!(fs::read(rig.twl_data(DSIWARE).join("public.sav")).unwrap(), public);
        assert_eq!(fs::read(rig.twl_data(DSIWARE).join("private.sav")).unwrap(), private);
        assert_eq!(fs::read(rig.twl_data(DSIWARE).join("banner.sav")).unwrap(), banner);
    }
    let dir = fs::read_dir(rig.root.join("3ds/kgb/saves/dsiware")).unwrap().next().unwrap().unwrap().path();
    let version_dir = fs::read_dir(dir).unwrap().next().unwrap().unwrap().path();
    let ini = fs::read_to_string(version_dir.join("backup.ini")).unwrap();
    assert!(ini.contains("kind=dsiware") && ini.contains("origin=before-install"), "{ini}");
}

#[test]
fn dsiware_size_mismatch_keeps_sd_backup_and_does_not_overwrite() {
    let rig = Rig::new("dsiware-mismatch", None);
    let old_public = vec![0xABu8; 256];
    seed_dsiware_title(&rig, DSIWARE, V1, &[("public.sav", &old_public)]);
    let package = dsiware_cia(DSIWARE, V1, 512, 0, false);
    rig.installer.install_from(&mut package.as_slice(), "blocks.cia", package.len() as u64);
    let done = rig.last_install();
    assert_eq!(done.outcome(), Outcome::Warning);
    assert_eq!(done.warning.as_ref().map(|fault| fault.failure), Some(Failure::SaveSizeChanged));
    assert_eq!(done.save, SaveNote::BackupKept);
    let path = done.save_backup.expect("backup path kept");
    assert_eq!(backup_file(&rig, &path, "public.sav"), old_public);
    assert_eq!(fs::read(rig.twl_data(DSIWARE).join("public.sav")).unwrap(), vec![0u8; 512]);
    assert!(
        rig.logged().iter().any(|line| *line == format!("INSTALL blocks.cia: save size changed, backup in {path}"))
    );
}

#[test]
fn dsiware_zero_save_size_keeps_sd_backup_and_warns() {
    let rig = Rig::new("dsiware-zero", None);
    let old_public = vec![0xCDu8; 256];
    seed_dsiware_title(&rig, DSIWARE, V1, &[("public.sav", &old_public)]);
    let package = dsiware_cia(DSIWARE, V1, 0, 0, false);
    rig.installer.install_from(&mut package.as_slice(), "colliding.cia", package.len() as u64);
    let done = rig.last_install();
    assert_eq!(done.outcome(), Outcome::Warning);
    assert_eq!(done.warning.as_ref().map(|fault| fault.failure), Some(Failure::SaveMissing));
    assert_eq!(done.save, SaveNote::BackupKept);
    let path = done.save_backup.expect("backup path kept");
    assert_eq!(backup_file(&rig, &path, "public.sav"), old_public);
    assert!(!rig.twl_data(DSIWARE).join("public.sav").exists());
    assert!(
        rig.logged()
            .iter()
            .any(|line| *line == format!("INSTALL colliding.cia: new package has no save, backup in {path}"))
    );
}

#[test]
fn dsiware_mid_install_failure_keeps_sd_backup() {
    let rig = Rig::new("dsiware-cut", None);
    let old_public = vec![0xEFu8; 256];
    seed_dsiware_title(&rig, DSIWARE, V1, &[("public.sav", &old_public)]);
    let mut package = dsiware_cia(DSIWARE, V1, 256, 0, false);
    package.resize(0x10_000, 0x77);
    let mut cut = CutSource { bytes: package.clone(), at: 0, cut_at: 0x3000 };
    rig.installer.install_from(&mut cut, "blocks.cia", package.len() as u64);
    let done = rig.last_install();
    assert!(done.failure.is_some());
    assert_eq!(done.save, SaveNote::BackupKept);
    let path = done.save_backup.expect("backup path kept on cancel");
    assert_eq!(backup_file(&rig, &path, "public.sav"), old_public);
    assert!(done.is_old_gone);
    assert!(rig.logged().iter().any(|line| *line == format!("INSTALL blocks.cia: save backup kept in {path}")));
}

#[test]
fn dsiware_backup_failure_aborts_before_deleting_existing_title() {
    let rig = Rig::new("dsiware-backup-fail", None);
    let old_public = vec![0x99u8; 256];
    seed_dsiware_title(&rig, DSIWARE, V1, &[("public.sav", &old_public)]);
    rig.system.fail_twl_nand.store(true, Ordering::Release);
    let package = dsiware_cia(DSIWARE, V1, 256, 0, false);
    rig.installer.install_from(&mut package.as_slice(), "blocks.cia", package.len() as u64);
    let done = rig.last_install();
    assert_eq!((done.failure.map(|fault| fault.failure), done.is_old_gone), (Some(Failure::SaveBackupFailed), false));
    assert!(rig.modes().is_empty(), "old DSiWare must stay intact when backup fails");
    assert_eq!(rig.system.installed_version(DSIWARE, Media::Nand), Some(V1));
    assert_eq!(fs::read(rig.twl_data(DSIWARE).join("public.sav")).unwrap(), old_public);
}
