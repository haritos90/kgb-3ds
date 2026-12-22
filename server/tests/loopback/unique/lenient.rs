//! File systems that take names they were not given.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use server::host::{HostFs, HostSystem};
use server::install::Installer;
use server::net::{Server, Timeouts};
use server::paths;
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use server::signature::RELEASE_KEY;
use server::state::State;
use server::storage::Storage;
use server::storage::joined::Storages;

use super::{bytes_of, shows_bytes};
use crate::fixture::{Kept, NAND_PIN, PIN_WINDOW, show_nand_pin};
use crate::nand::{NAND_BASIC, open};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// How a made-up NAND takes names it was not given.
#[derive(Clone, Copy)]
enum Takes {
    /// FAT's short name made with no number: `SECUREIN`.
    Untailed,
    /// Wide forms as ASCII, and `\\` or `¥` as `/`.
    Fullwidth,
    /// Without the letters Unicode says to ignore.
    Unseen,
}

/// Unicode's default ignorable letters.
fn is_ignorable(letter: char) -> bool {
    matches!(u32::from(letter),
        0xAD | 0x34F | 0x61C | 0x115F..=0x1160 | 0x17B4..=0x17B5 | 0x180B..=0x180F | 0x200B..=0x200F
        | 0x202A..=0x202E | 0x2060..=0x206F | 0x3164 | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFF8
        | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0000..=0xE0FFF)
}

/// `letter` as `Takes::Fullwidth` reads it.
fn plain(letter: char) -> char {
    match letter {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(u32::from(letter) - 0xFEE0).unwrap_or(letter),
        _ => letter,
    }
}

/// `path` with every byte but letters, digits and `/!._-~` escaped.
fn escaped(path: &str) -> String {
    let kept = |byte: u8| byte.is_ascii_alphanumeric() || b"/!._-~".contains(&byte);
    let byte = |byte: u8| if kept(byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") };
    path.bytes().map(byte).collect()
}

/// The short name FAT makes for `name` with no number.
fn untailed(name: &str) -> String {
    let name = name.trim_start_matches('.');
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let squashed = |text: &str, most: usize| -> String {
        text.chars().filter(|letter| !matches!(letter, ' ' | '.')).take(most).collect::<String>().to_uppercase()
    };
    let (stem, extension) = (squashed(stem, 8), squashed(extension, 3));
    if extension.is_empty() { stem } else { format!("{stem}.{extension}") }
}

/// A NAND part whose lookups go as `takes` says.
struct Lenient {
    inner: HostFs,
    storage: Storage,
    takes: Takes,
}

impl Lenient {
    /// The entry in `folder` that `step` names.
    fn named(&self, folder: &str, step: &str) -> String {
        let mut found = step.to_string();
        if matches!(self.takes, Takes::Untailed) {
            let _ = self.inner.list(folder, &mut |entry| {
                let is_named = paths::is_same(&entry.name, step) || untailed(&entry.name) == step.to_uppercase();
                if is_named {
                    found = entry.name;
                }
                !is_named
            });
        }
        found
    }

    fn resolve(&self, path: &str) -> String {
        let root = self.storage.root();
        let Some(rest) = path.strip_prefix(root) else { return path.to_string() };
        let rest: String = match self.takes {
            Takes::Fullwidth => rest.chars().map(plain).collect(),
            Takes::Unseen => rest.chars().filter(|letter| !is_ignorable(*letter)).collect(),
            Takes::Untailed => rest.into(),
        };
        // Each folder walked, so `..` steps back.
        let mut walked = vec![root.to_string()];
        for step in rest.split(['/', '\\', '\u{A5}']) {
            let at = walked.last().cloned().unwrap_or_default();
            match step {
                "" | "." => {}
                ".." => walked.truncate(walked.len().saturating_sub(1).max(1)),
                _ => walked.push(paths::join(&at, &self.named(&at, step))),
            }
        }
        walked.pop().unwrap_or_default()
    }
}

impl Fs for Lenient {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(&self.resolve(path))
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(&self.resolve(path), each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(&self.resolve(path))
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.create(&self.resolve(path), size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(&self.resolve(path), size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(&self.resolve(path))
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(&self.resolve(path))
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(&self.resolve(path))
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(&self.resolve(from), &self.resolve(to))
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

/// A server whose NAND parts take names as `takes` says.
struct Console {
    server: Server,
    root: PathBuf,
    kept: Kept,
}

impl Console {
    /// `ctr_files` and `twl_files` lie in the two NAND parts.
    fn new(takes: Takes, ctr_files: &[&str], twl_files: &[&str]) -> Console {
        let id = format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/lenient").join(id);
        for (part, files) in [("ctr", ctr_files), ("twl", twl_files)] {
            for file in files {
                let at = root.join(part).join(file);
                fs::create_dir_all(at.parent().unwrap()).unwrap();
                fs::write(&at, bytes_of(file)).unwrap();
            }
        }
        for folder in ["sd", "ctr", "twl"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let host = |folder: &str| HostFs::new(root.join(folder)).unwrap();
        let sd: Arc<dyn Fs> = Arc::new(host("sd"));
        let lenient = |folder: &str, storage: Storage| -> Arc<dyn Fs> {
            Arc::new(Lenient { inner: host(folder).on(storage), storage, takes })
        };
        let ctr = lenient("ctr", Storage::CtrNand);
        let twl = lenient("twl", Storage::TwlNand);
        let storages = Arc::new(Storages::new(sd.clone()).with_nand(Some(ctr), Some(twl)));
        let system = Arc::new(HostSystem::default());
        let state = State::new(open());
        show_nand_pin(&state, PIN_WINDOW, NAND_PIN);
        let installer = Installer::start_trusting(system.clone(), sd, state.clone(), RELEASE_KEY).unwrap();
        let server = Server::start_with(system, storages, state, installer, 0, Timeouts::default()).unwrap();
        Console { server, root, kept: Kept::default() }
    }

    /// Each reading route asked for `path` that showed the bytes.
    fn carried(&self, path: &str) -> Vec<String> {
        let path = escaped(path);
        let path = path.as_str();
        let hash = format!("/:api/hash?path={path}");
        let asks: [(&str, &[(&str, &str)]); 4] =
            [(path, &[]), (path, &[("Range", "bytes=0-3")]), (path, &[("If-None-Match", "*")]), (&hash, &[])];
        let mut carried = Vec::new();
        for (asked, headers) in asks {
            let signed: Vec<(&str, &str)> = headers.iter().copied().chain([NAND_BASIC]).collect();
            let answer = self.kept.call(self.server.port(), "GET", asked, &signed, b"");
            if shows_bytes(&answer) || answer.status / 100 == 2 {
                carried.push(format!("{asked} {headers:?}: {} {}", answer.status, answer.text()));
            }
        }
        carried
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        self.kept.close();
        self.server.stop();
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_short_name_made_without_a_number_is_refused() {
    let files = [
        "rw/sys/SecureInfo_A",
        "rw/sys/LocalFriendCodeSeed_B",
        "rw/sys/.SecureInfo_C.kgb-old",
        "rw/sys/notes-of-mine.txt",
        "private/.movable.sed.kgb-old",
        "private/movable (2).sed",
        "dbs/ticket.db.part",
        "ro/sys/HWCAL0.dat.part",
    ];
    let twl_files = [
        "sys/HWINFO_S.dat",
        "sys/.HWINFO_N.dat.kgb-old",
        "shared1/TWLCFG0.dat.part",
        "shared1/.TWLCFG1.dat.kgb-old",
        "sys/dev.kp.part",
        "sys/notes-of-mine.txt",
    ];
    let console = Console::new(Takes::Untailed, &files, &twl_files);
    // The file system does take such names.
    assert!(!console.carried("/!ctrnand/rw/sys/NOTES-OF.TXT").is_empty());
    assert!(!console.carried("/!twlnand/sys/NOTES-OF.TXT").is_empty());
    let aliases = [
        "rw/sys/SECUREIN",
        "rw/sys/securein",
        "rw/sys/LOCALFRI",
        "rw/sys/SECUREIN.HUB",
        "private/MOVABLES.HUB",
        "private/MOVABLE(.SED",
        "dbs/TICKETDB.PAR",
        "ro/sys/HWCAL0DA.PAR",
    ];
    let dsi_aliases = ["sys/HWINFO_N.HUB", "shared1/TWLCFG0D.PAR", "shared1/TWLCFG1D.HUB", "sys/DEVKP.PAR"];
    let ctr = aliases.iter().map(|alias| format!("/!ctrnand/{alias}"));
    let carried: Vec<String> = ctr
        .chain(dsi_aliases.iter().map(|alias| format!("/!twlnand/{alias}")))
        .flat_map(|path| console.carried(&path))
        .collect();
    assert!(carried.is_empty(), "{}", carried.join("\n"));
}

#[test]
fn slash_like_letters_split_the_path_before_it_is_read() {
    let twl_files = ["sys/HWINFO_S.dat", "shared1/TWLCFG0.dat", "sys/dev.kp", "sys/notes.txt"];
    let ctr_files = ["rw/sys/SecureInfo_A", "rw/sys/notes.txt", "private/movable.sed"];
    let console = Console::new(Takes::Fullwidth, &ctr_files, &twl_files);
    for taken in ["rw\u{FF0F}sys\u{FF0F}notes.txt", "rw/sys\u{A5}notes.txt", "rw\u{FF3C}sys/notes.txt"] {
        assert!(!console.carried(&format!("/!ctrnand/{taken}")).is_empty(), "{taken}");
    }
    let asked = [
        "rw/sys\u{FF0F}SecureInfo_A",
        "rw\u{FF0F}sys\u{FF0F}SecureInfo_A",
        "rw/sys\u{FF3C}SecureInfo_A",
        "rw/sys\u{A5}SecureInfo_A",
        "private\u{FF0F}movable.sed",
        "rw/sys/SecureInfo_A/\u{FF0E}",
        "rw/sys/x/\u{FF0E}\u{FF0E}/SecureInfo_A",
        "rw/x/\u{FF0E}\u{FF0E}/sys/SecureInfo_A",
    ];
    let dsi_asked = [
        "sys\u{FF0F}HWINFO_S.dat",
        "shared1\u{FF3C}TWLCFG0.dat",
        "sys\u{A5}dev.kp",
        "sys/dev.kp/\u{FF0E}",
        "sys/x/\u{FF0E}\u{FF0E}/HWINFO_S.dat",
    ];
    for taken in ["sys\u{FF0F}notes.txt", "sys\u{A5}notes.txt"] {
        assert!(!console.carried(&format!("/!twlnand/{taken}")).is_empty(), "{taken}");
    }
    let ctr = asked.iter().map(|path| format!("/!ctrnand/{path}"));
    let carried: Vec<String> = ctr
        .chain(dsi_asked.iter().map(|path| format!("/!twlnand/{path}")))
        .flat_map(|path| console.carried(&path))
        .collect();
    assert!(carried.is_empty(), "{}", carried.join("\n"));
}

/// One letter of each range Unicode says to ignore.
const UNSEEN: [char; 21] = [
    '\u{AD}',
    '\u{34F}',
    '\u{61C}',
    '\u{115F}',
    '\u{17B4}',
    '\u{180B}',
    '\u{180E}',
    '\u{200B}',
    '\u{200E}',
    '\u{202E}',
    '\u{2060}',
    '\u{2066}',
    '\u{206A}',
    '\u{3164}',
    '\u{FE00}',
    '\u{FE0F}',
    '\u{FEFF}',
    '\u{FFA0}',
    '\u{1BCA0}',
    '\u{1D173}',
    '\u{E0041}',
];

#[test]
fn letters_a_file_system_may_skip_hide_no_name() {
    let ctr_files = ["rw/sys/SecureInfo_A", "rw/sys/notes.txt"];
    let console = Console::new(Takes::Unseen, &ctr_files, &["sys/HWINFO_N.dat", "sys/dev.kp", "sys/notes.txt"]);
    let mut carried = Vec::new();
    for letter in UNSEEN {
        assert!(
            !console.carried(&format!("/!ctrnand/rw/sys/notes{letter}.txt")).is_empty(),
            "U+{:04X}",
            u32::from(letter)
        );
        for name in [format!("Secure{letter}Info_A"), format!("SecureInfo_A{letter}"), format!("{letter}SecureInfo_A")]
        {
            carried.extend(console.carried(&format!("/!ctrnand/rw/sys/{name}")));
        }
        assert!(
            !console.carried(&format!("/!twlnand/sys/notes{letter}.txt")).is_empty(),
            "U+{:04X}",
            u32::from(letter)
        );
        let dsi = [format!("HWINFO_N.dat{letter}"), format!("HW{letter}INFO_N.dat"), format!("{letter}dev.kp")];
        for name in dsi {
            carried.extend(console.carried(&format!("/!twlnand/sys/{name}")));
        }
    }
    assert!(carried.is_empty(), "{}", carried.join("\n"));
}

#[test]
fn no_spelling_reaches_a_system_save() {
    let id0 = "0123456789abcdef0123456789abcdef";
    let save = format!("data/{id0}/sysdata/00010017/00000000");
    let console = Console::new(Takes::Fullwidth, &[save.as_str(), "data/notes.txt"], &[]);
    assert!(!console.carried("/!ctrnand/data\u{FF0F}notes.txt").is_empty());
    let asked = [
        save.clone(),
        format!("data/{id0}/x/\u{FF0E}\u{FF0E}/sysdata/00010017/00000000"),
        format!("data\u{FF0F}{id0}\u{FF0F}sysdata\u{FF0F}00010017\u{FF0F}00000000"),
        format!("data/{id0}/\u{FF33}\u{FF39}\u{FF33}data/00010017/00000000"),
    ];
    let carried: Vec<String> = asked.iter().flat_map(|path| console.carried(&format!("/!ctrnand/{path}"))).collect();
    assert!(carried.is_empty(), "{}", carried.join("\n"));
}
