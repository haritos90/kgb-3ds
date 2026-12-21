//! Installs: direct, queued, resumed, refused and from the card.

use std::fs;
use std::sync::mpsc;
use std::time::Duration;

use server::config::Settings;
use server::host::HostSystem;
use server::platform::{Media, Space, Titles};
use server::state::{Finished, FinishedJob, InstallKind, Job, JobEnd, Kind, Subject};
use server::version::Version;

use crate::fixture::{Client, Fixture, cia, held, hung_up, ranged, spawn, ticket, wait_until};

/// The background jobs that ended, oldest first.
fn ended(fixture: &Fixture) -> Vec<FinishedJob> {
    let job = |done: Finished| if let Finished::Job(job) = done { Some(job) } else { None };
    fixture.state.finished().into_iter().filter_map(job).collect()
}

/// A package of `title` at title version `version`.
fn versioned(title: u64, version: u16) -> Vec<u8> {
    let mut bytes = cia(title, 1000);
    bytes[0x221C..0x221E].copy_from_slice(&version.to_be_bytes());
    bytes
}

/// The last install's kind, and the versions it went between.
fn last_install(fixture: &Fixture) -> Option<(InstallKind, Option<Version>, Option<Version>)> {
    let versions = fixture.state.finished_installs().pop()?.versions;
    Some((versions.kind(), versions.from, versions.to))
}

/// New, newer, then older: install, update, downgrade.
const STEPS: [(u16, InstallKind); 3] =
    [(0x0410, InstallKind::Install), (0x0420, InstallKind::Update), (0x0400, InstallKind::Downgrade)];

#[test]
fn web_installs_are_named_by_the_installed_version() {
    let fixture = Fixture::new();
    let title = 0x0004_0000_0008_8800;
    let mut before = None;
    for (version, kind) in STEPS {
        assert_eq!(fixture.call("PUT", "/:api/install/game.cia", &[], &versioned(title, version)).status, 201);
        let now = Some(Version::of_title(version));
        assert_eq!(last_install(&fixture), Some((kind, before, now)));
        before = now;
    }
}

#[test]
fn queued_card_installs_are_named_when_they_start() {
    let fixture = Fixture::new();
    let title = 0x0004_0000_0008_8900;
    assert_eq!(fixture.call("MKCOL", "/apps", &[], b"").status, 201);
    for (done, (version, kind)) in STEPS.into_iter().enumerate() {
        assert_eq!(fixture.call("PUT", "/apps/game.cia", &[], &versioned(title, version)).status, 201);
        fixture.installer.install_file("/apps/game.cia", "game.cia", true).unwrap();
        wait_until(|| fixture.state.installs_ok() == done as u32 + 1);
        assert_eq!(last_install(&fixture).map(|(found, ..)| found), Some(kind));
    }
}

#[test]
fn a_web_uninstall_runs_as_a_job_in_activity() {
    let fixture = Fixture::new();
    assert_eq!(fixture.call("PUT", "/:api/install/game.cia", &[], &cia(0x0004000000055D00, 4000)).status, 201);
    let size = fixture.system.titles(false).unwrap()[0].size;
    let path = "/:api/titles/0004000000055D00?media=sd";
    assert_eq!(fixture.call("DELETE", path, &[], b"").status, 204);
    let [job] = ended(&fixture).try_into().expect("one job");
    let facts = (job.job, job.done, job.total, job.end);
    let named = Job::new(Kind::Uninstall, Subject::Title("Title 0004000000055D00".into()));
    assert_eq!(facts, (named, size, size, JobEnd::Done));
    // An unknown title is refused before any job starts.
    assert_eq!(fixture.call("DELETE", path, &[], b"").status, 404);
    assert_eq!(ended(&fixture).len(), 1);
}

#[test]
fn direct_install_tickets_and_titles() {
    let fixture = Fixture::new();
    let title = 0x0004000000055D00;
    let bytes = cia(title, 200000);
    let installed = fixture.call("PUT", "/:api/install/game.CIA", &[], &bytes);
    assert_eq!(installed.status, 201);
    assert!(installed.text().contains("0004000000055D00"));
    assert!(installed.text().contains("\"media\":\"sd\""));
    assert_eq!(fixture.system.titles(false).unwrap()[0].size, bytes.len() as u64);
    assert!(*fixture.system.installed.lock().unwrap() == bytes, "the package arrives byte for byte");
    let titles = fixture.call("GET", "/:api/titles?names=1", &[], b"");
    assert!(titles.text().contains("Title 0004000000055D00"));
    assert!(fixture.call("GET", "/:api/recent", &[], b"").text().contains("game.CIA"));
    let encoded = fixture.call("PUT", "/:api/install/encoded%20name.cia", &[], &cia(0x0004000000055E00, 1000));
    assert_eq!(encoded.status, 201);
    assert_eq!(fixture.call("DELETE", "/:api/titles/0004000000055E00?media=sd", &[], b"").status, 204);
    assert_eq!(fixture.call("DELETE", "/:api/titles/0004000000055D00?media=sd", &[], b"").status, 204);
    assert_eq!(fixture.call("PUT", "/:api/install/system.tik", &[], &ticket(0x0004001000021000)).status, 403);
    assert_eq!(fixture.call("PUT", "/:api/install/license.tik", &[], &ticket(0x0004000000055F00)).status, 201);
    let mut client = fixture.connect();
    let package = cia(0x0004000000055E00, 10000);
    client.send(b"PUT /:api/install/chunk.cia HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n");
    client.send(format!("{:x}\r\n", package.len()).as_bytes());
    client.send(&package);
    client.send(b"\r\n0\r\n\r\n");
    assert_eq!(client.response(false).status, 201);
    assert_eq!(fixture.call("PUT", "/:api/install/bad.cia", &[], b"not a CIA").status, 415);
    assert_eq!(fixture.call("PUT", "/:api/install/bad.tik", &[], b"not a ticket").status, 415);
    assert_eq!(fixture.call("PUT", "/:api/install/bad.zip", &[], b"zip").status, 415);
}

#[test]
fn install_and_api_paths_are_known_after_tidying() {
    let fixture = Fixture::new();
    let installed = fixture.call("PUT", "//:api/install/c.cia", &[], &cia(0x0004000000056200, 1000));
    assert_eq!(installed.status, 201, "{}", installed.text());
    assert!(installed.text().contains("\"title\""), "{}", installed.text());
    assert_eq!(fixture.call("GET", "//:api/info", &[], b"").status, 200);
}

#[test]
fn install_queue_cancel_and_source_ownership() {
    let mut system = HostSystem::default();
    system.install_delay = Duration::from_millis(700);
    let fixture = Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, system, None);
    let port = fixture.server.port();
    let (send, receive) = mpsc::channel();
    spawn(move || {
        let response =
            Client::new(port).request("PUT", "/:api/install/slow.cia", &[], &cia(0x0004000000000100, 3 * 1024 * 1024));
        send.send(response.status).unwrap();
    });
    wait_until(|| fixture.state.transfers().iter().any(|transfer| transfer.job().kind == Kind::Install));
    let queued = fixture.call("PUT", "/:api/install/next.cia", &[], &cia(0x0004000000000200, 1000));
    assert_eq!(queued.status, 202);
    assert!(queued.text().contains("\"position\":1"));
    assert!(fixture.call("GET", "/:api/transfers", &[], b"").text().contains("\"kind\":\"queued\""));
    assert!(fixture.call("GET", "/:api/info", &[], b"").text().contains("\"queued\":1"));
    let cancel = fixture.call("POST", "/:api/cancel?all=1", &[], b"");
    assert_eq!(cancel.text(), "{\"cancelled\":2,\"skipped\":0}");
    assert_eq!(receive.recv_timeout(Duration::from_secs(8)).unwrap(), 409);
    wait_until(|| !fixture.state.is_installing());
    assert!(fixture.system.titles(false).unwrap().is_empty());
    assert_eq!(fs::read_dir(fixture.root.join("3ds/kgb/queue")).unwrap().count(), 0);
    let stopped = |name: &str| {
        let line = |line: &String| {
            line.starts_with(&format!("INSTALL {name} ")) && line.ends_with(": cancelled, nothing installed")
        };
        fixture.logged().iter().any(line)
    };
    assert!(stopped("slow.cia") && stopped("next.cia"), "{:?}", fixture.logged());
    fixture.call("PUT", "/copy.cia", &[], &cia(0x0004000000000300, 1000));
    assert_eq!(fixture.call("POST", "/:api/install?path=/copy.cia", &[], b"").status, 202);
    wait_until(|| !fixture.state.is_installing());
    assert!(fixture.root.join("copy.cia").exists());
    assert_eq!(fixture.call("POST", "/:api/install?path=/copy.cia&delete=1", &[], b"").status, 202);
    wait_until(|| !fixture.state.is_installing());
    assert!(!fixture.root.join("copy.cia").exists());
}

#[test]
fn queued_install_finishes_fifo() {
    let mut system = HostSystem::default();
    system.install_delay = Duration::from_millis(400);
    let fixture = Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, system, None);
    let port = fixture.server.port();
    let (send, receive) = mpsc::channel();
    spawn(move || {
        send.send(
            Client::new(port)
                .request("PUT", "/:api/install/first.cia", &[], &cia(0x0004000000000100, 3 * 1024 * 1024))
                .status,
        )
        .unwrap();
    });
    wait_until(|| fixture.state.transfers().iter().any(|transfer| transfer.job().kind == Kind::Install));
    for (name, id) in [("second", 0x0004000000000200), ("third", 0x0004000000000300)] {
        assert_eq!(fixture.call("PUT", &format!("/:api/install/{name}.cia"), &[], &cia(id, 1000)).status, 202);
    }
    assert_eq!(receive.recv_timeout(Duration::from_secs(8)).unwrap(), 201);
    wait_until(|| !fixture.state.is_installing());
    let recent = fixture.state.finished_installs();
    assert_eq!(
        recent.iter().map(|finished_install| finished_install.name.as_str()).collect::<Vec<_>>(),
        ["first.cia", "second.cia", "third.cia"]
    );
    assert!(
        recent.iter().all(|finished_install| finished_install.took > Duration::ZERO),
        "each finished install keeps how long it took"
    );
    // The first came straight in; the others were queued.
    assert_eq!(
        recent.iter().map(|finished_install| finished_install.peer.is_some()).collect::<Vec<_>>(),
        [true, false, false]
    );
    assert_eq!(fixture.system.titles(false).unwrap().len(), 3);
}

#[test]
fn install_refusals_and_homebrew_placement() {
    let own = 0x0004000000ABC000;
    let mut host_system = HostSystem::default();
    host_system.own = Some((own, Media::Sd));
    host_system.info.is_new_3ds = false;
    let fixture = Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, host_system, None);
    let own_result = fixture.call("PUT", "/:api/install/self.cia", &[], &cia(own, 0));
    assert_eq!(own_result.status, 409);
    assert!(own_result.text().contains("cannot replace the running app"));
    assert_eq!(fixture.call("DELETE", "/:api/titles/0004000000ABC000?media=sd", &[], b"").status, 409);
    assert_eq!(fixture.call("PUT", "/:api/install/new.cia", &[], &cia(0x0004000020000000, 0)).status, 409);
    let homebrew = fixture.call("PUT", "/:api/install/tool.3dsx", &[], b"3DSX");
    assert_eq!(homebrew.status, 201);
    assert!(homebrew.text().contains("/3ds/tool.3dsx"));
    fixture.call("MKCOL", "/3ds/tool", &[], b"");
    fixture.call("PUT", "/3ds/tool/tool.3dsx", &[], b"old");
    let homebrew = fixture.call("PUT", "/:api/install/tool.3dsx", &[], b"new");
    assert_eq!(homebrew.status, 201);
    assert!(homebrew.text().contains("/3ds/tool/tool.3dsx"));
    assert_eq!(fs::read(fixture.root.join("3ds/tool/tool.3dsx")).unwrap(), b"new");
    // Without the homebrew table no game folder is known.
    let refused = fixture.call("PUT", "/:api/install/Game.nds", &[], b"NDS");
    assert!(refused.status == 409 && refused.text().contains("Check homebrew updates"), "{}", refused.text());
    assert!(!fixture.root.join("roms").exists());
    let sources = include_str!("../../../tools/homebrew/sources.tsv");
    let rows: String = sources.lines().skip(1).map(|line| line.replacen('\t', &"\t".repeat(7), 1) + "\n").collect();
    let header = "name\tversion\treleased\tids\tfiles\ttitle\tabout\thow\tplaces\tmarker\tgames\tsaves";
    fs::write(fixture.root.join("3ds/kgb/homebrew.tsv"), format!("checked\t1\n{header}\n{rows}")).unwrap();
    // DS games go to /roms/nds; one there stays.
    let game = fixture.call("PUT", "/:api/install/Game.nds", &[], b"NDS");
    assert!(game.status == 201 && game.text().contains("/roms/nds/Game.nds"), "{}", game.text());
    assert_eq!(fs::read(fixture.root.join("roms/nds/Game.nds")).unwrap(), b"NDS");
    assert_eq!(fixture.call("PUT", "/:api/install/Game.nds", &[], b"other").status, 409);
    assert_eq!(fs::read(fixture.root.join("roms/nds/Game.nds")).unwrap(), b"NDS");
    // DSi-only software goes to /roms/dsi; saves follow their games.
    let mut dsiware = vec![0u8; 0x200];
    dsiware[0x12] = 3;
    let ware = fixture.call("PUT", "/:api/install/Ware.nds", &[], &dsiware);
    assert!(ware.status == 201 && ware.text().contains("/roms/dsi/Ware.nds"), "{}", ware.text());
    assert!(fixture.root.join("roms/dsi/Ware.nds").exists() && !fixture.root.join("roms/nds/Ware.nds").exists());
    assert_eq!(fixture.call("PUT", "/:api/install/Ware.nds", &[], &dsiware).status, 409);
    assert!(!fixture.root.join("roms/nds/Ware.nds").exists());
    assert!(fixture.call("PUT", "/:api/install/Tool.dsi", &[], b"DSi").text().contains("/roms/dsi/Tool.dsi"));
    assert!(fixture.call("PUT", "/:api/install/Ware.sav", &[], b"save").text().contains("/roms/dsi/saves/Ware.sav"));
    assert!(fixture.call("PUT", "/:api/install/Game.sav", &[], b"save").text().contains("/roms/nds/saves/Game.sav"));
    // Launchers' files name the folders; GBA defaults to /gba.
    assert!(fixture.call("PUT", "/:api/install/Race.gba", &[], b"GBA").text().contains("/gba/Race.gba"));
    for folder in ["/3ds/open_agb_firm", "/_nds", "/_nds/TWiLightMenu"] {
        fixture.call("MKCOL", folder, &[], b"");
    }
    fixture.call("PUT", "/3ds/open_agb_firm/lastdir.txt", &[], b"sdmc:/Games/GBA\0");
    fixture.call("PUT", "/_nds/TWiLightMenu/settings.ini", &[], b"[SRLOADER]\nROM_FOLDER = sd:/Games/DS\n");
    assert!(fixture.call("PUT", "/:api/install/Kart.gba", &[], b"GBA").text().contains("/Games/GBA/Kart.gba"));
    assert!(fixture.call("PUT", "/:api/install/Other.nds", &[], b"NDS").text().contains("/Games/DS/Other.nds"));
    let fixture = Fixture::configured(
        &Settings { is_pin_enabled: false, ..Settings::default() },
        HostSystem::default(),
        Some(Space { free: 1, total: 10 }),
    );
    assert_eq!(fixture.call("PUT", "/:api/install/full.cia", &[], &cia(0x0004000000000100, 0)).status, 507);
    let mut host_system = HostSystem::default();
    host_system.info.nand = Some(Space { free: 1000, total: 10_000 });
    host_system.info.twl = Some(Space { free: 1000, total: 10_000 });
    let fixture = Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, host_system, None);
    let firm = fixture.call("PUT", "/:api/install/firm.cia", &[], &cia(0x0004013800000002, 0));
    assert_eq!(firm.status, 403);
    let system = fixture.call("PUT", "/:api/install/sys.cia", &[], &cia(0x0004001000021000, 5000));
    assert!(system.status == 403 && system.text().contains("system titles"), "{}", system.text());
    let home_menu = fixture.call("PUT", "/:api/install/home.cia", &[], &cia(0x0004003000008F02, 0));
    assert_eq!(home_menu.status, 403);
    let dsiware = fixture.call("PUT", "/:api/install/dsi.cia", &[], &cia(0x00048004484E4741, 5000));
    assert_eq!(dsiware.status, 507);
}

#[test]
fn resumable_installs_park_and_spool() {
    let fixture = Fixture::new();
    let title = 0x0004000000077700;
    let all = cia(title, 400_000);
    let n = all.len();
    assert_eq!(ranged(&fixture, "/:api/install/game.cia", &all, 0, 100_000).status, 202);
    assert!(fixture.state.is_installing());
    assert_eq!(held(&fixture, "game.cia"), 100_000);
    hung_up(&fixture, "/:api/install/game.cia", &all, 100_000, 60_000);
    assert_eq!(held(&fixture, "game.cia"), 160_000);
    assert_eq!(ranged(&fixture, "/:api/install/game.cia", &all, 100_000, n).status, 416);
    let done = ranged(&fixture, "/:api/install/game.cia", &all, 160_000, n);
    assert_eq!(done.status, 201, "{}", done.text());
    assert_eq!(fixture.system.titles(false).unwrap()[0].size, n as u64);
    assert!(!fixture.state.is_installing());
    assert_eq!(fixture.state.installs_ok(), 1);
    assert_eq!(ranged(&fixture, "/:api/install/drop.cia", &all, 0, 50_000).status, 202);
    assert_eq!(fixture.call("DELETE", "/:api/install/drop.cia", &[], b"").status, 204);
    assert!(!fixture.state.is_installing());
    assert_eq!(fixture.state.installs_failed(), 1);
    assert_eq!(ranged(&fixture, "/:api/install/again.cia", &all, 0, 50_000).status, 202);
    assert_eq!(ranged(&fixture, "/:api/install/other.cia", &all, 0, 50_000).status, 202);
    let spooled = || {
        fs::read_dir(fixture.root.join("3ds/kgb/queue"))
            .unwrap()
            .any(|entry| entry.unwrap().file_name().to_string_lossy().ends_with("-part-other.cia"))
    };
    assert!(spooled());
    hung_up(&fixture, "/:api/install/other.cia", &all, 50_000, 20_000);
    assert_eq!(held(&fixture, "other.cia"), 70_000);
    let queued = ranged(&fixture, "/:api/install/other.cia", &all, 70_000, n);
    assert_eq!(queued.status, 202);
    assert!(queued.text().contains("\"queued\":true"));
    assert!(!spooled());
    assert_eq!(ranged(&fixture, "/:api/install/again.cia", &all, 50_000, n).status, 201);
    wait_until(|| !fixture.state.is_installing());
    assert_eq!(fixture.state.installs_ok(), 3);
    assert_eq!(ranged(&fixture, "/:api/install/late.cia", &all, 0, 50_000).status, 202);
    assert_eq!(fixture.call("POST", "/:api/cancel", &[], b"").text(), "{\"cancelled\":1,\"skipped\":0}");
    wait_until(|| !fixture.state.is_installing());
    assert_eq!(fixture.state.installs_failed(), 2);
    assert_eq!(held(&fixture, "late.cia"), 0);
    let home = ranged(&fixture, "/:api/install/tool.3dsx", b"0123456789", 0, 4);
    assert_eq!(home.status, 202);
    assert_eq!(held(&fixture, "tool.3dsx"), 4);
    assert_eq!(ranged(&fixture, "/:api/install/tool.3dsx", b"0123456789", 4, 10).status, 201);
    assert_eq!(fs::read(fixture.root.join("3ds/tool.3dsx")).unwrap(), b"0123456789");
    assert_eq!(ranged(&fixture, "/:api/install/hold.cia", &all, 0, 50_000).status, 202);
    let stale = ranged(&fixture, "/:api/install/stale.cia", &all, 0, 30_000);
    assert_eq!(stale.status, 202);
    let token = stale.headers["x-kgb-upload"].clone();
    assert_eq!(fixture.call("DELETE", "/:api/install/hold.cia", &[], b"").status, 204);
    assert_eq!(fixture.call("PUT", "/:api/install/stale.cia", &[], &all).status, 409);
    assert_eq!(fixture.call("PUT", "/:api/install/stale.cia", &[("X-KGB-Upload", &token)], &all).status, 201);
    assert_eq!(held(&fixture, "stale.cia"), 0);
}

#[test]
fn nothing_installs_on_a_critical_battery() {
    let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
    let mut system = HostSystem::default();
    system.info.battery = Some(10);
    let fixture = Fixture::configured(&quiet, system, None);
    let refused = fixture.call("PUT", "/:api/install/game.cia", &[], &cia(0x0004000000055D00, 1000));
    assert_eq!(refused.status, 409);
    assert!(refused.text().contains("battery critical"));
    assert_eq!(fixture.call("PUT", "/notes.txt", &[], b"still writable").status, 201);

    let mut system = HostSystem::default();
    system.info.battery = Some(10);
    system.info.is_charging = true;
    let fixture = Fixture::configured(&quiet, system, None);
    assert_eq!(fixture.call("PUT", "/:api/install/game.cia", &[], &cia(0x0004000000055D00, 1000)).status, 201);
}

#[test]
fn the_console_installs_from_the_card() {
    let fixture = Fixture::new();
    let installer = &fixture.installer;
    assert_eq!(fixture.call("MKCOL", "/apps", &[], b"").status, 201);
    assert_eq!(fixture.call("PUT", "/apps/tool.3dsx", &[], b"3DSX data").status, 201);
    assert_eq!(installer.place_homebrew("/apps/tool.3dsx").unwrap(), "/3ds/tool.3dsx");
    assert_eq!(fs::read(fixture.root.join("3ds/tool.3dsx")).unwrap(), b"3DSX data");
    assert_eq!(installer.place_homebrew("/3ds/tool.3dsx").unwrap_err().status(), 409);
    assert_eq!(installer.place_homebrew("/apps/tool.cia").unwrap_err().status(), 415);
    let title = 0x0004000000077700;
    let mut bytes = cia(title, 300_000);
    bytes[0x221C..0x221E].copy_from_slice(&0x0C21u16.to_be_bytes());
    assert_eq!(fixture.call("PUT", "/apps/game.cia", &[], &bytes).status, 201);
    let identity = installer.inspect("/apps/game.cia").unwrap();
    assert_eq!(identity, server::install::Identity { title, version: Some(0x0C21) });
    assert_eq!(fixture.call("PUT", "/apps/license.tik", &[], &ticket(title)).status, 201);
    let identity = installer.inspect("/apps/license.tik").unwrap();
    assert_eq!(identity, server::install::Identity { title, version: None });
    installer.install_file("/apps/game.cia", "game.cia", true).unwrap();
    wait_until(|| fixture.state.installs_ok() == 1);
    assert!(*fixture.system.installed.lock().unwrap() == bytes);
    wait_until(|| !fixture.root.join("apps/game.cia").exists());
}

#[test]
fn an_install_sent_during_a_ticket_sweep_is_spooled_and_runs_after_it() {
    let fixture = Fixture::new();
    let sweep = fixture.installer.hold().unwrap();
    let put = fixture.call("PUT", "/:api/install/game.cia", &[], &cia(0x0004000000077800, 1000));
    assert_eq!((put.status, put.text()), (202, r#"{"queued":true,"position":1}"#));
    let rows = fixture.call("GET", "/:api/transfers", &[], b"");
    let waiting = r#""kind":"queued","job":"queued","phase":"waiting","name":"game.cia""#;
    assert!(rows.text().contains(waiting), "{}", rows.text());
    assert_eq!(fixture.state.installs_ok(), 0, "nothing installs beside the sweep");
    drop(sweep);
    wait_until(|| fixture.state.installs_ok() == 1 && !fixture.state.is_installing());
}

#[test]
fn a_package_on_the_card_installs_from_a_request() {
    let fixture = Fixture::new();
    assert_eq!(fixture.call("MKCOL", "/apps", &[], b"").status, 201);
    let package = cia(0x0004000000077800, 1000);
    assert_eq!(fixture.call("PUT", "/apps/game.cia", &[], &package).status, 201);
    let queued = fixture.call("POST", "/:api/install?path=/apps/game.cia", &[], b"");
    assert_eq!((queued.status, queued.text()), (202, "{\"queued\":true}"));
    wait_until(|| fixture.state.installs_ok() == 1);
    assert!(*fixture.system.installed.lock().unwrap() == package);
    assert!(fixture.root.join("apps/game.cia").exists(), "the file stays unless asked to go");
    assert_eq!(fixture.call("POST", "/:api/install?path=/apps//./game.cia&delete=1", &[], b"").status, 202);
    wait_until(|| fixture.state.installs_ok() == 2 && !fixture.root.join("apps/game.cia").exists());
    assert!(fixture.logged().iter().any(|line| line.starts_with("INSTALL game.cia ")), "{:?}", fixture.logged());
}

#[test]
fn a_request_to_install_from_the_card_names_a_package_file() {
    let fixture = Fixture::new();
    assert_eq!(fixture.call("MKCOL", "/apps", &[], b"").status, 201);
    assert_eq!(fixture.call("PUT", "/apps/notes.txt", &[], b"text").status, 201);
    assert_eq!(fixture.call("PUT", "/apps/bad.cia", &[], b"not a CIA").status, 201);
    let asks = [
        ("POST", "/:api/install", 400, "missing_link"),
        ("POST", "/:api/install?path=/apps/../x.cia", 400, "invalid_path"),
        ("POST", "/:api/install?path=/apps/none.cia", 404, "not_found"),
        ("POST", "/:api/install?path=/apps", 415, "install_needs_file"),
        ("POST", "/:api/install?path=/apps/notes.txt", 415, "unsupported_package"),
        ("POST", "/:api/install?path=/apps/bad.cia", 415, "invalid_cia_header"),
        ("GET", "/:api/install?path=/apps/bad.cia", 405, "method_not_allowed"),
    ];
    for (method, path, status, code) in asks {
        let refused = fixture.call(method, path, &[], b"");
        let key = format!("{{\"code\":\"{code}\"");
        assert!(refused.status == status && refused.text().starts_with(&key), "{method} {path}: {}", refused.text());
    }
    assert!(fixture.state.finished_installs().is_empty() && fixture.state.transfers().is_empty());
}

#[test]
fn an_install_address_ends_in_one_package_name() {
    let fixture = Fixture::new();
    let package = cia(0x0004000000077900, 1000);
    for (path, code) in [
        ("/:api/install/", "missing_install_name"),
        ("/:api/install/a%2Fb.cia", "invalid_path"),
        ("/:api/install/..", "invalid_path"),
        ("/:api/install/what%3F.cia", "invalid_path"),
    ] {
        let refused = fixture.call("PUT", path, &[], &package);
        let key = format!("{{\"code\":\"{code}\"");
        assert!(refused.status == 400 && refused.text().starts_with(&key), "{path}: {}", refused.text());
    }
    assert!(fixture.state.finished_installs().is_empty());
    for (method, path, allow) in [("POST", "/:api/install/a.cia", "PUT, GET, DELETE"), ("PUT", "/:api/install", "POST")]
    {
        let refused = fixture.call(method, path, &[], b"");
        assert!(refused.status == 405 && refused.headers["allow"] == allow, "{method} {path}: {}", refused.status);
    }
    assert_eq!(held(&fixture, "never.cia"), 0);
    assert_eq!(fixture.call("DELETE", "/:api/install/never.cia", &[], b"").status, 204);
}

#[test]
fn installs_take_the_pin_like_the_rest_of_the_api() {
    let settings = Settings::default();
    let fixture = Fixture::configured(&settings, HostSystem::default(), None);
    let right = [("Authorization", "Basic dXNlcjoxMjM0NTY=")];
    let package = cia(0x0004000000077A00, 1000);
    for (method, path) in [
        ("PUT", "/:api/install/game.cia"),
        ("GET", "/:api/install/game.cia"),
        ("DELETE", "/:api/install/game.cia"),
        ("POST", "/:api/install?path=/game.cia"),
    ] {
        assert_eq!(fixture.call(method, path, &[], &package).status, 401, "{method} {path}");
    }
    assert!(fixture.system.titles(false).unwrap().is_empty());
    assert_eq!(fixture.call("PUT", "/:api/install/game.cia", &right, &package).status, 201);
    assert_eq!(fixture.call("POST", "/:api/install?path=/game.cia", &right, b"").status, 404);
}

#[test]
fn homebrew_upload_creates_missing_3ds_folder() {
    let fixture = Fixture::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !fixture.root.join("3ds/kgb/queue").is_dir() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    fs::remove_dir_all(fixture.root.join("3ds")).unwrap();
    let reply = fixture.call("PUT", "/:api/install/tool.3dsx", &[], b"3DSX");
    assert_eq!(reply.status, 201, "{}", reply.text());
    assert_eq!(fs::read(fixture.root.join("3ds/tool.3dsx")).unwrap(), b"3DSX");
}
