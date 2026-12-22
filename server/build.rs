//! Writes the tables and gzipped pages as code.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a failure here stops the build")]

#[path = "../lang/src/app.rs"]
mod app;
#[path = "../lang/case.rs"]
mod case;
mod messages;
mod pages;
#[expect(dead_code, reason = "the build only puts pages together")]
mod parts;
mod strip;
mod systems;
#[path = "../lang/table.rs"]
#[expect(dead_code, reason = "the server reads only the gaps of its log texts")]
mod table;
#[path = "../ui/themes.rs"]
mod themes;
#[path = "../tools/tsv.rs"]
mod tsv;

use std::path::{Path, PathBuf};
use std::{env, fs};

/// The pages and their parts.
const WEB: &str = "web";
/// Pages gzipped for the app to carry.
const PAGES: [&str; 2] = ["index.html", "speed.html"];
/// The PIN page, filled in further when sent.
const LOGIN_PAGE: &str = "login.html";
/// A gzip header: deflate, no name or time.
const GZIP_HEAD: [u8; 10] = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 2, 0xff];
const BEST_LEVEL: u8 = 10;
const CHANGES: &str = "../CHANGES.md";
/// Release sections the app carries, packed alone.
const CHANGES_KEPT: usize = 10;
const CHANGES_PACKED: &str = "changes.deflate";
/// A section's title starts a line.
const SECTION_START: &str = "\n## ";
const TOASTS: &str = "toasts.tsv";
const TOAST_COLUMNS: [&str; 4] = ["key", "type", "text", "shown_ms"];
const TOAST_KINDS: [&str; 5] = ["pending", "info", "success", "warning", "error"];
const FAILURES: &str = "failures.tsv";
const FAILURE_COLUMNS: [&str; 4] = ["key", "status", "message", "fix"];
/// Title ID high halves: name, value and what they hold.
const HIGHS: [(&str, u32, &str); 6] = [
    ("GAME", 0x0004_0000, "Games and applications."),
    ("DEMO", 0x0004_0002, "Demos."),
    ("UPDATE", 0x0004_000E, "Updates."),
    ("DLC", 0x0004_008C, "Downloadable content."),
    ("SYSTEM", 0x0004_0010, "System applications."),
    ("DSIWARE", 0x0004_8004, "DSiWare."),
];
fn out(name: &str) -> PathBuf {
    PathBuf::from(env::var("OUT_DIR").unwrap()).join(name)
}

/// `toasts.tsv` as code; an unknown text fails to compile.
fn toasts() {
    let (columns, rows) = tsv::read(TOASTS);
    assert!(columns == TOAST_COLUMNS, "{TOASTS}: the header is {TOAST_COLUMNS:?}");
    tsv::check_keys(&rows);
    for row in &rows {
        let [_, kind, text, shown] = &row.cells[..] else { panic!("{}: the header has four cells", row.at) };
        assert!(TOAST_KINDS.contains(&kind.as_str()), "{}: unknown type `{kind}`", row.at);
        assert!(tsv::is_key(text), "{}: text `{text}` is not a translation key", row.at);
        assert!(shown.is_empty() || shown.parse::<u16>().is_ok(), "{}: `{shown}` is not milliseconds", row.at);
    }
    let cell =
        |at: usize, show: &dyn Fn(&str) -> String| rows.iter().map(|row| show(&row.cells[at])).collect::<Vec<_>>();
    let mut code = String::new();
    tsv::write_enum(&mut code, "pub", "Toast", &cell(0, &tsv::camel));
    tsv::write_array(&mut code, "KINDS", "Kind", &cell(1, &|kind| format!("Kind::{}", tsv::camel(kind))));
    tsv::write_array(&mut code, "LABELS", "Label", &cell(2, &|key| format!("Label::{}", tsv::camel(key))));
    let shown = |text: &str| if text.is_empty() { "None".into() } else { format!("Some({text})") };
    tsv::write_array(&mut code, "SHOWN_MS", "Option<u16>", &cell(3, &shown));
    fs::write(out("toasts.rs"), code).unwrap();
}

/// `failures.tsv` as code; an unknown label key fails to compile.
fn failures() -> Vec<pages::Failure> {
    let (columns, rows) = tsv::read(FAILURES);
    assert!(columns == FAILURE_COLUMNS, "{FAILURES}: the header is {FAILURE_COLUMNS:?}");
    tsv::check_keys(&rows);
    let cell = |at: usize| -> Vec<String> { rows.iter().map(|row| row.cells[at].clone()).collect() };
    for row in &rows {
        let status = &row.cells[1];
        assert!(
            status.parse::<u16>().is_ok_and(|number| number >= 400),
            "{}: status `{status}` is not an error status",
            row.at
        );
        assert!(row.cells[2..].iter().all(|label| tsv::is_key(label)), "{}: a label is not a key", row.at);
    }
    let label = |cells: Vec<String>| cells.iter().map(|key| format!("Label::{}", tsv::camel(key))).collect::<Vec<_>>();
    let mut code = String::new();
    tsv::write_enum(&mut code, "pub", "Failure", &cell(0).iter().map(|key| tsv::camel(key)).collect::<Vec<_>>());
    tsv::write_array(&mut code, "KEYS", "&str", &cell(0).iter().map(|key| format!("{key:?}")).collect::<Vec<_>>());
    tsv::write_array(&mut code, "STATUSES", "u16", &cell(1));
    tsv::write_array(&mut code, "MESSAGES", "Label", &label(cell(2)));
    tsv::write_array(&mut code, "FIXES", "Label", &label(cell(3)));
    fs::write(out("failures.rs"), code).unwrap();
    let failure = |row: tsv::Row| {
        let [key, _, message, fix] = <[String; FAILURE_COLUMNS.len()]>::try_from(row.cells).unwrap();
        pages::Failure { key, message, fix }
    };
    rows.into_iter().map(failure).collect()
}

/// The high halves as constants.
fn title_ids() {
    let constant =
        |(name, value, doc): &(&str, u32, &str)| format!("/// {doc}\npub const {name}: u32 = 0x{value:08X};\n");
    fs::write(out("title_id.rs"), HIGHS.iter().map(constant).collect::<String>()).unwrap();
}

/// The newest sections of `CHANGES.md`, deflated for the app.
fn changes() {
    println!("cargo::rerun-if-changed={CHANGES}");
    let text = fs::read_to_string(CHANGES).unwrap();
    let mut starts = text.match_indices(SECTION_START).map(|(at, _)| at + 1);
    let start = starts.next().unwrap_or(text.len());
    let end = starts.nth(CHANGES_KEPT - 1).unwrap_or(text.len());
    let packed = miniz_oxide::deflate::compress_to_vec(&text.as_bytes()[start..end], BEST_LEVEL);
    fs::write(out(CHANGES_PACKED), packed).unwrap();
}

/// A page put together from its parts, its marks filled.
fn page(known: &pages::Known, name: &str) -> String {
    known.splice(name, &parts::assembled(Path::new(WEB), name))
}

/// The web pages, filled, squeezed and gzipped for the app.
fn pages(failures: Vec<pages::Failure>) {
    let sources = pages::SOURCES.iter().map(|(_, file, _)| *file);
    sources.chain([pages::HOMEBREW.0, WEB]).for_each(|file| println!("cargo::rerun-if-changed={file}"));
    let known = pages::Known::read(failures, &HIGHS);
    fs::write(out(LOGIN_PAGE), page(&known, LOGIN_PAGE)).unwrap();
    for name in PAGES {
        let text = strip::strip(&page(&known, name)).into_bytes();
        let mut gzip = GZIP_HEAD.to_vec();
        gzip.extend(miniz_oxide::deflate::compress_to_vec(&text, BEST_LEVEL));
        gzip.extend(crc32fast::hash(&text).to_le_bytes());
        gzip.extend(u32::try_from(text.len()).unwrap().to_le_bytes());
        fs::write(out(&format!("{name}.gz")), gzip).unwrap();
    }
}

/// Runs `git` with `args`; none when git is unavailable.
fn git(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !text.is_empty()).then_some(text)
}

/// Stamps the build time: env, commit, else now.
fn built() {
    println!("cargo::rerun-if-env-changed=SOURCE_DATE_EPOCH");
    println!("cargo::rerun-if-changed=../Cargo.toml");
    let watch = |name: &str| {
        if let Some(path) = git(&["rev-parse", "--git-path", name]).filter(|path| Path::new(path).exists()) {
            println!("cargo::rerun-if-changed={path}");
            return true;
        }
        false
    };
    watch("HEAD");
    if let Some(reference) = git(&["symbolic-ref", "-q", "HEAD"])
        && !watch(&reference)
    {
        watch("packed-refs");
    }
    let from_env = env::var("SOURCE_DATE_EPOCH").ok().and_then(|value| value.parse::<u64>().ok());
    let from_git = || git(&["log", "-1", "--format=%ct"]).and_then(|value| value.parse::<u64>().ok());
    let from_clock =
        || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let at = from_env.or_else(from_git).unwrap_or_else(from_clock);
    let code = format!("/// When this build was made, in seconds since 1970.\npub const BUILT: u64 = {at};\n");
    fs::write(out("built.rs"), code).unwrap();
}

fn main() {
    built();
    changes();
    messages::write(&out("messages.rs"));
    toasts();
    let failures = failures();
    pages(failures);
    title_ids();
    systems::write(&out("systems.rs"));
}
