//! Tests for Core templates updates UI and batch updater.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::config::{AppUpdates, Settings};
use server::host::Site;
use server::lock::LockExt;
use server::platform::{CoreMode, FileRead, Fs, InstallMode, Media, Named};
use server::state::{Finished, JobEnd, Kind, Subject};
use server::titles::kept::Build;
use server::titles::listing::{Details, TitleSource};
use server::titles::read_all;
use server::wrap::cia::unsigned_cert_chain;
use server::wrap::romfs;
use ui::model::{Icon, Key as Button, Tone, Touch};

use super::*;
use crate::platform::Platform;
use crate::tests::cores::{CORES_TEST_URL, build_kct, cores_pubkey, manifest_row, serve_core_files, signed_manifest};

pub(super) const WRAP_GB_1: u64 = 0x0004_0000_0F11_0100;
pub(super) const WRAP_GB_2: u64 = 0x0004_0000_0F11_0200;
const WRAP_GB_OK: u64 = 0x0004_0000_0F11_0300;
const WRAP_SNES: u64 = 0x0004_0000_0F11_0400;
const WRAP_SHARED: u64 = 0x0004_0000_0F11_0500;

pub(super) struct WrapperSpec {
    pub(super) id: u64,
    pub(super) rom_path: String,
    pub(super) core: String,
    pub(super) core_ver: Option<u16>,
    pub(super) mode: CoreMode,
    pub(super) short_name: String,
    pub(super) long_name: String,
    pub(super) publisher: String,
}

struct WrapperShelf(Vec<WrapperSpec>);

struct MemRead(Vec<u8>);

impl FileRead for MemRead {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let rest = self.0.get(start..).unwrap_or_default();
        let take = rest.len().min(buffer.len());
        buffer[..take].copy_from_slice(&rest[..take]);
        Ok(take)
    }
}

impl TitleSource for WrapperShelf {
    fn builds(&self, media: Media) -> io::Result<Vec<Build>> {
        if media != Media::Sd {
            return Ok(Vec::new());
        }
        Ok(self.0.iter().map(|spec| Build { id: spec.id, media: Media::Sd, version: 0, size: 4096 }).collect())
    }

    fn build(&self, id: u64, media: Media) -> io::Result<Option<Build>> {
        Ok((media == Media::Sd && self.0.iter().any(|spec| spec.id == id)).then_some(Build {
            id,
            media: Media::Sd,
            version: 0,
            size: 4096,
        }))
    }

    fn named(&self, build: &Build) -> io::Result<Named> {
        let spec = self.0.iter().find(|item| item.id == build.id).ok_or(io::ErrorKind::NotFound)?;
        Ok(Named {
            name: spec.short_name.clone(),
            full_name: Some(spec.long_name.clone()),
            publisher: spec.publisher.clone(),
            ..Named::default()
        })
    }

    fn details(&self, _build: &Build) -> Details {
        Details::default()
    }

    fn romfs(&self, build: &Build) -> io::Result<Box<dyn FileRead>> {
        let spec = self.0.iter().find(|item| item.id == build.id).ok_or(io::ErrorKind::NotFound)?;
        let path_txt = romfs::format_path_txt(&spec.rom_path)?;
        let mode = match spec.mode {
            CoreMode::Own => "own",
            CoreMode::Shared => "shared",
        };
        let core_txt = match spec.core_ver {
            Some(ver) => format!("schema=1\ncore={}\nmode={mode}\ncore_ver={ver}\n", spec.core),
            None => format!("schema=1\ncore={}\nmode={mode}\n", spec.core),
        };
        let image = romfs::build(&[("kgb-core.txt", core_txt.as_bytes()), ("path.txt", path_txt.as_bytes())])?;
        Ok(Box::new(MemRead(image.bytes[image.data_offset..].to_vec())))
    }
}

pub(super) fn seed_rom(sd: &dyn Fs, path: &str) {
    sd.mkdirs(server::paths::parent(path)).unwrap();
    sd.write_all(path, b"ROM-BYTES").unwrap();
}

pub(super) fn load_wrappers(bench: &Bench, specs: Vec<WrapperSpec>) {
    let shelf = WrapperShelf(specs);
    let listing = bench.fake.listing();
    listing.list(&shelf, Some(bench.app.sd.as_ref())).unwrap();
    read_all(listing, &shelf, Some(bench.app.sd.as_ref()), None);
    listing.check_games(Some(bench.app.sd.as_ref()));
    listing.with_now(|titles| {
        for title in titles {
            bench.fake.host.add_title(title.clone());
        }
    });
}

pub(super) fn keyed_bench(name: &str, is_new_3ds: bool) -> Bench {
    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() };
    let mut fake = Fake::installed(OWN, full_site(server::VERSION, &other()));
    fake.is_new_3ds = is_new_3ds;
    let mut bench = Bench::on_console(name, &settings, fake);
    bench.app = bench.app.with_core_source(CORES_TEST_URL, Some(cores_pubkey()));
    bench
}

pub(super) fn goto_cores_row(bench: &mut Bench) {
    open_updates(bench);
    for _ in 0..3 {
        bench.press(Button::Down);
    }
}

pub(super) fn wait_cores_free(bench: &mut Bench) {
    wait_until(
        || {
            bench.app.core_updates.settle();
            bench.screens();
            bench.app.core_updates.is_free()
        },
        "core_updates settled",
    );
}

#[test]
fn unkeyed_core_templates_row_is_disabled_and_quiet_on_a_and_x() {
    let prod = crate::nav::CoreSourceConfig::production();
    assert_eq!(prod.base_url, server::wrap::sync::CORES_BASE_URL);
    assert_eq!(prod.pubkey, Some(server::signature::CORES_KEY));
    assert!(prod.sync().unwrap().is_some());

    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() };
    let mut bench = bench_with("cores-unkeyed", &settings, full_site(server::VERSION, &other()));
    bench.app = bench.app.with_core_source(CORES_TEST_URL, None);
    assert!(bench.app.core_source.sync().unwrap().is_none());
    online(&bench);
    goto_cores_row(&mut bench);
    let row = menu(&mut bench).rows.rows.into_iter().find(|row| row.name == "Core templates").unwrap();
    assert_eq!((row.value.as_str(), row.tone, row.is_enabled), ("Unavailable", Tone::Muted, false));
    assert_eq!(a_hint(&mut bench), None);
    bench.press(Button::A);
    assert!(bench.toast().is_none());
    assert!(bench.fake.host.sites.asked().is_empty());
    bench.press(Button::X);
    assert!(bench.app.core_updates.is_free());
    assert!(!bench.fake.host.sites.asked().iter().any(|url| url.starts_with(CORES_TEST_URL)));
}

#[test]
fn keyed_core_check_reads_zero_sd_on_open_handles_offline_and_shows_up_to_date() {
    let inner = crate::tests::card("cores-keyed-check");
    let reads = Arc::new(AtomicUsize::new(0));
    let counting = Arc::new(CountingFs { inner, reads: reads.clone() });
    let fake = Arc::new(Fake::installed(OWN, full_site(server::VERSION, &other())));
    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() };
    let app = App::trusting(fake.clone(), counting, trusted()).with_core_source(CORES_TEST_URL, Some(cores_pubkey()));
    app.update_settings(|current| *current = settings);
    let mut bench = Bench::with(app, fake);
    bench.read_titles(&[]);

    bench.tap(Touch::Tab(Tab::System));
    bench.screens();
    reads.store(0, Ordering::Relaxed);
    bench.press(Button::A);
    for _ in 0..3 {
        bench.press(Button::Down);
    }
    assert_eq!(reads.load(Ordering::Relaxed), 0, "opening Updates reads nothing from SD");
    assert_eq!(shown_on(&mut bench, "Core templates"), ("Never checked".into(), Tone::Muted));
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Check"));

    // Offline check fails cleanly with NoWifi and toasts once.
    bench.press(Button::A);
    assert_eq!(bench.toast().as_deref(), Some("Core templates not checked: no Wi-Fi"));
    assert_eq!(shown_on(&mut bench, "Core templates"), ("No Wi-Fi".into(), Tone::Warn));
    assert_eq!(fact(&readings(&mut bench), "Core templates").tone, Tone::Warn);

    // Online check reports up to date without reading icons.
    let gb = build_kct("gambatte", 2, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(1_800_001_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc")]);
    serve_core_files(&bench.fake, tsv, sig, &[("gambatte.kct", gb.bytes)]);
    online(&bench);
    bench.press(Button::A);
    wait_cores_free(&mut bench);
    assert!(shown_on(&mut bench, "Core templates").0.starts_with("Up to date · "));
    assert_eq!(shown_on(&mut bench, "Core templates").1, Tone::Muted);
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Check"));
    assert!(bench.fake.wraps.icon_reads.locked().is_empty(), "check never reads large icons");

    // X (Check all) also checks Core templates when keyed.
    let before = bench.fake.host.sites.asked().len();
    bench.press(Button::X);
    wait_cores_free(&mut bench);
    assert!(
        bench.fake.host.sites.asked()[before..].iter().any(|url| url.starts_with(CORES_TEST_URL)),
        "X Check all refreshes cores"
    );
}

pub(super) fn wrapper_spec(
    id: u64,
    rom_path: &str,
    core: &str,
    core_ver: Option<u16>,
    mode: CoreMode,
    name: &str,
    publisher: &str,
) -> WrapperSpec {
    WrapperSpec {
        id,
        rom_path: rom_path.into(),
        core: core.into(),
        core_ver,
        mode,
        short_name: name.into(),
        long_name: name.into(),
        publisher: publisher.into(),
    }
}

#[test]
fn outdated_wrappers_show_breakdown_and_batch_update_preserves_icons_in_place() {
    let mut bench = keyed_bench("cores-batch-update", true);
    *bench.fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());

    let (rom_gb1, rom_gb2, rom_gb3) =
        ("/roms/gb/Starlight Harbor.gb", "/roms/gb/Harbor Nights.gb", "/roms/gb/Current Tide.gb");
    let (rom_snes, rom_shared) = ("/roms/snes/Lantern Quest.sfc", "/roms/gb/Shared Echo.gb");
    for path in [rom_gb1, rom_gb2, rom_gb3, rom_snes, rom_shared] {
        seed_rom(bench.app.sd.as_ref(), path);
    }

    let sample_icon: Icon = Arc::from(vec![0xF800u16; 48 * 48]);
    bench.fake.wraps.large_icons.locked().extend([
        (WRAP_GB_1, sample_icon.clone()),
        (WRAP_GB_2, sample_icon.clone()),
        (WRAP_SNES, sample_icon),
    ]);

    load_wrappers(
        &bench,
        vec![
            wrapper_spec(WRAP_GB_1, rom_gb1, "gambatte", Some(1), CoreMode::Own, "Starlight Harbor", "Harbor Soft"),
            wrapper_spec(WRAP_GB_2, rom_gb2, "gambatte", Some(2), CoreMode::Own, "Harbor Nights", "Harbor Soft"),
            wrapper_spec(WRAP_GB_OK, rom_gb3, "gambatte", Some(3), CoreMode::Own, "Current Tide", "Harbor Soft"),
            wrapper_spec(WRAP_SNES, rom_snes, "snes9x2010", Some(1), CoreMode::Own, "Lantern Quest", "Super NES"),
            wrapper_spec(WRAP_SHARED, rom_shared, "gambatte", Some(1), CoreMode::Shared, "Shared Echo", "Game Boy"),
        ],
    );

    let gb = build_kct("gambatte", 3, false, "gb,gbc");
    let snes = build_kct("snes9x2010", 4, true, "snes");
    let (tsv, sig) = signed_manifest(
        1_800_002_000,
        &[
            manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc"),
            manifest_row("snes9x2010", &snes, "snes9x2010.kct", false, "snes"),
        ],
    );
    let go = Arc::new(AtomicBool::new(false));
    serve_core_files(&bench.fake, tsv, sig, &[("snes9x2010.kct", snes.bytes)]);
    bench
        .fake
        .host
        .sites
        .serve(&format!("{CORES_TEST_URL}/gambatte.kct"), Site::Paused { bytes: gb.bytes, at: 0, go: go.clone() });

    online(&bench);
    goto_cores_row(&mut bench);
    bench.press(Button::A);
    wait_cores_free(&mut bench);

    // Check found 3 updates, never touched large icons.
    let (val, tone) = shown_on(&mut bench, "Core templates");
    assert!(val.starts_with("3 updates · "), "{val}");
    assert_eq!(tone, Tone::Good);
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Update"));
    assert!(bench.fake.wraps.icon_reads.locked().is_empty());

    // Top screen shows per-core breakdown.
    let top = readings(&mut bench);
    assert_eq!(
        (fact(&top, "Gambatte").value.as_str(), fact(&top, "Gambatte").tone),
        ("v1–v2 → v3 · 2 games", Tone::Good)
    );
    assert_eq!(
        (fact(&top, "Snes9x 2010").value.as_str(), fact(&top, "Snes9x 2010").tone),
        ("v1 → v4 · 1 game", Tone::Good)
    );

    // Unselected touch tap focuses row without starting update.
    bench.press(Button::Up);
    bench.tap(Touch::Row(3));
    assert!(bench.app.core_updates.is_free(), "first tap inspects breakdown first");

    // Pressing A starts off-thread batch update and disables A.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let main_thread = std::thread::current().id();
    bench.press(Button::A);
    wait_until(|| shown_on(&mut bench, "Core templates").0 == "Updating", "row shows Updating");
    assert_eq!(a_hint(&mut bench), None);
    let updating_top = readings(&mut bench);
    assert!(updating_top.iter().any(|row| row.label == "Installed"), "updating hides stale breakdown");
    assert!(updating_top.iter().all(|row| row.label != "Gambatte"));
    assert!(bench.app.is_at_work());
    let spawns_before = bench.fake.lane_spawns.load(Ordering::Acquire);
    bench.press(Button::A);
    assert_eq!(bench.fake.lane_spawns.load(Ordering::Acquire), spawns_before, "no duplicate batch");

    // Unpause download and verify full in-place batch completion.
    go.store(true, Ordering::Release);
    wait_cores_free(&mut bench);

    assert_eq!(
        *bench.fake.host.install_modes.locked(),
        [InstallMode::Overwrite, InstallMode::Overwrite, InstallMode::Overwrite]
    );
    let reads = bench.fake.wraps.icon_reads.locked().clone();
    assert_eq!(reads.len(), 3, "only outdated wrappers load icons");
    assert!(reads.iter().all(|(_, tid)| *tid != main_thread), "icons read strictly off main thread");
    assert!(!reads.iter().any(|(id, _)| *id == WRAP_GB_OK || *id == WRAP_SHARED));
    assert!(bench.fake.wraps.rechecks.load(Ordering::Acquire) >= 1, "recheck_games called");
    assert!(shown_on(&mut bench, "Core templates").0.starts_with("Up to date · "));
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Check"));
    assert!(bench.app.state.finished().into_iter().any(|item| matches!(
        item,
        Finished::Job(done)
            if done.job.kind == Kind::Install
                && done.job.subject == Subject::Title("Core updates".into())
                && done.done == 3
                && done.total == 3
                && done.end == JobEnd::Done
    )));
}

#[test]
fn breakdown_caps_at_fact_rows_and_old_3ds_filters_new_3ds_only_cores() {
    let mut bench = keyed_bench("cores-cap-o3ds", false);
    let mut specs = Vec::new();
    let mut rows = Vec::new();
    let mut kcts = Vec::new();
    for i in 0..11u16 {
        let key = format!("core_{i:02}");
        let rom = format!("/roms/gb/Game {i:02}.gb");
        seed_rom(bench.app.sd.as_ref(), &rom);
        let fix = build_kct(&key, 2, false, "gb");
        rows.push(manifest_row(&key, &fix, &format!("{key}.kct"), true, "gb"));
        kcts.push((format!("{key}.kct"), fix.bytes));
        specs.push(WrapperSpec {
            id: 0x0004_0000_0F20_0000 + (u64::from(i) << 8),
            rom_path: rom,
            core: key,
            core_ver: Some(1),
            mode: CoreMode::Own,
            short_name: format!("Game {i:02}"),
            long_name: format!("Game {i:02}"),
            publisher: "Studio".into(),
        });
    }
    // New-3DS-only core is skipped on Old 3DS.
    let n3ds_fix = build_kct("z_n3ds_only", 3, true, "snes");
    rows.push(manifest_row("z_n3ds_only", &n3ds_fix, "z_n3ds_only.kct", false, "snes"));
    seed_rom(bench.app.sd.as_ref(), "/roms/snes/Fast.sfc");
    specs.push(WrapperSpec {
        id: 0x0004_0000_0F21_0000,
        rom_path: "/roms/snes/Fast.sfc".into(),
        core: "z_n3ds_only".into(),
        core_ver: Some(1),
        mode: CoreMode::Own,
        short_name: "Fast".into(),
        long_name: "Fast".into(),
        publisher: "Super NES".into(),
    });

    load_wrappers(&bench, specs);
    let (tsv, sig) = signed_manifest(1_800_003_000, &rows);
    let kct_refs: Vec<(&str, Vec<u8>)> = kcts.iter().map(|(name, bytes)| (name.as_str(), bytes.clone())).collect();
    serve_core_files(&bench.fake, tsv, sig, &kct_refs);

    online(&bench);
    goto_cores_row(&mut bench);
    bench.press(Button::A);
    wait_cores_free(&mut bench);

    assert!(shown_on(&mut bench, "Core templates").0.starts_with("11 updates · "));
    let top = readings(&mut bench);
    assert_eq!(top.len(), ui::screens::FACT_ROWS);
    assert_eq!(top.last().unwrap().label, "… and 3 more");
}

#[test]
fn missing_certs_and_partial_failure_surface_errors_cleanly() {
    let mut bench = keyed_bench("cores-partial-fail", true);
    let rom_ok = "/roms/gb/Safe Harbor.gb";
    let rom_gone = "/roms/gb/Missing Harbor.gb";
    seed_rom(bench.app.sd.as_ref(), rom_ok);
    seed_rom(bench.app.sd.as_ref(), rom_gone);
    load_wrappers(
        &bench,
        vec![
            WrapperSpec {
                id: WRAP_GB_1,
                rom_path: rom_ok.into(),
                core: "gambatte".into(),
                core_ver: Some(1),
                mode: CoreMode::Own,
                short_name: "Safe Harbor".into(),
                long_name: "Safe Harbor".into(),
                publisher: "Game Boy".into(),
            },
            WrapperSpec {
                id: WRAP_GB_2,
                rom_path: rom_gone.into(),
                core: "gambatte".into(),
                core_ver: Some(1),
                mode: CoreMode::Own,
                short_name: "Missing Harbor".into(),
                long_name: "Missing Harbor".into(),
                publisher: "Game Boy".into(),
            },
        ],
    );

    let gb = build_kct("gambatte", 3, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(1_800_004_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc")]);
    serve_core_files(&bench.fake, tsv, sig, &[("gambatte.kct", gb.bytes)]);

    online(&bench);
    goto_cores_row(&mut bench);
    bench.press(Button::A);
    wait_cores_free(&mut bench);
    assert!(shown_on(&mut bench, "Core templates").0.starts_with("2 updates · "));

    // Missing cert chain fails cleanly without opening AM.
    bench.press(Button::A);
    wait_cores_free(&mut bench);
    assert!(bench.fake.host.install_modes.locked().is_empty());
    assert_eq!(shown_on(&mut bench, "Core templates").1, Tone::Warn);
    let cert_toast = bench.toast().expect("missing cert toast");
    assert!(cert_toast.starts_with("Not started:"), "{cert_toast}");

    // Missing ROM produces partial update and warning.
    *bench.fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());
    bench.app.sd.remove_file(rom_gone).unwrap();
    bench.press(Button::A);
    wait_cores_free(&mut bench);
    bench.press(Button::A);
    wait_cores_free(&mut bench);
    assert_eq!(*bench.fake.host.install_modes.locked(), [InstallMode::Overwrite]);
    assert!(bench.fake.wraps.rechecks.load(Ordering::Acquire) >= 1);
    assert_eq!(shown_on(&mut bench, "Core templates").1, Tone::Warn);
    let partial_toast = bench.toast().expect("partial failure toast");
    assert!(partial_toast.starts_with("Not completed:"), "{partial_toast}");
    assert!(bench.app.state.finished().into_iter().any(|item| matches!(
        item,
        Finished::Job(done) if done.job.kind == Kind::Install && matches!(done.end, JobEnd::Failed(_))
    )));
}
