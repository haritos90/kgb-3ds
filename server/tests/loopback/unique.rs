//! Files identifying this console never leave it over the network.

mod aside;
mod elsewhere;
mod lenient;
mod listed;
mod roads;
mod saves;

use std::fs;

use server::config::Settings;
use server::files::{Job, run};
use server::platform::Fs;
use server::state::Reach;
use server::storage::Storage;

use crate::fixture::{Fixture, Response, nand_root};
use crate::nand::{call, open};

/// Each file, at its place inside CTR NAND.
const UNIQUE: [&str; 9] = [
    "rw/sys/SecureInfo_A",
    "rw/sys/SecureInfo_B",
    "rw/sys/SecureInfo_C",
    "rw/sys/LocalFriendCodeSeed_A",
    "rw/sys/LocalFriendCodeSeed_B",
    "private/movable.sed",
    "ro/sys/HWCAL0.dat",
    "ro/sys/HWCAL1.dat",
    "dbs/ticket.db",
];
/// Each DSi-side file, at its place inside TWL NAND.
const TWL_UNIQUE: [&str; 5] =
    ["sys/HWINFO_S.dat", "sys/HWINFO_N.dat", "shared1/TWLCFG0.dat", "shared1/TWLCFG1.dat", "sys/dev.kp"];
/// A neighbour in each of their folders, read as before.
const NEIGHBOURS: [&str; 4] = ["rw/sys/notes.dat", "private/other.bin", "ro/sys/other.dat", "dbs/title.db"];
/// A neighbour of the DSi-side files.
const TWL_NEIGHBOURS: [&str; 2] = ["sys/TWLFontTable.dat", "shared1/other.dat"];
/// Short names the console may take for two of them.
const SHORT: [&str; 2] = ["rw/sys/SECURE~1", "private/MOVABL~1.SED"];
/// Starts what every made-up file holds.
const MARK: &str = "made-up bytes of ";
const TEXT: &str = "Unique to this console, do it on the console";
const JSON: &str =
    "{\"code\":\"unique_to_console\",\"error\":\"Unique to this console\",\"fix\":\"Do it on the console\"}";
const READ_ONLY: &str = "NAND is read-only, do it on the console";

/// A method, a path, headers and the answer expected.
type Ask<'a> = (&'a str, &'a str, Vec<(&'a str, &'a str)>, &'a str);

fn bytes_of(file: &str) -> Vec<u8> {
    format!("{MARK}{file}").into_bytes()
}

/// Every file the network never gets, with its shared folder.
fn all_unique() -> impl Iterator<Item = (&'static str, &'static str)> {
    let ctr = UNIQUE.iter().map(|file| ("!ctrnand", *file));
    ctr.chain(TWL_UNIQUE.iter().map(|file| ("!twlnand", *file)))
}

/// The NAND part a shared folder shows.
fn part_of(area: &str) -> Storage {
    if area == "!ctrnand" { Storage::CtrNand } else { Storage::TwlNand }
}

/// A server over both NAND parts holding every file above.
fn console() -> Fixture {
    let fixture = Fixture::with_nand(&open());
    for storage in [Storage::CtrNand, Storage::TwlNand] {
        let root = nand_root(&fixture.root, storage);
        for file in UNIQUE.iter().chain(&TWL_UNIQUE).chain(&NEIGHBOURS).chain(&TWL_NEIGHBOURS).chain(&SHORT) {
            fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            fs::write(root.join(file), bytes_of(file)).unwrap();
        }
    }
    fixture
}

fn shows_bytes(response: &Response) -> bool {
    response.body.windows(MARK.len()).any(|window| window == MARK.as_bytes())
}

/// The text between `open` and `close` in `text`.
fn between<'a>(text: &'a str, open: &str, close: &str) -> &'a str {
    text.split_once(open).and_then(|(_, rest)| rest.split_once(close)).unwrap().0
}

/// The refusal and its cause, with nothing of the file.
fn refused(response: &Response, expected: &str, what: &str) {
    assert_eq!(response.status, 403, "{what}: {}", String::from_utf8_lossy(&response.body));
    assert_eq!(String::from_utf8_lossy(&response.body), expected, "{what}");
    for header in ["etag", "last-modified", "content-range", "content-disposition", "accept-ranges"] {
        assert!(!response.headers.contains_key(header), "{what}: {header}");
    }
}

/// `file` in `area`, written as a client may ask.
fn spellings(area: &str, file: &str) -> Vec<String> {
    let name = area.trim_start_matches('!');
    let encoded: String = file
        .chars()
        .map(|letter| if letter.is_ascii_alphabetic() { format!("%{:02X}", letter as u8) } else { letter.into() })
        .collect();
    let mixed: String = file
        .chars()
        .enumerate()
        .map(|(at, letter)| if at % 2 == 0 { letter.to_ascii_uppercase() } else { letter.to_ascii_lowercase() })
        .collect();
    let long_s = file.rfind(['s', 'S']).map(|at| format!("{}%C5%BF{}", &file[..at], &file[at + 1..])).unwrap();
    [
        format!("/{area}/{file}"),
        format!("/{area}/{}", file.to_uppercase()),
        format!("/{area}/{}", file.to_lowercase()),
        format!("/{area}/{mixed}"),
        format!("//{area}//{}", file.replace('/', "//")),
        format!("/{area}/./{file}/"),
        format!("/%21{name}/{encoded}"),
        format!("/{area}/{long_s}"),
    ]
    .into()
}

#[test]
fn each_file_is_refused_in_every_spelling_with_its_cause() {
    let fixture = console();
    for (area, file) in all_unique().chain(SHORT.iter().map(|file| ("!ctrnand", *file))) {
        for path in spellings(area, file) {
            refused(&call(&fixture, "GET", &path, &[], b""), TEXT, &path);
            let hash = format!("/:api/hash?path={path}");
            refused(&call(&fixture, "GET", &hash, &[], b""), JSON, &hash);
        }
        let path = format!("/{area}/{file}");
        for odd in [format!("{path}."), format!("{path}%20"), format!("/{area}/{}", file.replace('/', "%5C"))] {
            let answer = call(&fixture, "GET", &odd, &[], b"");
            assert!(answer.status == 400 && !shows_bytes(&answer), "{odd}: {}", answer.status);
        }
        let other_case = call(&fixture, "GET", &format!("/{}/{file}", area.to_uppercase()), &[], b"");
        assert!(other_case.status == 404 && !shows_bytes(&other_case), "{area}/{file}");
    }
}

#[test]
fn no_road_to_the_bytes_is_left_and_listing_still_shows_them() {
    let fixture = console();
    for (area, file) in all_unique() {
        let path = format!("/{area}/{file}");
        let found = call(&fixture, "PROPFIND", &path, &[("Depth", "0")], b"");
        assert!(found.status == 207 && !shows_bytes(&found), "{path}");
        let size = bytes_of(file).len().to_string();
        assert_eq!(between(found.text(), "<D:getcontentlength>", "<"), size, "{path}");
        let tag = between(found.text(), "<D:getetag>", "<").replace("&quot;", "\"");
        let date = between(found.text(), "<D:getlastmodified>", "<").to_string();
        let away = format!("/stolen-{area}-{}", file.replace('/', "-"));
        let reads: [Ask; 17] = [
            ("GET", &path, vec![], TEXT),
            ("GET", &format!("{path}?dl=1"), vec![], TEXT),
            ("GET", &path, vec![("Range", "bytes=0-3")], TEXT),
            ("GET", &path, vec![("Range", "bytes=-4")], TEXT),
            ("GET", &path, vec![("Range", "bytes=9999-")], TEXT),
            ("GET", &path, vec![("Range", "bytes=0-3"), ("If-Range", tag.as_str())], TEXT),
            ("GET", &path, vec![("If-None-Match", tag.as_str())], TEXT),
            ("GET", &path, vec![("If-None-Match", "*")], TEXT),
            ("GET", &path, vec![("If-Modified-Since", date.as_str())], TEXT),
            ("GET", &path, vec![("Accept", "text/html")], TEXT),
            ("HEAD", &path, vec![], ""),
            ("GET", &format!("/:api/hash?path={path}"), vec![], JSON),
            ("GET", &format!("/:api/hash?path={path}&algo=crc32"), vec![], JSON),
            ("GET", &format!("/:api/hash?path={path}&algo=sha256"), vec![], JSON),
            ("COPY", &path, vec![("Destination", away.as_str())], TEXT),
            ("POST", &format!("/:api/install?path={path}"), vec![], JSON),
            ("POST", &format!("/:api/extract?path={path}"), vec![], JSON),
        ];
        for (method, asked, headers, expected) in reads {
            refused(&call(&fixture, method, asked, &headers, b""), expected, &format!("{method} {asked} {headers:?}"));
        }
        for (method, asked, headers) in [
            ("MOVE", path.clone(), vec![("Destination", away.as_str())]),
            ("POST", format!("/:api/install?path={path}&delete=1"), vec![]),
        ] {
            let answer = call(&fixture, method, &asked, &headers, b"");
            assert_eq!(answer.status, 403, "{method} {asked}");
            assert!(answer.text().contains("NAND is read-only") && !shows_bytes(&answer), "{method} {asked}");
        }
        let folder = &path[..path.rfind('/').unwrap()];
        for (depth, status) in [("1", 207), ("infinity", 403)] {
            let found = call(&fixture, "PROPFIND", folder, &[("Depth", depth)], b"");
            assert!(found.status == status && !shows_bytes(&found), "{folder} {depth}: {}", found.status);
        }
        let listed = call(&fixture, "GET", &format!("/:api/ls?path={folder}"), &[], b"");
        let name = &file[file.rfind('/').unwrap() + 1..];
        let row = format!("\"name\":\"{name}\",\"dir\":false,\"size\":{size},\"mtime\":");
        assert!(listed.text().contains(&row) && !shows_bytes(&listed), "{}", listed.text());
        let tree = call(&fixture, "GET", &format!("/:api/tree?path={folder}"), &[], b"");
        assert!(
            tree.text().contains(&format!("{{\"path\":\"{path}\",\"size\":{size},\"unreadable\":true}}"))
                && !shows_bytes(&tree)
        );
    }
    for asked in ["/:api/log", "/:api/transfers", "/:api/recent"] {
        let answer = call(&fixture, "GET", asked, &[], b"");
        assert!(answer.status == 200 && !shows_bytes(&answer), "{asked}");
    }
    assert!(fixture.logged().iter().all(|line| !line.contains(MARK)));
    assert!(fixture.state.transfers().is_empty() && fixture.state.finished_installs().is_empty());
    let left: Vec<_> = fs::read_dir(&fixture.root).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert!(left.iter().all(|name| !name.to_string_lossy().starts_with("stolen")), "{left:?}");
}

#[test]
fn a_folder_holding_one_is_refused_before_anything_is_copied() {
    let fixture = console();
    let folders = [
        "/!ctrnand",
        "/!ctrnand/rw",
        "/!ctrnand/rw/sys",
        "/!ctrnand/private",
        "/!ctrnand/ro/sys",
        "/!ctrnand/dbs",
        "/!twlnand",
        "/!twlnand/sys",
        "/!twlnand/shared1",
    ];
    for folder in folders {
        for depth in ["0", "infinity"] {
            let asked = [("Destination", "/backup"), ("Depth", depth)];
            refused(&call(&fixture, "COPY", folder, &asked, b""), TEXT, folder);
        }
        refused(&call(&fixture, "POST", &format!("/:api/install?path={folder}"), &[], b""), JSON, folder);
    }
    let other = call(&fixture, "COPY", "/!ctrnand/title", &[("Destination", "/backup")], b"");
    assert_eq!((other.status, other.text()), (403, READ_ONLY));
    assert!(!fixture.root.join("backup").exists() && fixture.state.transfers().is_empty());
    // Closed, NAND is unknown: no cause names what it holds.
    fixture.state.set_settings(Settings { is_nand_on: false, ..open() });
    for asked in ["/!ctrnand/rw/sys", "/!ctrnand/rw/sys/SecureInfo_A"] {
        let answer = call(&fixture, "COPY", asked, &[("Destination", "/backup")], b"");
        assert!(answer.status == 404 && !answer.text().contains("console"), "{asked}: {}", answer.text());
    }
}

/// The row `listed` gives for `name`, up to its end.
fn row<'a>(listed: &'a str, name: &str) -> &'a str {
    between(listed, &format!("\"name\":\"{name}\""), "}")
}

#[test]
fn listings_mark_each_file_the_network_never_gets() {
    let fixture = console();
    for file in UNIQUE.iter().chain(&TWL_UNIQUE).chain(&NEIGHBOURS).chain(&TWL_NEIGHBOURS) {
        fs::create_dir_all(fixture.root.join(file).parent().unwrap()).unwrap();
        fs::write(fixture.root.join(file), bytes_of(file)).unwrap();
    }
    let mark = "\"unreadable\":true";
    let trees = ["!ctrnand", "!twlnand"]
        .map(|area| call(&fixture, "GET", &format!("/:api/tree?path=/{area}"), &[], b"").text().to_string());
    for (root, is_marked) in [("/!ctrnand", true), ("/!twlnand", true), ("", false)] {
        let shown = |file: &str| {
            let (folder, name) = file.rsplit_once('/').unwrap();
            let listed = call(&fixture, "GET", &format!("/:api/ls?path={root}/{folder}"), &[], b"");
            let plain = call(&fixture, "GET", &format!("{root}/{folder}/"), &[], b"");
            [row(listed.text(), name).contains(mark), row(plain.text(), name).contains(mark)]
        };
        for file in UNIQUE.iter().chain(&TWL_UNIQUE) {
            assert_eq!(shown(file), [is_marked; 2], "{root}/{file}");
        }
        for file in NEIGHBOURS.iter().chain(&TWL_NEIGHBOURS) {
            assert_eq!(shown(file), [false; 2], "{root}/{file}");
        }
    }
    let seen = [
        (&trees[0], "!ctrnand", &UNIQUE[..], &NEIGHBOURS[..]),
        (&trees[1], "!twlnand", &TWL_UNIQUE[..], &TWL_NEIGHBOURS[..]),
    ];
    for (tree, area, unique, neighbours) in seen {
        for file in unique.iter().chain(neighbours) {
            let line = between(tree, &format!("\"path\":\"/{area}/{file}\""), "}");
            assert_eq!(line.contains(mark), unique.contains(file), "{area}/{file}");
        }
    }
    let folders = call(&fixture, "GET", "/:api/ls?path=/!ctrnand/rw", &[], b"");
    assert!(folders.status == 200 && !folders.text().contains(mark), "{}", folders.text());
}

#[test]
fn neighbours_and_copies_on_the_card_read_as_before() {
    let fixture = console();
    for file in UNIQUE.iter().chain(&TWL_UNIQUE) {
        fs::create_dir_all(fixture.root.join(file).parent().unwrap()).unwrap();
        fs::write(fixture.root.join(file), bytes_of(file)).unwrap();
    }
    let card = UNIQUE.iter().chain(&TWL_UNIQUE).map(|file| format!("/{file}"));
    let ctr = NEIGHBOURS.iter().map(|file| format!("/!ctrnand/{file}"));
    let twl = TWL_NEIGHBOURS.iter().map(|file| format!("/!twlnand/{file}"));
    for path in ctr.chain(twl).chain(card) {
        let file = path.trim_start_matches("/!ctrnand").trim_start_matches("/!twlnand").trim_start_matches('/');
        let whole = call(&fixture, "GET", &path, &[], b"");
        assert_eq!((whole.status, whole.body.as_slice()), (200, bytes_of(file).as_slice()), "{path}");
        let part = call(&fixture, "GET", &path, &[("Range", "bytes=0-3")], b"");
        assert_eq!((part.status, part.text()), (206, "made"), "{path}");
        let hash = call(&fixture, "GET", &format!("/:api/hash?path={path}&algo=crc32"), &[], b"");
        assert!(hash.text().contains(&format!("\"crc32\":\"{:08x}\"", crc32fast::hash(&bytes_of(file)))), "{path}");
    }
}

#[test]
fn files_on_the_console_still_reads_and_copies_them() {
    let fixture = console();
    let own = fixture.storages.as_ref();
    for (storage, file) in
        UNIQUE.iter().map(|file| ("ctrnand", file)).chain(TWL_UNIQUE.iter().map(|file| ("twlnand", file)))
    {
        let path = format!("/:{storage}/{file}");
        assert_eq!(server::card::read_capped(own, &path, 256).unwrap(), bytes_of(file), "{path}");
    }
    fs::create_dir_all(fixture.root.join("copied")).unwrap();
    fs::create_dir_all(fixture.root.join("copied-dsi")).unwrap();
    run(own, &fixture.state, Job::Copy, &["/:ctrnand/rw/sys".into()], "/copied", Reach::Anywhere);
    run(
        own,
        &fixture.state,
        Job::Copy,
        &["/:twlnand/sys".into(), "/:twlnand/shared1".into()],
        "/copied-dsi",
        Reach::Anywhere,
    );
    let copied = fixture.root.join("copied/sys/SecureInfo_A");
    assert_eq!(fs::read(copied).unwrap(), bytes_of("rw/sys/SecureInfo_A"));
    for file in TWL_UNIQUE {
        assert_eq!(fs::read(fixture.root.join("copied-dsi").join(file)).unwrap(), bytes_of(file), "{file}");
    }
    for path in ["/!ctrnand/rw/sys/SecureInfo_A", "/!twlnand/sys/HWINFO_S.dat"] {
        let refused = call(&fixture, "GET", path, &[], b"");
        assert_eq!((refused.status, refused.text()), (403, TEXT), "{path}");
    }
}

/// `name` with every byte but plain letters and digits escaped.
fn escaped(name: &str) -> String {
    let byte =
        |byte: u8| if byte.is_ascii_alphanumeric() { char::from(byte).to_string() } else { format!("%{byte:02X}") };
    name.bytes().map(byte).collect()
}

#[test]
fn files_named_like_one_are_refused_too() {
    let fixture = console();
    let sys = nand_root(&fixture.root, Storage::CtrNand).join("rw/sys");
    let alike = ["Secure\u{130}nfo_A", "\u{ff33}ecureInfo_B", "Se\u{301}cureInfo_C", "Local\u{200c}FriendCodeSeed_A"];
    for name in alike.iter().chain(&["LocalFriendCodeSeed_B\u{3000}"]) {
        fs::write(sys.join(name), bytes_of(name)).unwrap();
        let path = format!("/!ctrnand/rw/sys/{}", escaped(name));
        refused(&call(&fixture, "GET", &path, &[], b""), TEXT, &path);
    }
    let dsi = nand_root(&fixture.root, Storage::TwlNand).join("sys");
    let alike =
        ["\u{ff28}WINFO_S.dat", "HW\u{131}NFO_N.dat", "dev.\u{212a}p", "HWINFO_N.dat\u{3000}", "d\u{200c}ev.kp"];
    for name in alike {
        fs::write(dsi.join(name), bytes_of(name)).unwrap();
        let path = format!("/!twlnand/sys/{}", escaped(name));
        refused(&call(&fixture, "GET", &path, &[], b""), TEXT, &path);
    }
}

#[test]
fn real_stand_in_short_aliases_on_nand_are_refused() {
    let fixture = Fixture::with_card_nand(&open());
    let own = fixture.storages.as_ref();
    let cases = [
        ("/:ctrnand/rw/sys/SecureInfo_A", "/:ctrnand/rw/sys/SECURE~1", "/!ctrnand/rw/sys/SECURE~1"),
        ("/:ctrnand/rw/sys/SecureInfo_B", "/:ctrnand/rw/sys/SECURE~2", "/!ctrnand/rw/sys/SECURE~2"),
        ("/:ctrnand/rw/sys/LocalFriendCodeSeed_A", "/:ctrnand/rw/sys/LOCALF~1", "/!ctrnand/rw/sys/LOCALF~1"),
        ("/:ctrnand/private/movable (2).sed", "/:ctrnand/private/MOVABL~1.SED", "/!ctrnand/private/MOVABL~1.SED"),
        ("/:twlnand/sys/HWINFO_S.dat.part", "/:twlnand/sys/HWINFO~1.PAR", "/!twlnand/sys/HWINFO~1.PAR"),
    ];
    for (real, _, _) in cases {
        server::card::ensure_dirs(own, server::paths::parent(real)).unwrap();
        let mut file = own.create(real, None).unwrap();
        file.write(&bytes_of(real)).unwrap();
        file.finish().unwrap();
    }
    for (real, console_alias, shared_alias) in cases {
        // Confirm the stand-in NAND card resolves each real alias.
        assert_eq!(server::card::read_capped(own, console_alias, 256).unwrap(), bytes_of(real), "{console_alias}");
        refused(&call(&fixture, "GET", shared_alias, &[], b""), TEXT, shared_alias);
        refused(&call(&fixture, "HEAD", shared_alias, &[], b""), "", shared_alias);
        let hash = format!("/:api/hash?path={shared_alias}");
        refused(&call(&fixture, "GET", &hash, &[], b""), JSON, &hash);
        refused(&call(&fixture, "COPY", shared_alias, &[("Destination", "/stolen")], b""), TEXT, shared_alias);
    }
}
