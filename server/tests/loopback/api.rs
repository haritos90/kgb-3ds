//! The JSON API: listings, facts, checksums, power, speed tests.

use std::sync::mpsc;

use server::config::Settings;
use server::failure::Failure;
use server::host::HostSystem;
use server::message::Level;
use server::platform::{Media, Power};
use server::state::Kind;
use server::state::Note;

use crate::fixture::{Client, Fixture, Held, cia, spawn, wait_until};
use crate::waiting::PATIENCE;
use std::fs;

#[test]
fn api_listing_tree_info_and_web() {
    let fixture = Fixture::new();
    fixture.call("MKCOL", "/Zed", &[], b"");
    fixture.call("PUT", "/b", &[], b"two");
    fixture.call("PUT", "/A", &[], b"one");
    fixture.call("PUT", "/Zed/deep", &[], b"nested");
    let ls = fixture.call("GET", "/:api/ls?path=%2F", &[], b"");
    assert_eq!(ls.status, 200);
    assert_eq!(ls.headers["cache-control"], "no-store");
    assert!(!ls.text().contains("!install"), "{}", ls.text());
    assert!(ls.text().find("Zed").unwrap() < ls.text().find("\"A\"").unwrap());
    assert!(ls.text().find("\"A\"").unwrap() < ls.text().find("\"b\"").unwrap());
    assert_eq!(fixture.call("GET", "/", &[], b"").text(), ls.text());
    let tree = fixture.call("GET", "/:api/tree?path=/Zed&depth=0", &[], b"");
    assert_eq!(tree.text(), "{\"path\":\"/Zed\",\"dir\":true}\n");
    assert!(
        fixture.call("GET", "/:api/tree?path=/Zed", &[], b"").text().contains("{\"path\":\"/Zed/deep\",\"size\":6}")
    );
    fixture.call("MKCOL", "/Zed/sub", &[], b"");
    fixture.call("PUT", "/Zed/sub/leaf", &[], b"x");
    assert!(!fixture.call("GET", "/:api/tree?path=/Zed&depth=1", &[], b"").text().contains("leaf"));
    let whole = fixture.call("GET", "/:api/tree?path=/Zed", &[], b"").text().to_string();
    assert!(whole.find("\"/Zed/sub\"").unwrap() < whole.find("\"/Zed/sub/leaf\"").unwrap());
    let info = fixture.call("GET", "/:api/info", &[], b"");
    for key in [
        "name",
        "version",
        "model",
        "new3ds",
        "firmware",
        "ip",
        "port",
        "uptime",
        "connections",
        "devices",
        "rx",
        "tx",
        "sd",
        "nand",
        "battery",
        "charging",
        "battery_lasts_bytes",
        "wifi",
        "installs",
        "settings",
        "marks",
        "debug",
    ] {
        assert!(info.text().contains(&format!("\"{key}\":")), "{key}");
    }
    assert!(fixture.call("GET", "/:api/log?since=0", &[], b"").text().contains("PUT /b"));
    assert!(fixture.call("GET", "/:api/log?since=99999", &[], b"").text().contains("\"lines\":[]"));
    assert_eq!(fixture.call("GET", "/:api/transfers", &[], b"").text(), "[]");
    let recent = fixture.call("GET", "/:api/recent", &[], b"");
    assert!(recent.text().contains(r#"{"own":true,"kind":"new_folder","name":"/Zed","#), "{}", recent.text());
    assert_eq!(fixture.call("GET", "/:api/titles", &[], b"").text(), "{\"reading\":0,\"titles\":[]}");
    assert_eq!(fixture.call("POST", "/:api/cancel", &[], b"").text(), "{\"cancelled\":0,\"skipped\":0}");
    assert_eq!(fixture.call("POST", "/:api/cancel?id=9999", &[], b"").text(), "{\"cancelled\":0,\"skipped\":0}");
    assert_eq!(fixture.call("GET", "/:api/missing", &[], b"").status, 404);
    assert_eq!(fixture.call("POST", "/:api/info", &[], b"").status, 405);
    assert_eq!(fixture.call("DELETE", "/:api/titles/0004000000000001?media=sd", &[], b"").status, 404);
    for system in ["0004013000001502?media=nand", "0004001000021000?media=nand", "0004800542383841?media=nand"] {
        assert_eq!(fixture.call("DELETE", &format!("/:api/titles/{system}"), &[], b"").status, 403);
    }
    let types = fixture.call("GET", "/:api/types", &[], b"");
    assert!(types.text().starts_with("{\"install\":\".cia,.tik,.3dsx,"), "{}", types.text());
    let kinds = "\"archives\":\".zip,.7z,.rar\",\"pictures\":\".bmp,.gif,.jpg,.jpeg,.mpo,.png\"";
    assert!(types.text().contains(kinds), "{}", types.text());
    let plain = fixture.call("GET", "/Zed", &[("Accept", "text/html")], b"");
    assert!(plain.text().contains("<!doctype html>") && plain.text().ends_with("</html>\n"));
    assert!(!plain.headers.contains_key("content-encoding"));
    let zipped = fixture.call("GET", "/Zed", &[("Accept", "text/html"), ("Accept-Encoding", "br, gzip")], b"");
    assert_eq!(zipped.headers["content-encoding"], "gzip");
    assert!(zipped.body.len() < plain.body.len() / 2);
    let inflated = miniz_oxide::inflate::decompress_to_vec(&zipped.body[10..zipped.body.len() - 8]).unwrap();
    assert_eq!(inflated, plain.body);
    let tag = &zipped.headers["etag"];
    let same = fixture.call("GET", "/Zed", &[("Accept", "text/html"), ("If-None-Match", tag)], b"");
    assert_eq!((same.status, same.body.len(), same.headers["etag"].as_str()), (304, 0, tag.as_str()));
    let head = fixture.call("HEAD", "/Zed", &[("Accept", "text/html"), ("Accept-Encoding", "gzip")], b"");
    assert_eq!((head.status, head.body.len()), (200, 0));
    fixture.state.edit_settings(|settings| settings.has_web_page = false);
    assert_eq!(fixture.call("GET", "/", &[("Accept", "text/html")], b"").status, 404);
}

#[test]
fn every_api_read_answers_as_its_kind_and_is_never_kept() {
    let fixture = Fixture::configured(
        &Settings { is_pin_enabled: false, is_debug: true, ..Settings::default() },
        HostSystem::default(),
        None,
    );
    fixture.call("PUT", "/a.txt", &[], b"a");
    let (object, list, lines) = ("{", "[", "{\"path\":");
    let json = "application/json; charset=utf-8";
    let kinds = [
        ("info", json, object),
        ("types", json, object),
        ("ls", json, object),
        ("transfers", json, list),
        ("recent", json, list),
        ("titles", json, object),
        ("log", json, object),
        ("hash?path=/a.txt", json, object),
        ("part?path=/a.txt", json, object),
        ("debug/tune", json, object),
        ("tree?path=/", "application/x-ndjson; charset=utf-8", lines),
    ];
    for (endpoint, kind, start) in kinds {
        let response = fixture.call("GET", &format!("/:api/{endpoint}"), &[], b"");
        let fields =
            (response.status, response.headers["content-type"].as_str(), response.headers["cache-control"].as_str());
        assert_eq!(fields, (200, kind, "no-store"), "{endpoint}");
        assert!(response.text().starts_with(start), "{endpoint}: {}", response.text());
    }
    let tree = fixture.call("GET", "/:api/tree?path=/", &[], b"");
    assert!(tree.text().lines().all(|line| line.starts_with('{') && line.ends_with('}')), "{}", tree.text());
    let refused = fixture.call("POST", "/:api/info", &[], b"");
    assert_eq!((refused.status, refused.headers["allow"].as_str()), (405, "GET"));
    assert!(refused.text().starts_with("{\"code\":\"method_not_allowed\""), "{}", refused.text());
}

#[test]
fn checksums_and_power_actions() {
    let fixture = Fixture::new();
    fixture.call("PUT", "/hello.txt", &[], b"hello world");
    let both = fixture.call("GET", "/:api/hash?path=/hello.txt", &[], b"");
    assert_eq!(both.status, 200);
    assert!(both.text().contains("\"crc32\":\"0d4a1185\""));
    assert!(both.text().contains("b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"));
    let crc = fixture.call("GET", "/:api/hash?path=/hello.txt&algo=crc32", &[], b"");
    assert!(crc.text().contains("crc32") && !crc.text().contains("sha256"));
    assert_eq!(fixture.call("GET", "/:api/hash?path=/", &[], b"").status, 409);
    assert_eq!(fixture.call("GET", "/:api/hash?path=/missing", &[], b"").status, 404);
    assert_eq!(fixture.call("GET", "/:api/hash?path=/hello.txt&algo=md4", &[], b"").status, 400);
    // Too long to end before it is cancelled.
    fs::File::create(fixture.root.join("big.bin")).unwrap().set_len(32 << 30).unwrap();
    let port = fixture.server.port();
    let (send, receive) = mpsc::channel();
    spawn(move || send.send(Client::new(port).request("GET", "/:api/hash?path=/big.bin", &[], b"").status).unwrap());
    wait_until(|| fixture.state.transfers().iter().any(|transfer| transfer.job().kind == Kind::Hash));
    let listed = fixture.call("GET", "/:api/transfers", &[], b"");
    let row = "\"kind\":\"hash\",\"job\":\"hash\",\"phase\":\"running\",\"name\":\"/big.bin\"";
    assert!(listed.text().contains(row), "{}", listed.text());
    let id = fixture.state.transfers().iter().find(|transfer| transfer.job().kind == Kind::Hash).unwrap().id();
    assert_eq!(fixture.call("POST", &format!("/:api/cancel?id={id}"), &[], b"").status, 200);
    assert_eq!(receive.recv_timeout(PATIENCE).unwrap(), 409);

    assert_eq!(fixture.call("GET", "/:api/reboot", &[], b"").status, 405);
    assert_eq!(fixture.call("POST", "/:api/launch?id=0004000000055D00&media=sd", &[], b"").status, 404);
    assert_eq!(fixture.call("POST", "/:api/launch?id=0004001000021000&media=nand", &[], b"").status, 400);
    assert_eq!(fixture.call("PUT", "/:api/install/game.cia", &[], &cia(0x0004000000055D00, 1000)).status, 201);
    let slow = Held::install(&fixture, "slow.cia", &cia(0x0004000000000100, 2 << 20));
    // The install before this one may still be listed.
    wait_until(|| fixture.state.transfers().iter().any(|transfer| transfer.job().package() == Some("slow.cia")));
    assert_eq!(fixture.call("POST", "/:api/poweroff", &[], b"").status, 409);
    assert_eq!(slow.finish(), 201);
    assert_eq!(fixture.call("POST", "/:api/launch?id=0004000000055D00&media=sd", &[], b"").status, 202);
    assert_eq!(fixture.call("POST", "/:api/reboot", &[], b"").status, 409);
    assert_eq!(fixture.call("PUT", "/late.txt", &[], b"x").status, 503);
    assert_eq!(fixture.call("PUT", "/:api/install/late.cia", &[], &cia(0x0004000000000500, 1000)).status, 503);
    fixture.state.reopen();
    assert_eq!(fixture.call("POST", "/:api/reboot", &[], b"").status, 202);
    assert_eq!(*fixture.system.power.lock().unwrap(), [Power::Launch(0x0004000000055D00, Media::Sd), Power::Reboot]);
}

#[test]
fn a_ds_type_app_is_launched_and_the_systems_own_is_refused() {
    let fixture =
        Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, HostSystem::default(), None);
    assert_eq!(fixture.call("PUT", "/:api/install/menu.cia", &[], &cia(0x0004800448524541, 1000)).status, 201);
    let titles = fixture.call("GET", "/:api/titles", &[], b"");
    assert!(titles.text().contains(r#""id":"0004800448524541","media":"nand""#), "{}", titles.text());
    assert!(titles.text().contains(r#""launchable":true"#), "{}", titles.text());
    assert!(titles.text().contains(r#""state":null"#), "its files are not known: {}", titles.text());
    assert!(!titles.text().contains("on_home"), "{}", titles.text());
    fixture.state.set_settings(Settings { is_pin_enabled: false, is_debug: true, ..Settings::default() });
    let debug = fixture.call("GET", "/:api/titles", &[], b"");
    assert!(debug.text().contains(r#""on_home":"unknown""#), "only with debug on: {}", debug.text());
    let system = fixture.call("POST", "/:api/launch?id=0004800542383841&media=nand", &[], b"");
    assert!(system.status == 400 && system.text().contains("not_launchable"), "{}", system.text());
    assert_eq!(fixture.call("POST", "/:api/launch?id=0004800448524541&media=nand", &[], b"").status, 202);
    assert_eq!(*fixture.system.power.lock().unwrap(), [Power::Launch(0x0004800448524541, Media::Nand)]);
}

#[test]
fn twilight_menu_is_launched_only_with_its_program_on_the_card() {
    let fixture =
        Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, HostSystem::default(), None);
    assert_eq!(fixture.call("PUT", "/:api/install/menu.cia", &[], &cia(0x0004800453524C41, 1000)).status, 201);
    let state = || fixture.call("GET", "/:api/titles", &[], b"").text().to_string();
    let launch = || fixture.call("POST", "/:api/launch?id=0004800453524C41&media=nand", &[], b"");
    assert!(state().contains(r#""state":"files_missing""#), "{}", state());
    let refused = launch();
    assert!(refused.status == 404 && refused.text().contains("twilight_files_missing"), "{}", refused.text());
    assert!(fixture.system.power.lock().unwrap().is_empty());
    for folder in ["/_nds", "/_nds/TWiLightMenu"] {
        assert_eq!(fixture.call("MKCOL", folder, &[], b"").status, 201);
    }
    assert_eq!(fixture.call("PUT", "/_nds/TWiLightMenu/main.srldr", &[], &vec![0; 20 << 10]).status, 201);
    assert!(state().contains(r#""state":"ready""#), "{}", state());
    assert_eq!(launch().status, 202);
}

#[test]
fn a_launch_under_a_closed_lid_answers_that_it_waits() {
    let fixture =
        Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, HostSystem::default(), None);
    assert_eq!(fixture.call("PUT", "/:api/install/game.cia", &[], &cia(0x0004000000055D00, 1000)).status, 201);
    let launch = "/:api/launch?id=0004000000055D00&media=sd";
    let open = fixture.call("POST", launch, &[], b"");
    assert_eq!((open.status, open.text()), (202, "{\"ok\":true}"));
    fixture.state.reopen();
    fixture.state.show_lid_closed(true);
    let closed = fixture.call("POST", launch, &[], b"");
    assert_eq!((closed.status, closed.text()), (202, "{\"ok\":true,\"waits\":\"lid\"}"));
    fixture.state.reopen();
    // Only a jump into a title waits.
    let reboot = fixture.call("POST", "/:api/reboot", &[], b"");
    assert_eq!((reboot.status, reboot.text()), (202, "{\"ok\":true}"));
}

#[test]
fn no_request_turns_the_debug_options_on_or_finds_them_off() {
    let fixture = Fixture::new();
    for (method, path, status) in [
        ("GET", "/:api/debug/tune", 404),
        ("POST", "/:api/debug/tune?debug=on", 404),
        ("POST", "/:api/debug/card", 404),
        ("POST", "/:api/debug/internet", 404),
        ("GET", "/:api/debug/speed", 404),
        ("POST", "/:api/debug?value=on", 404),
        ("POST", "/:api/settings?debug=on", 404),
        ("POST", "/:api/web_theme?value=dark&debug=on", 204),
        ("PUT", "/3ds/kgb/settings.ini", 403),
    ] {
        assert_eq!(fixture.call(method, path, &[], b"debug=on\n").status, status, "{method} {path}");
        assert!(!fixture.state.settings().is_debug, "{method} {path}");
    }
}

#[test]
fn paced_transfers_and_speed_endpoints() {
    let plain = Fixture::new();
    for (method, path) in
        [("GET", "/:api/debug/tune"), ("PUT", "/:api/debug/null"), ("GET", "/:api/debug/zeros?size=1")]
    {
        assert_eq!(plain.call(method, path, &[], b"x").status, 404);
    }
    let settings = Settings { is_pin_enabled: false, is_debug: true, ..Settings::default() };
    let fixture = Fixture::configured(&settings, HostSystem::default(), None);
    let tuned = fixture.call("POST", "/:api/debug/tune?read=4096&write=4096&read_pause=1&write_pause=1", &[], b"");
    assert_eq!(tuned.status, 200);
    assert!(tuned.text().contains("\"read\":4096") && tuned.text().contains("\"write_pause\":1"));
    let body: Vec<u8> = (0..700_001).map(|i| (i % 251) as u8).collect();
    assert_eq!(fixture.call("PUT", "/paced.bin", &[], &body).status, 201);
    assert_eq!(fixture.call("GET", "/paced.bin", &[], b"").body, body);
    let sunk = fixture.call("PUT", "/:api/debug/null", &[], &body);
    assert_eq!(sunk.status, 200);
    assert!(sunk.text().contains("\"bytes\":700001"));
    let zeros = fixture.call("GET", "/:api/debug/zeros?size=300000", &[], b"");
    assert_eq!(zeros.body.len(), 300_000);
    assert!(zeros.body.iter().all(|byte| *byte == 0));
    assert_eq!(fixture.call("GET", "/:api/debug/zeros?size=x", &[], b"").status, 400);
    assert_eq!(fixture.call("GET", "/:api/debug/null", &[], b"").status, 405);
    assert!(fixture.call("GET", "/:api/debug/tune", &[], b"").text().contains("\"reads\":"));
}

#[test]
fn the_log_api_carries_each_line_with_its_type() {
    let fixture = Fixture::new();
    // The first request logs its own device.
    fixture.call("GET", "/:api/info", &[], b"");
    let seq = || fixture.state.with_log_since(0, |fresh| fresh.seq);
    wait_until(|| seq() == 1);
    let before = seq();
    fixture.state.log(Note::device_connected("a \"b\""));
    fixture.state.log(Note::dav_folder_made("/c"));
    fixture.state.log(Note::wifi_lost("Home"));
    fixture.state.log(Note::list_failed("/d", Failure::NotFound));
    let all = fixture.call("GET", "/:api/log", &[], b"");
    assert_eq!(all.status, 200);
    let body = all.text();
    let lines = [
        ("info", "normal", "Device a \\\"b\\\" connected"),
        ("success", "normal", "MKCOL /c"),
        ("warning", "key", "WIFI Home lost"),
        ("error", "key", "LIST /d: not found"),
    ];
    let head = format!("{{\"seq\":{},\"level\":\"normal\",\"lines\":[{{\"time\":\"", before + 4);
    assert!(body.starts_with(&head), "{body}");
    let mut at = 0;
    for (kind, level, text) in lines {
        let field = format!("\"type\":\"{kind}\",\"level\":\"{level}\",\"text\":\"{text}\",\"values\":{{");
        at += body[at..].find(&field).unwrap_or_else(|| panic!("{field} in order: {body}"));
    }
    let after = fixture.call("GET", &format!("/:api/log?since={}", before + 3), &[], b"");
    let since = after.text();
    assert!(since.contains("\"lines\":[{") && since.matches("\"type\"").count() == 1, "{since}");
    let values = r#""values":{"path":"/d","cause":{"code":"not_found","error":"Not found","fix":"Check the path"}}}]}"#;
    assert!(
        since.ends_with(&format!(r#""type":"error","level":"key","text":"LIST /d: not found",{values}"#)),
        "{since}"
    );
}

#[test]
fn the_log_api_names_the_log_screens_level() {
    let fixture = Fixture::new();
    let level = |fixture: &Fixture| fixture.call("GET", "/:api/log?since=99999", &[], b"").text().to_string();
    assert!(level(&fixture).contains("\"level\":\"normal\""));
    fixture.state.edit_settings(|settings| settings.system_log = Some(Level::Key));
    assert!(level(&fixture).contains("\"level\":\"key\""));
    fixture.state.edit_settings(|settings| settings.is_debug = true);
    assert!(level(&fixture).contains("\"level\":\"key\""));
    fixture.state.edit_settings(|settings| settings.system_log = None);
    assert!(level(&fixture).contains("\"level\":\"verbose\""));
}
