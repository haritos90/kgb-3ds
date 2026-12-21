//! Seed and DSiWare warnings across install paths.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::config::Settings;
use server::host::{HostSystem, Site};
use server::platform::{Media, Title};
use server::state::JobEnd;

use crate::fixture::{Fixture, cia, ranged, wait_until};

const GAME: u64 = 0x0004_0000_00AB_C000;
const FIRST_DSI: u64 = 0x0004_8004_0000_1000;
const LINK: &str = "http://192.168.1.20/files/seeded.cia";
const SEED_FLAG: &str = r#""needs_seed":true"#;
const DSI_41: &str = r#""dsiware":{"installed":41,"limit":40}"#;

/// A CIA whose first NCCH header carries `flags_7`.
fn ncch_cia(title: u64, content: usize, flags_7: u8) -> Vec<u8> {
    let mut bytes = cia(title, content.max(0x400));
    bytes[0x2340..0x2344].copy_from_slice(b"NCCH");
    bytes[0x23CF] = flags_7;
    bytes
}

/// A console holding `count` DSiWare titles.
fn holding(count: u64) -> Fixture {
    let system = HostSystem::default();
    for n in 0..count {
        system.add_title(Title { id: FIRST_DSI + n, media: Some(Media::Nand), ..Title::default() });
    }
    Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, system, None)
}

fn transfers(fixture: &Fixture) -> String {
    fixture.call("GET", "/:api/transfers", &[], b"").text().to_string()
}

fn recent(fixture: &Fixture) -> String {
    fixture.call("GET", "/:api/recent", &[], b"").text().to_string()
}

#[test]
fn a_direct_put_of_a_seeded_package_warns_in_its_reply_recent_and_log() {
    let fixture = Fixture::new();
    let put = fixture.call("PUT", "/:api/install/seeded.cia", &[], &ncch_cia(GAME, 0x800, 0x20));
    assert_eq!(put.status, 201, "{}", put.text());
    assert!(put.text().contains(SEED_FLAG), "{}", put.text());
    let rows = recent(&fixture);
    assert!(rows.contains(SEED_FLAG) && rows.contains(r#""state":"warning""#), "{rows}");
    assert!(rows.contains(r#""ok":true"#) && rows.contains("Needs a seed to start"), "{rows}");
    let told: Vec<String> = fixture.logged().into_iter().filter(|line| line.contains("needs a seed")).collect();
    assert_eq!(told, ["INSTALL seeded.cia: needs a seed to start"]);
}

#[test]
fn a_decrypted_or_plain_package_carries_no_seed_warning() {
    let fixture = Fixture::new();
    for (name, flags_7) in [("plain.cia", 0x00), ("decrypted.cia", 0x24)] {
        let put = fixture.call(
            "PUT",
            &format!("/:api/install/{name}"),
            &[],
            &ncch_cia(GAME + u64::from(flags_7), 0x800, flags_7),
        );
        assert_eq!(put.status, 201, "{name}: {}", put.text());
        assert!(!put.text().contains("needs_seed"), "{name}: {}", put.text());
    }
    let rows = recent(&fixture);
    assert!(!rows.contains("needs_seed") && !rows.contains(r#""state":"warning""#), "{rows}");
    assert!(fixture.logged().iter().all(|line| !line.contains("needs a seed")), "{:?}", fixture.logged());
}

#[test]
fn a_ranged_put_exposes_needs_seed_on_transfers_as_soon_as_ncch_arrives() {
    let fixture = Fixture::new();
    let all = ncch_cia(GAME, 0x2000, 0x20);
    let first = ranged(&fixture, "/:api/install/parted.cia", &all, 0, 0x2300);
    assert_eq!(first.status, 202, "{}", first.text());
    let before = transfers(&fixture);
    assert!(before.contains(r#""needs_seed":false"#), "NCCH has not arrived yet: {before}");
    let second = ranged(&fixture, "/:api/install/parted.cia", &all, 0x2300, 0x2500);
    assert_eq!(second.status, 202, "{}", second.text());
    let during = transfers(&fixture);
    assert!(during.contains(SEED_FLAG), "seed flag must show live while running: {during}");
    let last = ranged(&fixture, "/:api/install/parted.cia", &all, 0x2500, all.len());
    assert_eq!(last.status, 201, "{}", last.text());
    assert!(last.text().contains(SEED_FLAG), "{}", last.text());
    assert!(recent(&fixture).contains(SEED_FLAG), "{}", recent(&fixture));
}

#[test]
fn a_ranged_dsiware_put_shows_count_on_transfers_only_past_forty() {
    let past = holding(40);
    let all = cia(FIRST_DSI + 40, 0x2000);
    assert_eq!(ranged(&past, "/:api/install/over.cia", &all, 0, 0x2300).status, 202);
    assert!(transfers(&past).contains(DSI_41), "{}", transfers(&past));
    assert_eq!(ranged(&past, "/:api/install/over.cia", &all, 0x2300, all.len()).status, 201);

    let room = holding(39);
    let fits = cia(FIRST_DSI + 39, 0x2000);
    assert_eq!(ranged(&room, "/:api/install/fits.cia", &fits, 0, 0x2300).status, 202);
    assert!(transfers(&room).contains(r#""dsiware":null"#), "{}", transfers(&room));
    assert_eq!(ranged(&room, "/:api/install/fits.cia", &fits, 0x2300, fits.len()).status, 201);
}

#[test]
fn a_package_on_the_card_warns_in_post_reply_transfers_and_recent() {
    let fixture = holding(40);
    std::fs::write(fixture.root.join("seeded.cia"), ncch_cia(GAME, 0x800, 0x20)).unwrap();
    std::fs::write(fixture.root.join("d41.cia"), cia(FIRST_DSI + 40, 0x800)).unwrap();
    let hold = fixture.installer.hold().unwrap();
    let seeded = fixture.call("POST", "/:api/install?path=/seeded.cia", &[], b"");
    assert_eq!(seeded.status, 202, "{}", seeded.text());
    assert!(seeded.text().contains(SEED_FLAG), "{}", seeded.text());
    let dsi = fixture.call("POST", "/:api/install?path=/d41.cia", &[], b"");
    assert_eq!(dsi.status, 202, "{}", dsi.text());
    assert!(dsi.text().contains(DSI_41), "{}", dsi.text());
    let live = transfers(&fixture);
    assert!(live.contains(SEED_FLAG) && live.contains(DSI_41), "{live}");
    drop(hold);
    wait_until(|| fixture.state.installs_ok() == 2 && !fixture.state.is_installing());
    let rows = recent(&fixture);
    assert!(rows.contains(SEED_FLAG) && rows.contains(DSI_41), "{rows}");
    assert!(rows.contains("Needs a seed to start") && rows.contains("DSiWare 41 of 40"), "{rows}");
}

#[test]
fn a_spooled_put_carries_seed_and_dsiware_warnings_in_reply_and_queue() {
    let fixture = holding(40);
    let hold = fixture.installer.hold().unwrap();
    let seeded = fixture.call("PUT", "/:api/install/seeded.cia", &[], &ncch_cia(GAME, 0x800, 0x20));
    assert_eq!(seeded.status, 202, "{}", seeded.text());
    assert!(seeded.text().contains(SEED_FLAG), "{}", seeded.text());
    let dsi = fixture.call("PUT", "/:api/install/d41.cia", &[], &cia(FIRST_DSI + 40, 0x800));
    assert_eq!(dsi.status, 202, "{}", dsi.text());
    assert!(dsi.text().contains(DSI_41), "{}", dsi.text());
    let live = transfers(&fixture);
    assert!(live.contains(SEED_FLAG) && live.contains(DSI_41), "{live}");
    drop(hold);
    wait_until(|| fixture.state.installs_ok() == 2 && !fixture.state.is_installing());
    let rows = recent(&fixture);
    assert!(rows.contains(SEED_FLAG) && rows.contains(DSI_41), "{rows}");
}

#[test]
fn a_link_install_of_a_seeded_package_warns_while_running_and_at_end() {
    let go = Arc::new(AtomicBool::new(false));
    let system = HostSystem::default();
    let bytes = ncch_cia(GAME, 0x4000, 0x20);
    system.sites.serve(LINK, Site::Paused { bytes, at: 0x2500, go: go.clone() });
    let fixture = Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, system, None);
    let queued = fixture.call("POST", "/:api/install", &[("Content-Type", "text/plain")], LINK.as_bytes());
    assert_eq!(queued.status, 202, "{}", queued.text());
    wait_until(|| transfers(&fixture).contains(SEED_FLAG));
    go.store(true, Ordering::Release);
    wait_until(|| fixture.state.installs_ok() == 1 && !fixture.state.is_installing());
    let rows = recent(&fixture);
    assert!(rows.contains(SEED_FLAG) && rows.contains("Needs a seed to start"), "{rows}");
    let told: Vec<String> = fixture.logged().into_iter().filter(|line| line.contains("needs a seed")).collect();
    assert_eq!(told, ["INSTALL seeded.cia: needs a seed to start"]);
}

#[test]
fn a_resumed_spooled_put_without_held_transfer_keeps_dsiware_warning() {
    let fixture = holding(40);
    let hold = fixture.installer.hold().unwrap();
    let all = cia(FIRST_DSI + 40, 0x2000);
    assert_eq!(ranged(&fixture, "/:api/install/over.cia", &all, 0, 0x2300).status, 202);
    // Drop the held transfer row to simulate grace expiry.
    fixture.state.end_held(|_| true, &JobEnd::Cancelled);
    let queued = ranged(&fixture, "/:api/install/over.cia", &all, 0x2300, all.len());
    assert_eq!(queued.status, 202, "{}", queued.text());
    assert!(queued.text().contains(DSI_41), "{}", queued.text());
    assert!(transfers(&fixture).contains(DSI_41), "{}", transfers(&fixture));
    drop(hold);
    wait_until(|| fixture.state.installs_ok() == 1 && !fixture.state.is_installing());
    assert!(recent(&fixture).contains(DSI_41), "{}", recent(&fixture));
}

#[test]
fn a_resumed_spooled_dsiware_put_never_sets_needs_seed() {
    let fixture = holding(40);
    let hold = fixture.installer.hold().unwrap();
    let all = ncch_cia(FIRST_DSI + 40, 0x2000, 0x20);
    assert_eq!(ranged(&fixture, "/:api/install/dsi.cia", &all, 0, 0x2300).status, 202);
    let queued = ranged(&fixture, "/:api/install/dsi.cia", &all, 0x2300, all.len());
    assert_eq!(queued.status, 202, "{}", queued.text());
    assert!(queued.text().contains(DSI_41), "{}", queued.text());
    assert!(!queued.text().contains("needs_seed"), "{}", queued.text());
    let live = transfers(&fixture);
    assert!(live.contains(r#""needs_seed":false"#) && live.contains(DSI_41), "{live}");
    drop(hold);
    wait_until(|| fixture.state.installs_ok() == 1 && !fixture.state.is_installing());
}
