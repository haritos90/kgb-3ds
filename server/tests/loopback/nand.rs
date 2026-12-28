//! NAND over the network: read-only when on, unknown when off.

use std::fs;
use std::path::Path;

use server::config::Settings;
use server::storage::Storage;

use crate::fixture::{Ask, Fixture, NAND_PIN, Response, ask, nand_root};

pub const SECRET: &[u8] = b"made-up system";
pub const KEY: &str = "/!ctrnand/rw/sys/notes.dat";
/// HTTP Basic with the NAND PIN a fixture shows.
pub const NAND_BASIC: (&str, &str) = ("Authorization", "Basic eDoyNDY4MTA=");

pub fn open() -> Settings {
    Settings { is_pin_enabled: false, is_debug: true, is_nand_on: true, ..Settings::default() }
}

/// `f.call` signed in with the NAND PIN.
pub fn call(fixture: &Fixture, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Response {
    let signed: Vec<(&str, &str)> = headers.iter().copied().chain([NAND_BASIC]).collect();
    fixture.call(method, path, &signed, body)
}

/// A server over the card and both NAND parts.
pub fn console(settings: &Settings) -> Fixture {
    let fixture = Fixture::with_nand(settings);
    fs::write(fixture.root.join("a.txt"), b"card").unwrap();
    fs::create_dir_all(fixture.root.join("!ctrnand")).unwrap();
    fs::write(fixture.root.join("!ctrnand/decoy.txt"), b"decoy").unwrap();
    for storage in [Storage::CtrNand, Storage::TwlNand] {
        let root = nand_root(&fixture.root, storage);
        fs::create_dir_all(root.join("rw/sys")).unwrap();
        fs::write(root.join("rw/sys/notes.dat"), SECRET).unwrap();
    }
    fixture
}

/// Every file below `dir`, as paths from it.
fn files_below(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .flat_map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                files_below(&path).into_iter().map(|inner| format!("{name}/{inner}")).collect()
            } else {
                vec![name]
            }
        })
        .collect();
    found.sort();
    found
}

#[test]
fn nand_is_read_by_listing_download_range_and_checksum() {
    let fixture = console(&open());
    let root = call(&fixture, "GET", "/:api/ls?path=/", &[], b"").text().to_string();
    assert!(root.contains("\"read_only\":false"), "{root}");
    assert!(root.contains("{\"name\":\"!ctrnand\",\"dir\":true,\"read_only\":true}"), "{root}");
    assert!(root.contains("{\"name\":\"!twlnand\",\"dir\":true,\"read_only\":true}"), "{root}");
    assert!(!root.contains("decoy") && root.matches("!ctrnand").count() == 1, "{root}");
    let system = call(&fixture, "GET", "/:api/ls?path=/!ctrnand/rw/sys", &[], b"");
    assert_eq!(system.status, 200);
    assert!(system.text().starts_with("{\"path\":\"/!ctrnand/rw/sys\",\"read_only\":true,"), "{}", system.text());
    assert!(system.text().contains("\"name\":\"notes.dat\",\"dir\":false,\"size\":14"), "{}", system.text());
    let whole = call(&fixture, "GET", KEY, &[], b"");
    assert_eq!((whole.status, whole.body.as_slice()), (200, SECRET));
    assert_eq!(whole.headers["accept-ranges"], "bytes");
    let part = call(&fixture, "GET", KEY, &[("Range", "bytes=8-")], b"");
    assert_eq!((part.status, part.text()), (206, "system"));
    assert_eq!(part.headers["content-range"], "bytes 8-13/14");
    let head = call(&fixture, "HEAD", "/!twlnand/rw/sys/notes.dat", &[], b"");
    assert_eq!((head.status, head.headers["content-length"].as_str()), (200, "14"));
    let found = call(&fixture, "PROPFIND", "/!ctrnand/", &[("Depth", "1")], b"");
    assert_eq!(found.status, 207);
    assert!(found.text().contains("<D:href>/!ctrnand/</D:href>"), "{}", found.text());
    assert!(found.text().contains("<D:displayname>!ctrnand</D:displayname>"), "{}", found.text());
    assert!(found.text().contains("<D:href>/!ctrnand/rw/</D:href>"), "{}", found.text());
    let top = call(&fixture, "PROPFIND", "/", &[("Depth", "1")], b"");
    assert!(top.text().contains("<D:href>/!twlnand/</D:href>") && !top.text().contains("decoy"), "{}", top.text());
    let tree = call(&fixture, "GET", "/:api/tree?path=/!twlnand", &[], b"");
    assert!(tree.text().contains("{\"path\":\"/!twlnand/rw/sys/notes.dat\",\"size\":14}"), "{}", tree.text());
    let hash = call(&fixture, "GET", &format!("/:api/hash?path={KEY}&algo=crc32"), &[], b"");
    assert_eq!(hash.status, 200, "{}", hash.text());
    assert!(hash.text().contains(&format!("\"crc32\":\"{:08x}\"", crc32fast::hash(SECRET))), "{}", hash.text());
    assert!(!call(&fixture, "GET", "/:api/recent", &[], b"").text().contains(r#""kind":"hash""#));
    let page = call(&fixture, "GET", "/!ctrnand/rw/", &[("Accept", "text/html")], b"");
    assert!(page.status == 200 && page.text().contains("<html"));
}

#[test]
fn a_folder_that_cannot_be_read_ends_its_part_of_the_walk() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = console(&open());
    let locked = nand_root(&fixture.root, Storage::CtrNand).join("rw/private");
    fs::create_dir_all(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let tree = call(&fixture, "GET", "/:api/tree?path=/!ctrnand", &[], b"").text().to_string();
    let found = call(&fixture, "PROPFIND", "/!ctrnand/rw/private", &[("Depth", "1")], b"");
    let listed = call(&fixture, "GET", "/:api/ls?path=/!ctrnand/rw/private", &[], b"").status;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(tree.contains("{\"path\":\"/!ctrnand/rw/private\",\"dir\":true}\n"), "{tree}");
    assert!(tree.contains("{\"path\":\"/!ctrnand/rw/private\",\"code\":"), "{tree}");
    assert!(tree.contains("{\"path\":\"/!ctrnand/rw/sys/notes.dat\",\"size\":14}"), "{tree}");
    assert!(found.status == 207 && found.text().ends_with("</D:multistatus>"), "{}", found.text());
    assert_eq!(found.text().matches("<D:response>").count(), 1, "{}", found.text());
    assert_eq!(listed, 403);
}

#[test]
fn every_change_into_or_out_of_nand_is_refused() {
    let fixture = console(&open());
    let into = [("Destination", "/!ctrnand/a.txt")];
    let absolute = [("Destination", "http://localhost/%21twlnand/rw/a.txt")];
    let out = [("Destination", "/stolen")];
    let resume = [("Content-Range", "bytes 0-1/4")];
    let asks = [
        ask("PUT", KEY, &[], b"overwritten"),
        ask("PUT", "/!twlnand/new.bin", &[], b"new"),
        ask("PUT", "/!ctrnand/rw/._junk", &[], b"junk"),
        ask("PUT", "/!ctrnand/rw/part.bin", &resume, b"pa"),
        ask("DELETE", KEY, &[], b""),
        ask("DELETE", "/!twlnand/rw", &[], b""),
        ask("DELETE", "/!ctrnand", &[], b""),
        ask("MKCOL", "/!ctrnand/made", &[], b""),
        ask("MKCOL", "/!twlnand", &[], b""),
        ask("MOVE", "/a.txt", &into, b""),
        ask("COPY", "/a.txt", &absolute, b""),
        ask("MOVE", KEY, &out, b""),
        ask("COPY", KEY, &out, b""),
        ask("COPY", "/!ctrnand/title", &out, b""),
        ask("POST", "/:api/install?path=/!ctrnand/rw/sys/notes.dat&delete=1", &[], b""),
        ask("POST", "/:api/install?path=/!ctrnand/rw/sys/notes.dat", &[], b""),
        ask("POST", "/:api/extract?path=/!ctrnand/rw/sys/notes.dat", &[], b""),
        ask("PROPPATCH", KEY, &[], b""),
        ask("LOCK", KEY, &[], b""),
        ask("LOCK", "/!ctrnand/locked.txt", &[], b""),
        ask("GET", "/:api/part?path=/!ctrnand/rw/sys/notes.dat", &[], b""),
        ask("POST", "/:api/part?path=/!ctrnand/rw/sys/notes.dat", &[], b""),
        ask("DELETE", "/:api/part?path=/!twlnand/rw/sys/notes.dat", &[], b""),
    ];
    for Ask { method, path, headers, body } in asks {
        let answer = call(&fixture, method, path, headers, body);
        assert_eq!(answer.status, 403, "{method} {path}: {}", answer.text());
        assert_eq!(
            answer.text(),
            if path.starts_with("/:api/") {
                "{\"code\":\"nand_read_only\",\"error\":\"NAND is read-only\",\"fix\":\"Do it on the console\"}"
            } else {
                "NAND is read-only, do it on the console"
            }
        );
    }
    for path in ["/:ctrnand/rw/sys/notes.dat", "/%3Atwlnand/rw", "/../!ctrnand/rw"] {
        assert_eq!(call(&fixture, "GET", path, &[], b"").status, 400, "{path}");
        assert_eq!(call(&fixture, "DELETE", path, &[], b"").status, 400, "{path}");
    }
    assert_eq!(call(&fixture, "GET", "/:api/ls?path=/:ctrnand", &[], b"").status, 400);
    for storage in [Storage::CtrNand, Storage::TwlNand] {
        let root = nand_root(&fixture.root, storage);
        assert_eq!(files_below(&root), ["rw/sys/notes.dat"], "{storage:?}");
        assert_eq!(fs::read(root.join("rw/sys/notes.dat")).unwrap(), SECRET);
    }
    assert_eq!(files_below(&fixture.root.join("!ctrnand")), ["decoy.txt"]);
    assert!(!fixture.root.join("stolen").exists() && fixture.root.join("a.txt").exists());
    assert!(fixture.state.finished_installs().is_empty() && fixture.state.transfers().is_empty());
}

#[test]
fn nand_is_unknown_while_access_is_off() {
    let fixture = console(&Settings { is_nand_on: false, ..open() });
    let reads = [
        ask("GET", KEY, &[], b""),
        ask("GET", "/!ctrnand/decoy.txt", &[], b""),
        ask("HEAD", "/!twlnand/rw/sys/notes.dat", &[], b""),
        ask("GET", "/!ctrnand/", &[("Accept", "text/html")], b""),
        ask("PROPFIND", "/!ctrnand", &[("Depth", "1")], b""),
        ask("GET", "/:api/ls?path=/!twlnand", &[], b""),
        ask("GET", "/:api/tree?path=/!ctrnand", &[], b""),
        ask("GET", "/:api/hash?path=/!ctrnand/rw/sys/notes.dat", &[], b""),
    ];
    let writes = [
        ask("PUT", "/!ctrnand/new.bin", &[], b"new"),
        ask("DELETE", KEY, &[], b""),
        ask("MKCOL", "/!twlnand/made", &[], b""),
        ask("MOVE", "/a.txt", &[("Destination", "/!ctrnand/a.txt")], b""),
        ask("COPY", KEY, &[("Destination", "/stolen")], b""),
        ask("LOCK", "/!ctrnand/x", &[], b""),
        ask("DELETE", "/:api/part?path=/!ctrnand/x", &[], b""),
    ];
    for Ask { method, path, headers, body } in reads.into_iter().chain(writes) {
        let answer = call(&fixture, method, path, headers, body);
        assert_eq!(answer.status, 404, "{method} {path}: {}", answer.text());
        assert!(
            !answer.body.windows(SECRET.len()).any(|w| w == SECRET) && !answer.text().contains("NAND"),
            "{method} {path}"
        );
    }
    let root = call(&fixture, "GET", "/:api/ls?path=/", &[], b"");
    assert!(!root.text().contains("nand") && !root.text().contains("decoy"), "{}", root.text());
    let top = call(&fixture, "PROPFIND", "/", &[("Depth", "1")], b"");
    assert!(!top.text().contains("nand"), "{}", top.text());
    assert!(!call(&fixture, "GET", "/:api/tree?path=/", &[], b"").text().contains("nand"));
    // The share follows the setting at once.
    fixture.state.set_settings(open());
    fixture.show_nand_pin(0, NAND_PIN);
    assert_eq!(call(&fixture, "GET", KEY, &[], b"").body, SECRET);
    fixture.state.set_settings(Settings { is_debug: false, ..open() });
    assert_eq!(call(&fixture, "GET", KEY, &[], b"").status, 404);
    assert!(fixture.root.join("a.txt").exists() && !fixture.root.join("stolen").exists());
    assert_eq!(files_below(&nand_root(&fixture.root, Storage::CtrNand)), ["rw/sys/notes.dat"]);
}
