//! Shutdown, HTTP fault, view caching, and fresh-manifest tests.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use server::host::{Served, Site};
use server::lock::LockExt;
use server::platform::CoreMode;
use server::state::{Finished, JobEnd, Kind};
use server::wrap::cia::unsigned_cert_chain;
use ui::model::{Key as Button, Tone};

use super::cores::{
    WRAP_GB_1, WRAP_GB_2, goto_cores_row, keyed_bench, load_wrappers, seed_rom, wait_cores_free, wrapper_spec,
};
use super::{online, shown_on};
use crate::tests::cores::{CORES_TEST_URL, build_kct, manifest_row, serve_core_files, signed_manifest};

#[test]
fn closing_before_or_during_icon_load_aborts_without_opening_am() {
    let mut bench = keyed_bench("cores-closing-icons", true);
    *bench.fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());
    let (rom1, rom2) = ("/roms/gb/Starlight Harbor.gb", "/roms/gb/Harbor Nights.gb");
    seed_rom(bench.app.sd.as_ref(), rom1);
    seed_rom(bench.app.sd.as_ref(), rom2);
    load_wrappers(
        &bench,
        vec![
            wrapper_spec(WRAP_GB_1, rom1, "gambatte", Some(1), CoreMode::Own, "Starlight", "Game Boy"),
            wrapper_spec(WRAP_GB_2, rom2, "gambatte", Some(1), CoreMode::Own, "Nights", "Game Boy"),
        ],
    );

    let gb = build_kct("gambatte", 3, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(1_800_005_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc")]);
    serve_core_files(&bench.fake, tsv, sig, &[("gambatte.kct", gb.bytes)]);

    online(&bench);
    goto_cores_row(&mut bench);
    bench.press(Button::A);
    wait_cores_free(&mut bench);
    assert!(shown_on(&mut bench, "Core templates").0.starts_with("2 updates · "));

    // Trigger closing during the first icon load.
    *bench.fake.wraps.close_on_icon.locked() = Some(bench.app.state.clone());
    bench.press(Button::A);
    wait_cores_free(&mut bench);

    assert_eq!(bench.fake.wraps.icon_reads.locked().len(), 1, "aborted before second icon");
    assert!(bench.fake.host.install_modes.locked().is_empty(), "AM never opened while closing");
    assert!(bench.toast().is_none(), "closing aborts quietly");

    // Close while queued before cert_chain runs.
    *bench.fake.wraps.close_on_icon.locked() = None;
    bench.fake.wraps.icon_reads.locked().clear();
    bench.app.state.reopen();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.press(Button::A);
    bench.app.state.begin_closing();
    drop(held);
    wait_cores_free(&mut bench);
    assert!(bench.fake.wraps.icon_reads.locked().is_empty(), "aborted before icon loop");
    assert!(bench.fake.host.install_modes.locked().is_empty(), "AM never opened");
    assert!(bench.toast().is_none());
}

#[test]
fn http_503_on_kct_download_renders_host_and_status_code() {
    let mut bench = keyed_bench("cores-http-503", true);
    *bench.fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());
    let rom = "/roms/gb/Starlight Harbor.gb";
    seed_rom(bench.app.sd.as_ref(), rom);
    load_wrappers(
        &bench,
        vec![wrapper_spec(WRAP_GB_1, rom, "gambatte", Some(1), CoreMode::Own, "Starlight", "Game Boy")],
    );

    let gb = build_kct("gambatte", 3, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(1_800_006_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc")]);
    serve_core_files(&bench.fake, tsv, sig, &[]);
    bench
        .fake
        .host
        .sites
        .serve(&format!("{CORES_TEST_URL}/gambatte.kct"), Site::File(Served { busy: 10, ..Served::default() }));

    online(&bench);
    goto_cores_row(&mut bench);
    bench.press(Button::A);
    wait_cores_free(&mut bench);
    bench.press(Button::A);
    wait_cores_free(&mut bench);

    let (row_value, tone) = shown_on(&mut bench, "Core templates");
    assert_eq!(tone, Tone::Warn);
    assert!(row_value.contains("503") && !row_value.contains("()"), "{row_value}");
    let toast = bench.toast().expect("HTTP 503 toast");
    assert!(toast.contains("503") && !toast.contains("()"), "{toast}");
    assert!(bench.app.state.finished().into_iter().any(|item| matches!(
        item,
        Finished::Job(done)
            if done.job.kind == Kind::Install
                && matches!(&done.end, JobEnd::Failed(fault) if fault.cause(crate::language::current()).contains("503"))
    )));
}

#[test]
fn fresh_manifest_clears_just_updated_and_view_caches_by_stamps() {
    let mut bench = keyed_bench("cores-cache-fresh", true);
    *bench.fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());
    let rom = "/roms/gb/Starlight Harbor.gb";
    seed_rom(bench.app.sd.as_ref(), rom);
    load_wrappers(
        &bench,
        vec![wrapper_spec(WRAP_GB_1, rom, "gambatte", Some(1), CoreMode::Own, "Starlight", "Game Boy")],
    );

    let gb_v2 = build_kct("gambatte", 2, false, "gb,gbc");
    let (tsv_v2, sig_v2) =
        signed_manifest(1_800_007_000, &[manifest_row("gambatte", &gb_v2, "gambatte.kct", true, "gb,gbc")]);
    serve_core_files(&bench.fake, tsv_v2, sig_v2, &[("gambatte.kct", gb_v2.bytes)]);

    online(&bench);
    goto_cores_row(&mut bench);
    bench.press(Button::A);
    wait_cores_free(&mut bench);

    // Repeated view calls reuse one cached Arc.
    let first = bench.app.core_updates.view(&bench.app);
    let second = bench.app.core_updates.view(&bench.app);
    assert!(Arc::ptr_eq(&first, &second));

    // Update once; just_updated hides WRAP_GB_1 before titles rescan.
    bench.press(Button::A);
    wait_cores_free(&mut bench);
    assert!(shown_on(&mut bench, "Core templates").0.starts_with("Up to date · "));

    // Fresh manifest clears just_updated and invalidates cached view.
    let gb_v3 = build_kct("gambatte", 3, false, "gb,gbc");
    let (tsv_v3, sig_v3) =
        signed_manifest(1_800_008_000, &[manifest_row("gambatte", &gb_v3, "gambatte.kct", true, "gb,gbc")]);
    serve_core_files(&bench.fake, tsv_v3, sig_v3, &[("gambatte.kct", gb_v3.bytes)]);
    bench.press(Button::A);
    wait_cores_free(&mut bench);
    let third = bench.app.core_updates.view(&bench.app);
    assert!(!Arc::ptr_eq(&second, &third));
    assert!(shown_on(&mut bench, "Core templates").0.starts_with("1 update · "));
}

#[test]
fn closing_mid_batch_after_update_skips_recheck_and_toast() {
    const WRAP_NES_1: u64 = 0x0004_0000_0F11_0600;
    let mut bench = keyed_bench("cores-closing-mid-batch", true);
    *bench.fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());
    let (rom_nes, rom_gb1, rom_gb2) =
        ("/roms/nes/Harbor Run.nes", "/roms/gb/Starlight Harbor.gb", "/roms/gb/Harbor Nights.gb");
    for path in [rom_nes, rom_gb1, rom_gb2] {
        seed_rom(bench.app.sd.as_ref(), path);
    }
    load_wrappers(
        &bench,
        vec![
            wrapper_spec(WRAP_NES_1, rom_nes, "fceumm", Some(1), CoreMode::Own, "Harbor Run", "NES"),
            wrapper_spec(WRAP_GB_1, rom_gb1, "gambatte", Some(1), CoreMode::Own, "Starlight", "Game Boy"),
            wrapper_spec(WRAP_GB_2, rom_gb2, "gambatte", Some(1), CoreMode::Own, "Nights", "Game Boy"),
        ],
    );

    // fceumm fails with 503; gambatte updates one then closes.
    let nes = build_kct("fceumm", 2, false, "nes");
    let gb = build_kct("gambatte", 3, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(
        1_800_009_000,
        &[
            manifest_row("fceumm", &nes, "fceumm.kct", true, "nes"),
            manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc"),
        ],
    );
    serve_core_files(&bench.fake, tsv, sig, &[("gambatte.kct", gb.bytes)]);
    bench
        .fake
        .host
        .sites
        .serve(&format!("{CORES_TEST_URL}/fceumm.kct"), Site::File(Served { busy: 10, ..Served::default() }));

    online(&bench);
    goto_cores_row(&mut bench);
    bench.press(Button::A);
    wait_cores_free(&mut bench);
    assert!(shown_on(&mut bench, "Core templates").0.starts_with("3 updates · "));

    *bench.fake.wraps.close_on_install.locked() = Some((WRAP_GB_2, bench.app.state.clone()));
    bench.press(Button::A);
    wait_cores_free(&mut bench);

    assert!(bench.app.state.is_closing());
    assert!(!bench.fake.host.install_modes.locked().is_empty(), "first wrapper updated before closing");
    assert_eq!(bench.fake.wraps.rechecks.load(Ordering::Acquire), 0, "closing skips recheck_games");
    assert!(bench.toast().is_none(), "closing suppresses batch refusal toast");
    assert!(shown_on(&mut bench, "Core templates").0.starts_with("3 updates · "));
}
