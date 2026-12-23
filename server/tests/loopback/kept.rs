//! The app's own files: changed on console; settings read there.

use std::fs;

use server::card::dirs;
use server::config::{Pin, Settings};
use server::homebrew::update::declined::DECLINED_FILE;
use server::host::HostSystem;
use server::platform::Fs;
use server::storage::{LAST_LINKS_FILE, STORES_FILE};

use crate::fixture::{Ask, Fixture, ask};
use crate::nand::{NAND_BASIC, NAND_PIN};

const SETTINGS: &str = "/3ds/kgb/settings.ini";
/// What a too long name leaves of the settings.
const BOUNDED_PART: &str = "/3ds/kgb/~F247846B0AB6C196467CD7E8E41027C7.part";
const BOUNDED_ASIDE: &str = "/3ds/kgb/.~F247846B0AB6C196467CD7E8E41027C7.kgb-old";
/// What only the settings file holds.
const PINS: &str = "app_password=kmtprvxehwqabzcn\nnand_pin=246810\n";
/// Each file the app trusts at start, with its bytes.
const KEPT: [(&str, &[u8]); 7] = [
    ("3ds/kgb/settings.ini", PINS.as_bytes()),
    ("3ds/kgb/resume", b"0\n0.25.0\n"),
    ("3ds/kgb/net-v1", b"ok"),
    ("3ds/kgb/homebrew.tsv", b"name\tversion\n"),
    ("3ds/kgb/homebrew.sha256", b"00\n"),
    ("3ds/kgb/homebrew-news.tsv", b"name\tseen\tmark\n"),
    ("3ds/kgb/games.checked", b"1795700000\n"),
];

/// A server over the app's files and a decoy folder.
fn console() -> Fixture {
    serving(Fixture::new())
}

fn serving(fixture: Fixture) -> Fixture {
    for (file, bytes) in KEPT {
        fs::write(fixture.root.join(file), bytes).unwrap();
    }
    fs::create_dir_all(fixture.root.join("folder")).unwrap();
    fs::write(fixture.root.join("folder/settings.ini"), b"debug=on\nnand=on\n").unwrap();
    fixture
}

#[test]
fn the_app_files_but_the_settings_can_be_read() {
    let fixture = console();
    for (file, bytes) in &KEPT[1..] {
        let path = format!("/{file}");
        assert_eq!(fixture.call("GET", &path, &[], b"").body, *bytes, "{path}");
        assert_eq!(fixture.call("HEAD", &path, &[], b"").status, 200, "{path}");
        assert_eq!(fixture.call("PROPFIND", &path, &[("Depth", "0")], b"").status, 207, "{path}");
        assert_eq!(fixture.call("GET", &format!("/:api/hash?path={path}"), &[], b"").status, 200, "{path}");
    }
    let copied = fixture.call("COPY", "/folder", &[("Destination", "/backup")], b"");
    assert_eq!(copied.status, 201, "{}", copied.text());
    assert_eq!(fs::read(fixture.root.join("backup/settings.ini")).unwrap(), b"debug=on\nnand=on\n");
}

#[test]
fn the_settings_cannot_be_read_in_any_form_yet_stay_listed() {
    let fixture = console();
    let away = [("Destination", "/stolen.ini")];
    let backup = [("Destination", "/backup")];
    for left in [BOUNDED_PART, BOUNDED_ASIDE] {
        fs::write(fixture.root.join(&left[1..]), PINS).unwrap();
    }
    let asks = [
        ask("GET", SETTINGS, &[], b""),
        ask("GET", "/3DS/KGB/SETTINGS.INI", &[], b""),
        ask("GET", "/3ds//kgb/./settings%2Eini?dl=1", &[], b""),
        ask("GET", "/3ds/kgb/%C5%BFettings.ini", &[], b""),
        ask("HEAD", SETTINGS, &[], b""),
        ask("GET", SETTINGS, &[("Range", "bytes=0-7")], b""),
        ask("GET", SETTINGS, &[("Range", "bytes=-9")], b""),
        ask("GET", SETTINGS, &[("Range", "bytes=999-")], b""),
        ask("GET", SETTINGS, &[("Accept", "text/html")], b""),
        ask("GET", "/:api/hash?path=/3ds/kgb/settings.ini", &[], b""),
        ask("GET", "/:api/hash?path=/3DS/KgB/Settings.ini&algo=crc32", &[], b""),
        ask("COPY", "/3ds/kgb", &backup, b""),
        ask("COPY", "/3DS", &backup, b""),
        ask("POST", "/:api/install?path=/3ds/KGB", &[], b""),
        ask("COPY", "/", &backup, b""),
        ask("GET", BOUNDED_PART, &[], b""),
        ask("HEAD", BOUNDED_ASIDE, &[], b""),
    ];
    for Ask { method, path, headers, body } in asks {
        let answer = fixture.call(method, path, headers, body);
        assert_eq!(answer.status, 403, "{method} {path}: {}", answer.text());
        let expected = if method == "HEAD" { "" } else { "settings.ini holds the app password and NAND PIN" };
        assert!(answer.text().contains(expected) && !answer.text().contains("kmtp"), "{method} {path}");
    }
    let copied = fixture.call("COPY", SETTINGS, &away, b"");
    assert_eq!((copied.status, copied.text()), (403, "settings change on the console, do it on the console"));
    assert!(!fixture.root.join("backup").exists() && !fixture.root.join("stolen.ini").exists());
    assert!(fixture.state.finished_installs().is_empty() && fixture.state.transfers().is_empty());
    let listed = fixture.call("GET", "/:api/ls?path=/3ds/kgb", &[], b"").text().to_string();
    assert!(listed.contains(&format!("\"name\":\"settings.ini\",\"dir\":false,\"size\":{}", PINS.len())), "{listed}");
    let found = fixture.call("PROPFIND", "/3ds/kgb", &[("Depth", "1")], b"").text().to_string();
    assert!(found.contains("<D:displayname>settings.ini</D:displayname>"), "{found}");
    let tree = fixture.call("GET", "/:api/tree?path=/3ds", &[], b"").text().to_string();
    assert!(tree.contains("\"path\":\"/3ds/kgb/settings.ini\",\"size\""), "{tree}");
    assert!(![listed, found, tree].iter().any(|text| text.contains("kmtp")));
}

#[test]
fn the_nand_pin_does_not_open_the_settings_either() {
    let settings = Settings { is_debug: true, is_nand_on: true, nand_pin: Pin::parse(NAND_PIN), ..Settings::default() };
    let fixture = serving(Fixture::configured(&settings, HostSystem::default(), None));
    let answer = fixture.call("GET", SETTINGS, &[NAND_BASIC], b"");
    assert_eq!(
        (answer.status, answer.text()),
        (403, "settings.ini holds the app password and NAND PIN, leave settings.ini out")
    );
    assert_eq!(fixture.call("GET", "/3ds/kgb/net-v1", &[NAND_BASIC], b"").body, b"ok");
}

#[test]
fn lists_of_links_are_neither_read_nor_changed() {
    let fixture = console();
    let token = b"https://example.com/a.cia?token=kmtprvx\n";
    for path in [LAST_LINKS_FILE, STORES_FILE] {
        fs::write(fixture.root.join(&path[1..]), token).unwrap();
        for (method, asked) in [("GET", path.to_string()), ("GET", format!("/:api/hash?path={path}"))] {
            let answer = fixture.call(method, &asked, &[], b"");
            let is_refused = answer.status == 403 && answer.text().contains("the links in it can hold a secret token");
            assert!(is_refused, "{asked}: {}", answer.text());
        }
        let (away, onto) = ([("Destination", "/moved.txt")], [("Destination", path)]);
        let changes = [
            ask("COPY", path, &away, b""),
            ask("MOVE", path, &away, b""),
            ask("COPY", "/folder/settings.ini", &onto, b""),
            ask("MOVE", "/folder/settings.ini", &onto, b""),
            ask("PUT", path, &[], b"https://example.com/b.cia\n"),
            ask("DELETE", path, &[], b""),
        ];
        for Ask { method, path, headers, body } in changes {
            let answer = fixture.call(method, path, headers, body);
            assert_eq!(answer.status, 403, "{method} {path}: {}", answer.text());
            assert!(answer.text().contains("settings change on the console"), "{method} {path}: {}", answer.text());
        }
        assert_eq!(fs::read(fixture.root.join(&path[1..])).unwrap(), token);
    }
    assert!(!fixture.root.join("moved.txt").exists() && fixture.root.join("folder/settings.ini").exists());
}

#[test]
fn every_change_of_an_app_file_or_its_folders_is_refused() {
    let fixture = console();
    let onto = [("Destination", SETTINGS)];
    let absolute = [("Destination", "http://localhost/3DS/kgb/Settings.ini")];
    let away = [("Destination", "/moved")];
    let over_folder = [("Destination", "/3ds/kgb"), ("Overwrite", "T")];
    let over_parent = [("Destination", "/3ds"), ("Overwrite", "T")];
    let resume = [("Content-Range", "bytes 0-1/4")];
    let asks = [
        ask("PUT", SETTINGS, &[], b"debug=on\nnand=on\n"),
        ask("PUT", "/3DS/KGB/SETTINGS.INI", &[], b"debug=on\nnand=on\n"),
        ask("PUT", SETTINGS, &resume, b"de"),
        ask("PUT", "/3ds/kgb/resume", &[], b"0\n0.1.0\n999999999\n"),
        ask("PUT", "/3ds/kgb/net-v1", &[], b"bad"),
        ask("PUT", "/3ds/kgb/homebrew.tsv", &[], b"checked\t9999999999\n"),
        ask("PUT", "/3ds/kgb/games.checked", &[], b"4102444800\n"),
        ask("DELETE", SETTINGS, &[], b""),
        ask("DELETE", "/3ds/kgb/homebrew.sha256", &[], b""),
        ask("DELETE", "/3ds/kgb", &[], b""),
        ask("DELETE", "/3ds", &[], b""),
        ask("MKCOL", SETTINGS, &[], b""),
        ask("MOVE", SETTINGS, &away, b""),
        ask("MOVE", "/3ds/kgb", &away, b""),
        ask("MOVE", "/3ds", &away, b""),
        ask("MOVE", "/folder/settings.ini", &onto, b""),
        ask("MOVE", "/folder", &over_folder, b""),
        ask("MOVE", "/folder", &over_parent, b""),
        ask("COPY", "/folder/settings.ini", &absolute, b""),
        ask("COPY", "/folder", &over_folder, b""),
        ask("COPY", SETTINGS, &away, b""),
        ask("POST", "/:api/install?path=/3ds/kgb/resume", &[], b""),
        ask("POST", "/:api/install?path=/3ds/kgb/resume&delete=1", &[], b""),
        ask("POST", "/:api/extract?path=/3ds/kgb/settings.ini", &[], b""),
        ask("PROPPATCH", SETTINGS, &[], b""),
        ask("LOCK", SETTINGS, &[], b""),
        ask("GET", "/:api/part?path=/3ds/kgb/settings.ini", &[], b""),
        ask("DELETE", "/:api/part?path=/3ds/kgb/resume", &[], b""),
        ask("PUT", BOUNDED_PART, &[], b"debug=on\n"),
        ask("DELETE", BOUNDED_ASIDE, &[], b""),
        // The short FAT name of `homebrew.sha256`.
        ask("PUT", "/3ds/kgb/HOMEBR~1.SHA", &[], b"ff\n"),
        ask("DELETE", "/3ds/kgb/HOMEBR~1.SHA", &[], b""),
        ask("MOVE", "/folder/settings.ini", &[("Destination", "/3ds/kgb/HOMEBR~1.SHA")], b""),
    ];
    for Ask { method, path, headers, body } in asks {
        let answer = fixture.call(method, path, headers, body);
        assert_eq!(answer.status, 403, "{method} {path}: {}", answer.text());
        assert!(answer.text().contains("settings change on the console"), "{method} {path}: {}", answer.text());
    }
    for (file, bytes) in KEPT {
        assert_eq!(fs::read(fixture.root.join(file)).unwrap(), bytes, "{file}");
    }
    assert!(!fixture.root.join("moved").exists() && fixture.root.join("folder/settings.ini").exists());
    assert!(!fixture.root.join("3ds/kgb/HOMEBR~1.SHA").exists());
    assert!(!fixture.root.join("3ds/kgb/.settings.ini.part").exists());
    assert!(fixture.state.finished_installs().is_empty() && fixture.state.transfers().is_empty());
}

#[test]
fn a_missing_app_file_is_not_made_and_its_neighbours_stay_open() {
    let fixture = console();
    fs::remove_file(fixture.root.join("3ds/kgb/resume")).unwrap();
    assert_eq!(fixture.call("PUT", "/3ds/kgb/resume", &[], b"0\n").status, 403);
    assert_eq!(fixture.call("LOCK", "/3ds/kgb/resume", &[], b"").status, 403);
    assert!(!fixture.root.join("3ds/kgb/resume").exists());
    assert_eq!(fixture.call("PUT", "/3ds/kgb/notes.txt", &[], b"mine").status, 201);
    assert_eq!(fixture.call("PUT", "/3ds/other.3dsx", &[], b"app").status, 201);
    assert_eq!(fixture.call("MKCOL", "/3ds/kgb/kept", &[], b"").status, 201);
    assert_eq!(fixture.call("MOVE", "/3ds/kgb/kept", &[("Destination", "/3ds/kgb/logs")], b"").status, 201);
    assert_eq!(fixture.call("DELETE", "/3ds/kgb/logs", &[], b"").status, 204);
    assert_eq!(fixture.call("DELETE", "/3ds/kgb/notes.txt", &[], b"").status, 204);
}

#[test]
fn a_releases_answer_is_given_on_the_console_alone() {
    let fixture = console();
    let folder = fixture.root.join("3ds/kgb/update");
    for is_there in [false, true] {
        if is_there {
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("declined"), b"1.0.0\n").unwrap();
        }
        let put = fixture.call("PUT", DECLINED_FILE, &[], b"99.0.0\n");
        assert_eq!(put.status, 403, "{}", put.text());
        assert_eq!(fixture.call("DELETE", dirs::UPDATE, &[], b"").status, 403);
    }
    assert_eq!(fs::read(folder.join("declined")).unwrap(), b"1.0.0\n");
}

#[test]
fn a_long_name_with_a_tilde_beside_them_is_an_ordinary_file() {
    let fixture = console();
    for name in ["readme~final.txt", "notes~2026-12-03.txt"] {
        let path = format!("/3ds/kgb/{name}");
        assert_eq!(fixture.call("PUT", &path, &[], b"mine").status, 201, "{path}");
        let read = fixture.call("GET", &path, &[], b"");
        assert_eq!((read.status, read.body.as_slice()), (200, b"mine".as_slice()), "{path}");
        assert_eq!(fixture.call("DELETE", &path, &[], b"").status, 204, "{path}");
    }
    // Eight and three letters may still name a kept file.
    fs::write(fixture.root.join("3ds/kgb/readme~a.txt"), b"mine").unwrap();
    assert_eq!(fixture.call("GET", "/3ds/kgb/readme~a.txt", &[], b"").status, 403);
}

#[test]
fn real_stand_in_short_aliases_of_kept_files_are_guarded() {
    let settings = Settings { is_pin_enabled: false, ..Settings::default() };
    let fixture = Fixture::over(&settings, HostSystem::default(), None, |fs| std::sync::Arc::new(fs.with_card_names()));
    let write = |path: &str, bytes: &[u8]| {
        let mut file = fixture.storages.create(path, Some(bytes.len() as u64)).unwrap();
        file.write(bytes).unwrap();
        file.finish().unwrap();
    };
    write("/3ds/kgb/homebrew.sha256", b"00\n");
    write("/3ds/kgb/titles-v1", b"titles\n");
    write("/3ds/kgb/settings.ini.part", PINS.as_bytes());
    write("/3ds/kgb/.settings.ini.kgb-old", PINS.as_bytes());

    // Each 8.3 alias resolves directly on the card.
    let aliases = [
        ("/3ds/kgb/HOMEBR~1.SHA", b"00\n".as_slice()),
        ("/3ds/kgb/TITLES~1", b"titles\n".as_slice()),
        ("/3ds/kgb/SETTIN~1.PAR", PINS.as_bytes()),
        ("/3ds/kgb/SETTIN~1.KGB", PINS.as_bytes()),
    ];
    for (alias, expected) in aliases {
        assert_eq!(server::card::read_capped(fixture.storages.as_ref(), alias, 128).unwrap(), expected, "{alias}");
    }

    // Network reads and writes to those real aliases are refused.
    for (alias, expected) in aliases {
        let read = fixture.call("GET", alias, &[], b"");
        assert_eq!(read.status, 403, "GET {alias}: {}", read.text());
        assert!(!read.text().contains("kmtp"), "GET {alias}");
        for method in ["PUT", "DELETE"] {
            let changed = fixture.call(method, alias, &[], b"tampered");
            assert_eq!(changed.status, 403, "{method} {alias}: {}", changed.text());
        }
        assert_eq!(server::card::read_capped(fixture.storages.as_ref(), alias, 128).unwrap(), expected, "{alias}");
    }
}
