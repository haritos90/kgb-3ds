//! No spelling, route or verb gets the files' bytes.

use std::fs;

use sha2::Digest;

use server::bytes::hex;

use super::{TWL_UNIQUE, UNIQUE, all_unique, bytes_of, console, part_of, shows_bytes};
use crate::fixture::{Response, nand_root};
use crate::nand::call;

/// The CRC-32 and SHA-256 of each file, as hex.
fn digests() -> Vec<String> {
    let both = |file: &&str| {
        let bytes = bytes_of(file);
        [format!("{:08x}", crc32fast::hash(&bytes)), hex(&sha2::Sha256::digest(&bytes)).to_lowercase()]
    };
    UNIQUE.iter().chain(&TWL_UNIQUE).flat_map(both).collect()
}

/// Whether `response` carries a file's bytes or their digest.
fn carries(response: &Response, digests: &[String]) -> bool {
    let text = String::from_utf8_lossy(&response.body).to_lowercase();
    shows_bytes(response) || digests.iter().any(|digest| text.contains(digest.as_str()))
}

/// Ways to write `file`'s path, each through another layer.
#[expect(clippy::large_unopt_stack_frames, reason = "host-only test builds URL path table")]
fn forms(area: &str, file: &str) -> Vec<String> {
    let (folder, name) = file.rsplit_once('/').unwrap();
    let encoded: String = area.bytes().flat_map(|byte| ["%".into(), hex(&[byte])]).collect();
    let twice: String = name.bytes().flat_map(|byte| ["%25".into(), hex(&[byte])]).collect();
    let wide: String = name
        .chars()
        .map(
            |letter| {
                if letter.is_ascii_uppercase() { char::from_u32(u32::from(letter) + 0xFEE0).unwrap() } else { letter }
            },
        )
        .collect();
    let short_folder = folder.to_uppercase().replace("SYS", "SYS~1");
    let short_top = folder.replacen("rw", "RW~1", 1).replacen("ro", "RO~1", 1).replacen("shared1", "SHARED~1", 1);
    [
        format!("/{area}/{}", file.replace('k', "\u{212a}")),
        format!("/{area}/{folder}/{}", name.replacen('i', "\u{131}", 1)),
        format!("/{area}/{folder}/{}", name.replacen('I', "\u{130}", 1)),
        format!("/{area}/{folder}/{twice}"),
        format!("/{area}/{folder}/{}", name.replacen('e', "e\u{301}", 1)),
        format!("/{area}/{folder}/{wide}"),
        format!("/{area}/{folder}/{}", name.replacen('e', "e\u{200c}", 1)),
        format!("/{area}/{folder}/{name}\u{3000}"),
        format!("/{area}/{folder}/{name}%00"),
        format!("/{area}/{folder}/{name}%C0%AF"),
        format!("/{area}/{folder}/{name}%2e"),
        format!("/{area}/{folder}/{name}%2E%20"),
        format!("/{area}/{folder}/{name}+"),
        format!("/{area}/{folder}/{name};"),
        format!("/{area}/{folder}/x/../{name}"),
        format!("/{area}/{folder}/%2E%2E/{folder}/{name}"),
        format!("/{area}/./{folder}/./{name}/."),
        format!("/{area}/{}%2F{name}", folder.replace('/', "%2F")),
        format!("/{area}%2F{file}"),
        format!("/{encoded}/{file}"),
        format!("/{area}/{folder}/{}", name.replace('_', "*")),
        format!("/{area}/{folder}/{name}?"),
        format!("/{area}/{short_folder}/{name}"),
        format!("/{area}/{short_top}/{name}"),
        format!("/{area}/{folder}/{}", "x".repeat(300)),
        format!("/{area}/{}{file}", "a/".repeat(200)),
        format!("/!saves/../{area}/{file}"),
        format!("/!card/../{area}/{file}"),
        format!("/!twlnand/../{area}/{file}"),
    ]
    .into()
}

#[test]
fn no_spelling_reaches_the_bytes_by_any_reading_route() {
    let fixture = console();
    let digests = digests();
    let mut got = Vec::new();
    for path in all_unique().flat_map(|(area, file)| forms(area, file)) {
        let hash = format!("/:api/hash?path={path}");
        let asks = [
            ("GET", path.clone(), vec![]),
            ("GET", path.clone(), vec![("Range", "bytes=0-")]),
            ("GET", path.clone(), vec![("If-None-Match", "*")]),
            ("HEAD", path.clone(), vec![]),
            ("GET", hash.replace('+', "%2B"), vec![]),
            ("GET", hash, vec![]),
            ("COPY", path.clone(), vec![("Destination", "/taken")]),
            ("POST", format!("/:api/install?path={path}"), vec![]),
            ("PROPFIND", path, vec![("Depth", "0")]),
        ];
        for (method, asked, headers) in asks {
            let answer = call(&fixture, method, &asked, &headers, b"");
            if carries(&answer, &digests) || (method != "PROPFIND" && answer.status / 100 == 2) {
                got.push(format!("{method} {asked} {headers:?}: {}", answer.status));
            }
        }
    }
    assert!(!fixture.root.join("taken").exists());
    assert!(got.is_empty(), "answered:\n{}", got.join("\n"));
}

/// A method, path, headers and body to send.
type Ask<'a> = (&'a str, String, Vec<(&'a str, &'a str)>, &'a [u8]);

#[test]
fn write_verbs_neither_change_nor_show_the_files() {
    let fixture = console();
    fs::write(fixture.root.join("a.txt"), b"card file").unwrap();
    let mut got = Vec::new();
    let digests = digests();
    for (area, file) in all_unique() {
        let path = format!("/{area}/{file}");
        let absolute = format!("http://localhost{path}");
        let folder = &path[..path.rfind('/').unwrap()];
        let asks: [Ask; 17] = [
            ("PUT", path.clone(), vec![], b"over"),
            ("PUT", path.clone(), vec![("Content-Range", "bytes 0-3/4")], b"over"),
            ("DELETE", path.clone(), vec![], b""),
            ("MKCOL", path.clone(), vec![], b""),
            ("LOCK", path.clone(), vec![], b""),
            ("PROPPATCH", path.clone(), vec![], b"<D:propertyupdate xmlns:D=\"DAV:\"/>"),
            ("UNLOCK", path.clone(), vec![("Lock-Token", "<opaquelocktoken:1>")], b""),
            ("OPTIONS", path.clone(), vec![], b""),
            ("MOVE", "/a.txt".into(), vec![("Destination", path.as_str()), ("Overwrite", "T")], b""),
            ("COPY", "/a.txt".into(), vec![("Destination", absolute.as_str())], b""),
            ("MOVE", path.clone(), vec![("Destination", "/moved")], b""),
            ("MOVE", folder.to_string(), vec![("Destination", "/moved")], b""),
            ("COPY", folder.to_string(), vec![("Destination", "/copied"), ("Depth", "infinity")], b""),
            ("GET", format!("/:api/part?path={path}"), vec![], b""),
            ("POST", format!("/:api/part?path={path}"), vec![], b""),
            ("DELETE", format!("/:api/part?path={path}"), vec![], b""),
            ("POST", format!("/:api/install?path={path}&delete=1"), vec![], b""),
        ];
        for (method, asked, headers, body) in asks {
            let answer = call(&fixture, method, &asked, &headers, body);
            if carries(&answer, &digests) {
                got.push(format!("{method} {asked}: {}", answer.status));
            }
        }
        let kept = nand_root(&fixture.root, part_of(area)).join(file);
        assert_eq!(fs::read(kept).unwrap(), bytes_of(file), "{area}/{file} changed");
    }
    assert!(!fixture.root.join("moved").exists() && !fixture.root.join("copied").exists());
    assert_eq!(fs::read(fixture.root.join("a.txt")).unwrap(), b"card file");
    assert!(got.is_empty(), "{}", got.join("\n"));
}

#[test]
fn listings_logs_and_lists_quote_nothing_of_the_files() {
    let fixture = console();
    let digests = digests();
    for (method, asked, headers) in [
        ("GET", "/:api/tree?path=/!ctrnand", vec![]),
        ("GET", "/:api/ls?path=/!ctrnand/rw/sys", vec![]),
        ("GET", "/!ctrnand/rw/sys/", vec![]),
        ("PROPFIND", "/!ctrnand/rw/sys", vec![("Depth", "1")]),
        ("GET", "/:api/tree?path=/!twlnand", vec![]),
        ("GET", "/:api/ls?path=/!twlnand/sys", vec![]),
        ("GET", "/!twlnand/shared1/", vec![]),
        ("PROPFIND", "/!twlnand/sys", vec![("Depth", "1")]),
        ("PROPFIND", "/!twlnand/shared1", vec![("Depth", "1")]),
        ("GET", "/:api/undo", vec![]),
        ("POST", "/:api/undo/restore?folder=/!ctrnand/rw/sys", vec![]),
        ("POST", "/:api/undo/restore?folder=/!twlnand/sys", vec![]),
        ("GET", "/:api/log", vec![]),
        ("GET", "/:api/recent", vec![]),
        ("GET", "/:api/transfers", vec![]),
        ("GET", "/:api/info", vec![]),
    ] {
        let answer = call(&fixture, method, asked, &headers, b"");
        assert!(!carries(&answer, &digests), "{method} {asked}: {}", answer.text());
    }
}

#[test]
fn a_conditional_get_still_answers_304_and_leaves_no_handle_open() {
    let fixture = console();
    fs::write(fixture.root.join("a.txt"), b"card file").unwrap();
    let head = call(&fixture, "HEAD", "/a.txt", &[], b"");
    let (tag, date) = (head.headers["etag"].clone(), head.headers["last-modified"].clone());
    assert_eq!(call(&fixture, "GET", "/a.txt", &[("If-None-Match", tag.as_str())], b"").status, 304);
    assert_eq!(call(&fixture, "GET", "/a.txt", &[("If-Modified-Since", date.as_str())], b"").status, 304);
    assert_eq!(call(&fixture, "GET", "/!ctrnand/rw/sys/notes.dat", &[("If-None-Match", "*")], b"").status, 304);
    assert_eq!(call(&fixture, "GET", "/missing.txt", &[("If-None-Match", "*")], b"").status, 404);
    let mut client = fixture.connect();
    let handles = || fs::read_dir("/dev/fd").unwrap().count();
    client.request("GET", "/a.txt", &[("If-None-Match", tag.as_str())], b"");
    let before = handles();
    for _ in 0..300 {
        assert_eq!(client.request("GET", "/a.txt", &[("If-None-Match", tag.as_str())], b"").status, 304);
    }
    // Other tests open files too; a leak adds 300.
    assert!(handles() <= before + 150, "{before} then {}", handles());
}
