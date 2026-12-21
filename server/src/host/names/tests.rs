//! Stand-in card name folding, short aliases, trailing dots and limits.

mod seeding;

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use super::{DEFAULT_PATH_UNITS, Folding};
use crate::card;
use crate::config::Settings;
use crate::failure::Failure;
use crate::host::HostFs;
use crate::paths;
use crate::platform::Fs;
use crate::state::State;
use crate::storage::Storage;
use crate::storage::joined::Storages;
use crate::storage::served::Served;

fn fresh_root(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/host-names-unit").join(name);
    let _ = fs::remove_dir_all(&root);
    root
}

fn write_file(fs: &dyn Fs, path: &str, bytes: &[u8]) {
    let mut file = fs.create(path, Some(bytes.len() as u64)).unwrap();
    file.write(bytes).unwrap();
    file.finish().unwrap();
}

fn read_file(fs: &dyn Fs, path: &str) -> Vec<u8> {
    card::read_capped(fs, path, 4096).unwrap()
}

fn listed(fs: &dyn Fs, folder: &str) -> Vec<String> {
    let mut names = Vec::new();
    fs.list(folder, &mut |entry| {
        names.push(entry.name);
        true
    })
    .unwrap();
    names.sort();
    names
}

#[test]
fn ascii_and_unicode_folding_apply_equally_to_short_and_long_names() {
    let long_tail = "\u{436}".repeat(130);
    assert!(long_tail.len() > 255);
    let distinct_in_ascii = [
        ("short-accent", "\u{e9}", "\u{c9}"),
        ("short-nfd", "\u{e9}", "e\u{301}"),
        ("short-dotless", "\u{131}", "i"),
        ("short-sharp", "Stra\u{df}e", "STRASSE"),
        ("short-cyrillic", "\u{416}", "\u{436}"),
    ];
    let long_pairs: Vec<(String, String, String)> = [
        ("long-accent", "\u{e9}", "\u{c9}"),
        ("long-nfd", "\u{e9}", "e\u{301}"),
        ("long-dotless", "\u{131}", "i"),
        ("long-sharp", "Stra\u{df}e", "STRASSE"),
        ("long-cyrillic", "\u{416}", "\u{436}"),
    ]
    .into_iter()
    .map(|(tag, one, other)| (tag.to_string(), format!("{one}{long_tail}"), format!("{other}{long_tail}")))
    .collect();

    // Default Ascii keeps all non-ASCII pairs distinct at every length.
    let root = fresh_root("fold-ascii");
    let fs = HostFs::new(&root).unwrap().with_card_names().without_path_limit();
    for (tag, one, other) in distinct_in_ascii
        .iter()
        .map(|(tag, one, other)| (*tag, *one, *other))
        .chain(long_pairs.iter().map(|(tag, one, other)| (tag.as_str(), one.as_str(), other.as_str())))
    {
        let dir = format!("/{tag}");
        fs.mkdir(&dir).unwrap();
        let (first, second) = (paths::join(&dir, one), paths::join(&dir, other));
        write_file(&fs, &first, b"one");
        assert_eq!(fs.stat(&second).unwrap_err().kind(), io::ErrorKind::NotFound, "{tag}");
        write_file(&fs, &second, b"two");
        assert_eq!((read_file(&fs, &first), read_file(&fs, &second)), (b"one".to_vec(), b"two".to_vec()), "{tag}");
        let mut expected = vec![one.to_string(), other.to_string()];
        expected.sort();
        assert_eq!(listed(&fs, &dir), expected, "{tag}");
    }
    // ASCII case folds identically for short and long names.
    for (one, other) in
        [("Notes.txt".to_string(), "NOTES.TXT".to_string()), (format!("a{long_tail}"), format!("A{long_tail}"))]
    {
        let (first, second) = (format!("/{one}"), format!("/{other}"));
        write_file(&fs, &first, b"ascii");
        assert_eq!(read_file(&fs, &second), b"ascii");
    }
    let _ = fs::remove_dir_all(&root);

    // Unicode folds case pairs equally at short and long lengths.
    let root = fresh_root("fold-unicode");
    let fs = HostFs::new(&root).unwrap().with_card_names().with_folding(Folding::Unicode).without_path_limit();
    let fold_pairs = [
        ("u-short-accent", "\u{e9}".to_string(), "\u{c9}".to_string()),
        ("u-short-dotless", "\u{131}".to_string(), "i".to_string()),
        ("u-short-sharp", "Stra\u{df}e".to_string(), "STRASSE".to_string()),
        ("u-short-cyrillic", "\u{416}".to_string(), "\u{436}".to_string()),
        ("u-long-accent", format!("\u{e9}{long_tail}"), format!("\u{c9}{long_tail}")),
        ("u-long-dotless", format!("\u{131}{long_tail}"), format!("i{long_tail}")),
        ("u-long-sharp", format!("Stra\u{df}e{long_tail}"), format!("STRASSE{long_tail}")),
        ("u-long-cyrillic", format!("\u{416}{long_tail}"), format!("\u{436}{long_tail}")),
    ];
    for (tag, one, other) in fold_pairs {
        let dir = format!("/{tag}");
        fs.mkdir(&dir).unwrap();
        write_file(&fs, &paths::join(&dir, &one), b"same");
        assert_eq!(read_file(&fs, &paths::join(&dir, &other)), b"same", "{tag}");
        assert_eq!(listed(&fs, &dir), [one], "{tag}");
    }
    // NFC and NFD stay distinct at every length.
    for (tag, one, other) in [
        ("nfd-short", "\u{e9}".to_string(), "e\u{301}".to_string()),
        ("nfd-long", format!("\u{e9}{long_tail}"), format!("e\u{301}{long_tail}")),
    ] {
        let dir = format!("/{tag}");
        fs.mkdir(&dir).unwrap();
        write_file(&fs, &paths::join(&dir, &one), b"nfc");
        assert_eq!(fs.stat(&paths::join(&dir, &other)).unwrap_err().kind(), io::ErrorKind::NotFound, "{tag}");
        write_file(&fs, &paths::join(&dir, &other), b"nfd");
        assert_eq!(read_file(&fs, &paths::join(&dir, &one)), b"nfc", "{tag}");
        assert_eq!(read_file(&fs, &paths::join(&dir, &other)), b"nfd", "{tag}");
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn literal_stand_in_names_never_collide_with_long_files() {
    let root = fresh_root("literal-names");
    let fs = HostFs::new(&root).unwrap().with_card_names().without_path_limit();
    let long = format!("/{}", "\u{6f22}".repeat(255));
    write_file(&fs, &long, b"long-data");
    write_file(&fs, "/@long-0", b"literal-at");
    write_file(&fs, "/e-0", b"literal-slot");
    assert_eq!(read_file(&fs, &long), b"long-data");
    assert_eq!(read_file(&fs, "/@long-0"), b"literal-at");
    assert_eq!(read_file(&fs, "/e-0"), b"literal-slot");
    let mut expected = vec!["@long-0".to_string(), "e-0".to_string(), "\u{6f22}".repeat(255)];
    expected.sort();
    assert_eq!(listed(&fs, "/"), expected);

    fs.rename("/@long-0", "/@long-1").unwrap();
    assert_eq!(fs.stat("/@long-0").unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(read_file(&fs, "/@long-1"), b"literal-at");
    assert_eq!(read_file(&fs, &long), b"long-data");

    fs.remove_file("/@long-1").unwrap();
    fs.remove_file("/e-0").unwrap();
    assert_eq!(listed(&fs, "/"), ["\u{6f22}".repeat(255)]);
    assert_eq!(read_file(&fs, &long), b"long-data");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn trailing_dots_and_spaces_follow_fat_rules() {
    let root = fresh_root("trailing-dots");
    let fs = HostFs::new(&root).unwrap().with_card_names().without_path_limit();
    write_file(&fs, "/foo.txt.", b"first");
    assert_eq!(listed(&fs, "/"), ["foo.txt"]);
    for alias in ["/foo.txt", "/foo.txt.", "/foo.txt   ", "/FOO.TXT. . "] {
        assert_eq!(read_file(&fs, alias), b"first", "{alias}");
    }
    let mut file = fs.append("/foo.txt   ", None).unwrap();
    file.write(b"-more").unwrap();
    file.finish().unwrap();
    assert_eq!(read_file(&fs, "/foo.txt"), b"first-more");
    assert_eq!(listed(&fs, "/"), ["foo.txt"]);

    // Component length is checked before stripping trailing dots.
    let over = format!("/{}.", "a".repeat(255));
    assert_eq!(fs.stat(&over).unwrap_err().kind(), io::ErrorKind::InvalidFilename);
    let exact = format!("/{}.", "a".repeat(254));
    write_file(&fs, &exact, b"fits");
    assert_eq!(read_file(&fs, &format!("/{}", "a".repeat(254))), b"fits");

    // Names becoming empty after stripping are rejected.
    for bad in ["/.", "/...", "/   ", "/. ", "/.. "] {
        assert_eq!(fs.stat(bad).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{bad}");
        assert_eq!(fs.create(bad, None).err().map(|err| err.kind()), Some(io::ErrorKind::InvalidInput), "{bad}");
    }
    assert_eq!(fs.stat("/..").unwrap_err().kind(), io::ErrorKind::PermissionDenied);

    fs.remove_file("/foo.txt. ").unwrap();
    assert_eq!(fs.stat("/foo.txt").unwrap_err().kind(), io::ErrorKind::NotFound);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn short_aliases_number_lookup_rename_and_reuse_cleanly() {
    let root = fresh_root("short-aliases");
    let fs = HostFs::new(&root).unwrap().with_card_names();
    write_file(&fs, "/plain.txt", b"plain");
    assert_eq!(fs.stat("/PLAIN~1.TXT").unwrap_err().kind(), io::ErrorKind::NotFound);

    write_file(&fs, "/foobarbaz.txt", b"one");
    write_file(&fs, "/foo bar.txt", b"two");
    assert_eq!(read_file(&fs, "/FOOBAR~1.TXT"), b"one");
    assert_eq!(read_file(&fs, "/foobar~1.txt."), b"one");
    assert_eq!(read_file(&fs, "/FOOBAR~2.TXT"), b"two");
    assert_eq!(listed(&fs, "/"), ["foo bar.txt", "foobarbaz.txt", "plain.txt"]);

    // Removing frees the numeric tail for reuse.
    fs.remove_file("/FOOBAR~1.TXT").unwrap();
    assert_eq!(fs.stat("/foobarbaz.txt").unwrap_err().kind(), io::ErrorKind::NotFound);
    write_file(&fs, "/foobar_new.txt", b"reused");
    assert_eq!(read_file(&fs, "/FOOBAR~1.TXT"), b"reused");

    // Renaming updates and frees the old alias.
    fs.rename("/FOOBAR~1.TXT", "/renamed_long.bin").unwrap();
    assert_eq!(fs.stat("/FOOBAR~1.TXT").unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(read_file(&fs, "/RENAME~1.BIN"), b"reused");

    // Literal 8.3 names block that alias number.
    fs.mkdir("/clash").unwrap();
    write_file(&fs, "/clash/REPORT~1.TXT", b"literal");
    for n in 1..=10 {
        write_file(&fs, &format!("/clash/report_long_{n:02}.txt"), format!("v{n}").as_bytes());
    }
    assert_eq!(read_file(&fs, "/clash/REPORT~1.TXT"), b"literal");
    assert_eq!(read_file(&fs, "/clash/REPORT~2.TXT"), b"v1");
    assert_eq!(read_file(&fs, "/clash/REPOR~10.TXT"), b"v9");
    assert_eq!(read_file(&fs, "/clash/REPOR~11.TXT"), b"v10");

    // Folder short alias resolves nested paths too.
    fs.mkdir("/long folder name").unwrap();
    write_file(&fs, "/long folder name/inside.txt", b"deep");
    assert_eq!(read_file(&fs, "/LONGFO~1/inside.txt"), b"deep");
    assert_eq!(listed(&fs, "/LONGFO~1"), ["inside.txt"]);

    // Disabling short names stops alias matching.
    let disabled = HostFs::new(root.join("off")).unwrap().with_card_names().with_short_names(false);
    write_file(&disabled, "/foobarbaz.txt", b"no-alias");
    assert_eq!(disabled.stat("/FOOBAR~1.TXT").unwrap_err().kind(), io::ErrorKind::NotFound);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn default_path_limit_and_custom_long_error_work() {
    let root = fresh_root("path-limit");
    let fs = HostFs::new(&root).unwrap().with_card_names();
    fs.mkdir("/folder").unwrap();
    let fits = format!("/folder/{}", "a".repeat(DEFAULT_PATH_UNITS - 8));
    let over = format!("/folder/{}", "a".repeat(DEFAULT_PATH_UNITS - 7));
    assert_eq!((paths::units(&fits), paths::units(&over)), (DEFAULT_PATH_UNITS, DEFAULT_PATH_UNITS + 1));
    write_file(&fs, &fits, b"ok");
    assert_eq!(read_file(&fs, &fits), b"ok");
    assert_eq!(fs.stat(&over).unwrap_err().kind(), io::ErrorKind::InvalidFilename);
    assert_eq!(fs.create(&over, None).err().map(|err| err.kind()), Some(io::ErrorKind::InvalidFilename));

    let unlimited = HostFs::new(root.join("unlimited")).unwrap().with_card_names().without_path_limit();
    unlimited.mkdir("/d").unwrap();
    let deep = format!("/d/{}", "a".repeat(255));
    unlimited.mkdir(&deep).unwrap();
    let leaf = paths::join(&deep, "child.txt");
    assert!(paths::units(&leaf) > DEFAULT_PATH_UNITS);
    write_file(&unlimited, &leaf, b"deep");
    assert_eq!(read_file(&unlimited, &leaf), b"deep");
    assert_eq!(unlimited.stat(&format!("/{}", "a".repeat(256))).unwrap_err().kind(), io::ErrorKind::InvalidFilename);

    let custom = HostFs::new(root.join("custom"))
        .unwrap()
        .with_card_names()
        .with_path_units(20)
        .with_long_error(io::ErrorKind::InvalidInput);
    assert_eq!(custom.stat(&format!("/{}", "a".repeat(20))).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert_eq!(custom.stat(&format!("/{}", "a".repeat(256))).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn renames_and_folder_deletes_keep_virtual_table_consistent() {
    let root = fresh_root("tree-ops");
    let fs = HostFs::new(&root).unwrap().with_card_names();
    fs.mkdir("/src").unwrap();
    fs.mkdir("/dst").unwrap();
    write_file(&fs, "/src/long_note.txt", b"hello");

    // Case-only rename updates spelling in place and preserves alias.
    fs.rename("/src/long_note.txt", "/src/Long_Note.TXT").unwrap();
    assert_eq!(listed(&fs, "/src"), ["Long_Note.TXT"]);
    assert_eq!(read_file(&fs, "/src/LONG_N~1.TXT"), b"hello");

    // Cross-directory file rename updates both folders.
    fs.rename("/src/Long_Note.TXT", "/dst/moved_note.txt").unwrap();
    assert!(listed(&fs, "/src").is_empty());
    assert_eq!(listed(&fs, "/dst"), ["moved_note.txt"]);
    assert_eq!(fs.stat("/src/LONG_N~1.TXT").unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(read_file(&fs, "/dst/MOVED_~1.TXT"), b"hello");

    // Renaming onto a distinct existing entry fails with AlreadyExists.
    write_file(&fs, "/dst/taken.txt", b"other");
    let clash = fs.rename("/dst/moved_note.txt", "/dst/taken.txt").unwrap_err();
    assert_eq!((clash.kind(), Failure::of_io(&clash)), (io::ErrorKind::AlreadyExists, Failure::DestinationExists));
    assert_eq!(read_file(&fs, "/dst/taken.txt"), b"other");

    // Cross-directory folder rename moves nested children cleanly.
    fs.mkdir("/src/folder_one").unwrap();
    fs.mkdir("/src/folder_one/nested_dir").unwrap();
    write_file(&fs, "/src/folder_one/nested_dir/deep_file.bin", b"nested");
    assert_eq!(
        fs.rename("/src/folder_one", "/src/folder_one/nested_dir/loop").unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    fs.rename("/src/folder_one", "/dst/folder_two").unwrap();
    assert!(listed(&fs, "/src").is_empty());
    assert_eq!(fs.stat("/src/FOLDER~1").unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(read_file(&fs, "/dst/folder_two/nested_dir/deep_file.bin"), b"nested");
    assert_eq!(read_file(&fs, "/dst/FOLDER~1/NESTED~1/DEEP_F~1.BIN"), b"nested");

    // Removing non-empty and empty folders cleans the virtual tree.
    fs.remove_dir("/dst/folder_two").unwrap();
    assert_eq!(fs.stat("/dst/folder_two").unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(fs.stat("/dst/FOLDER~1").unwrap_err().kind(), io::ErrorKind::NotFound);
    fs.mkdir("/dst/folder_two").unwrap();
    write_file(&fs, "/dst/folder_two/reborn.txt", b"fresh");
    assert_eq!(read_file(&fs, "/dst/FOLDER~1/reborn.txt"), b"fresh");
    fs.remove_dir("/dst/folder_two").unwrap();

    fs.mkdir("/dst/empty_dir").unwrap();
    fs.remove_dir("/dst/EMPTY_~1").unwrap();
    assert_eq!(fs.stat("/dst/empty_dir").unwrap_err().kind(), io::ErrorKind::NotFound);
    fs.mkdir("/dst/empty_dir").unwrap();
    assert!(fs.stat("/dst/EMPTY_~1").unwrap().is_folder);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn storage_guards_block_real_stand_in_short_aliases() {
    let root = fresh_root("guard-aliases");
    let sd = Arc::new(HostFs::new(root.join("sd")).unwrap().with_card_names());
    let ctr = Arc::new(HostFs::new(root.join("ctr")).unwrap().on(Storage::CtrNand).with_card_names());
    let twl = Arc::new(HostFs::new(root.join("twl")).unwrap().on(Storage::TwlNand).with_card_names());
    let console = Storages::new(sd).with_nand(Some(ctr), Some(twl)).with_nand_writes();

    let planted = [
        ("/:ctrnand/rw/sys/SecureInfo_A", "/:ctrnand/rw/sys/SECURE~1", "/!ctrnand/rw/sys/SECURE~1"),
        ("/:ctrnand/rw/sys/SecureInfo_B", "/:ctrnand/rw/sys/SECURE~2", "/!ctrnand/rw/sys/SECURE~2"),
        ("/:ctrnand/rw/sys/LocalFriendCodeSeed_A", "/:ctrnand/rw/sys/LOCALF~1", "/!ctrnand/rw/sys/LOCALF~1"),
        ("/:ctrnand/private/movable (2).sed", "/:ctrnand/private/MOVABL~1.SED", "/!ctrnand/private/MOVABL~1.SED"),
        ("/:twlnand/sys/HWINFO_S.dat.part", "/:twlnand/sys/HWINFO~1.PAR", "/!twlnand/sys/HWINFO~1.PAR"),
    ];
    for (real, _, _) in planted {
        card::ensure_dirs(&console, paths::parent(real)).unwrap();
        write_file(&console, real, real.as_bytes());
    }
    let network = Arc::new(console.clone().refusing_identifying());
    let settings = Settings { is_debug: true, is_nand_on: true, ..Settings::default() };
    let served = Served::new(network.clone(), State::new(settings));
    let refusal =
        |opened: io::Result<Box<dyn crate::platform::FileRead>>| opened.err().and_then(|err| Failure::carried(&err));

    for (real, console_alias, shared_alias) in planted {
        assert_eq!(read_file(&console, console_alias), real.as_bytes(), "{console_alias}");
        assert_eq!(refusal(network.open(console_alias)), Some(Failure::UniqueToConsole), "{console_alias}");
        assert_eq!(refusal(served.open(shared_alias)), Some(Failure::UniqueToConsole), "{shared_alias}");
    }
    let _ = fs::remove_dir_all(&root);
}
