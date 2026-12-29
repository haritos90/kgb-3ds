//! Live signed core sync tests for Files retro ROM installation.

use std::sync::atomic::Ordering;

use server::emu::prefs::LaunchTarget;
use server::failure::Failure;
use server::lock::LockExt;
use server::platform::{InstallMode, Titles};
use server::state::{Finished, JobEnd, Kind};
use server::wrap::is_safe_title_id;
use server::wrap::sync::CoreCacheFs;
use server::wrap::sync::jobs::load_prefs;

use super::fixtures::seed_sd_titles;
use super::support::CertPlat;
use super::{DEST_ROM, DOWNLOAD_ROM, open_folder, put};
use crate::nav::files::actions::Action;
use crate::nav::tests::choose;
use crate::tests::cores::{CORES_TEST_URL, build_kct, cores_pubkey, manifest_row, serve_core_files, signed_manifest};
use crate::whole::FsExt;

#[test]
fn live_core_source_downloads_manifest_and_kct_for_home_icon_install() {
    let gb = build_kct("gambatte", 2, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(1_800_020_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc")]);

    let (mut bench, rechecks) = CertPlat::bench("retro-live-sync", true, true);
    bench.app = bench.app.with_core_source(CORES_TEST_URL, Some(cores_pubkey()));
    bench.view.status.has_wifi = true;
    serve_core_files(&bench.fake, tsv, sig, &[("gambatte.kct", gb.bytes)]);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-LIVE-SYNC");
    seed_sd_titles(&bench, &[]);
    open_folder(&mut bench, "/downloads");

    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();

    assert_eq!(bench.app.sd.read_all(DEST_ROM).unwrap(), b"GBC-LIVE-SYNC");
    assert_eq!(*bench.fake.host.install_modes.locked(), [InstallMode::Replace]);
    let installed = bench.fake.host.titles(false).unwrap();
    assert_eq!(installed.len(), 1);
    assert!(is_safe_title_id(installed[0].id));
    let expected = LaunchTarget::HomeIcon { core: Some("gambatte".into()) };
    assert_eq!(load_prefs(bench.app.sd.as_ref()).game(DEST_ROM), Some(&expected));
    assert_eq!(bench.app.emu_prefs.current().game(DEST_ROM), Some(&expected));
    assert!(bench.app.sd.stat(&CoreCacheFs::default_root().manifest_bundle_path()).is_ok());
    assert!(bench.app.sd.stat(&CoreCacheFs::default_root().kct_path("gambatte").unwrap()).is_ok());
    assert_eq!(rechecks.load(Ordering::Acquire), 1);
    assert!(bench.app.refusals.take_toast().is_none());
}

#[test]
fn live_core_source_uses_verified_cache_offline_and_rejects_bad_signature() {
    let gb = build_kct("gambatte", 2, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(1_800_020_100, &[manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc")]);

    // Cached signed manifest and KCT succeed offline without network.
    let (mut offline, rechecks) = CertPlat::bench("retro-live-offline", true, true);
    offline.app = offline.app.with_core_source(CORES_TEST_URL, Some(cores_pubkey()));
    offline.view.status.has_wifi = false;
    let cache = CoreCacheFs::default_root();
    cache.save_manifest(offline.app.sd.as_ref(), &tsv, &sig).unwrap();
    put(offline.app.sd.as_ref(), &cache.kct_path("gambatte").unwrap(), &gb.bytes);
    put(offline.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-OFFLINE-CACHE");
    seed_sd_titles(&offline, &[]);
    open_folder(&mut offline, "/downloads");

    choose(&mut offline, "Starlight.gbc", Action::Install);
    offline.screens();

    assert!(offline.fake.host.sites.asked().is_empty(), "verified cache skips network");
    assert_eq!(*offline.fake.host.install_modes.locked(), [InstallMode::Replace]);
    assert_eq!(rechecks.load(Ordering::Acquire), 1);
    assert!(offline.app.refusals.take_toast().is_none());

    // Offline without cache fails with NoWifi while keeping copied ROM.
    let (mut no_wifi, no_wifi_rechecks) = CertPlat::bench("retro-live-no-wifi", true, true);
    no_wifi.app = no_wifi.app.with_core_source(CORES_TEST_URL, Some(cores_pubkey()));
    no_wifi.view.status.has_wifi = false;
    put(no_wifi.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-NO-WIFI");
    seed_sd_titles(&no_wifi, &[]);
    open_folder(&mut no_wifi, "/downloads");

    choose(&mut no_wifi, "Starlight.gbc", Action::Install);
    no_wifi.screens();

    assert_eq!(no_wifi.app.sd.read_all(DEST_ROM).unwrap(), b"GBC-NO-WIFI");
    assert!(no_wifi.fake.host.install_modes.locked().is_empty());
    assert_eq!(no_wifi_rechecks.load(Ordering::Acquire), 1);
    assert!(no_wifi.app.state.finished().into_iter().any(|item| matches!(
        item,
        Finished::Job(done) if done.job.kind == Kind::Install && done.end == JobEnd::Failed(Failure::NoWifi.into())
    )));

    // Bad manifest signature fails closed and leaves copied ROM intact.
    let (mut bad_sig_bench, bad_rechecks) = CertPlat::bench("retro-live-badsig", true, true);
    bad_sig_bench.app = bad_sig_bench.app.with_core_source(CORES_TEST_URL, Some(cores_pubkey()));
    bad_sig_bench.view.status.has_wifi = true;
    let mut bad_sig = sig;
    bad_sig[0] ^= 0xFF;
    serve_core_files(&bad_sig_bench.fake, tsv, bad_sig, &[("gambatte.kct", gb.bytes)]);
    put(bad_sig_bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-BAD-SIG");
    seed_sd_titles(&bad_sig_bench, &[]);
    open_folder(&mut bad_sig_bench, "/downloads");

    choose(&mut bad_sig_bench, "Starlight.gbc", Action::Install);
    bad_sig_bench.screens();

    assert_eq!(bad_sig_bench.app.sd.read_all(DEST_ROM).unwrap(), b"GBC-BAD-SIG");
    assert!(bad_sig_bench.fake.host.install_modes.locked().is_empty());
    assert_eq!(bad_rechecks.load(Ordering::Acquire), 1);
    assert!(bad_sig_bench.app.refusals.take_toast().is_some());
    assert!(bad_sig_bench.app.state.finished().into_iter().any(|item| matches!(
        item,
        Finished::Job(done) if done.end == JobEnd::Failed(Failure::PublishedSignatureWrong.into())
    )));
}
