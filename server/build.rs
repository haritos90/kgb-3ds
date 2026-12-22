//! Writes the tables, catalogue and gzipped pages as code.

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
#[path = "src/version.rs"]
#[expect(dead_code, reason = "the build only packs versions")]
mod version;

use std::collections::HashMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::{env, fs};

use version::Version;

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
const CATALOG: &str = "catalog.tsv";
const CATALOG_COLUMNS: [&str; 10] =
    ["title", "kind", "update", "dlc", "released", "genres", "features", "languages", "platform", "name"];
/// Title ID high halves: name, value and what they hold.
const HIGHS: [(&str, u32, &str); 6] = [
    ("GAME", 0x0004_0000, "Games and applications."),
    ("DEMO", 0x0004_0002, "Demos."),
    ("UPDATE", 0x0004_000E, "Updates."),
    ("DLC", 0x0004_008C, "Downloadable content."),
    ("SYSTEM", 0x0004_0010, "System applications."),
    ("DSIWARE", 0x0004_8004, "DSiWare."),
];
/// High halves a catalog row may have, in coded order.
const CATALOG_HIGHS: [&str; 5] = ["GAME", "DEMO", "DSIWARE", "UPDATE", "DLC"];
/// Catalog row kinds and their variants, in coded order.
const CATALOG_KINDS: [(&str, &str); 5] = [
    ("game", "Game"),
    ("virtual_console", "VirtualConsole"),
    ("demo", "Demo"),
    ("dsiware", "DsiWare"),
    ("addon", "Addon"),
];

/// Store data keys and their variants, in bit order.
const GENRES: [(&str, &str); 21] = [
    ("action", "Action"),
    ("adventure", "Adventure"),
    ("arcade", "Arcade"),
    ("board", "Board"),
    ("communication", "Communication"),
    ("education", "Education"),
    ("fighting", "Fighting"),
    ("lifestyle", "Lifestyle"),
    ("multiplayer", "Multiplayer"),
    ("music", "Music"),
    ("party", "Party"),
    ("platformer", "Platformer"),
    ("puzzle", "Puzzle"),
    ("racing", "Racing"),
    ("rpg", "RolePlaying"),
    ("shooter", "Shooter"),
    ("simulation", "Simulation"),
    ("sports", "Sports"),
    ("strategy", "Strategy"),
    ("training", "Training"),
    ("utility", "Utility"),
];
const FEATURES: [(&str, &str); 13] = [
    ("online", "Online"),
    ("online_only", "OnlineOnly"),
    ("local", "Local"),
    ("download_play", "DownloadPlay"),
    ("streetpass", "StreetPass"),
    ("spotpass", "SpotPass"),
    ("nintendo_network", "NintendoNetwork"),
    ("mii", "Mii"),
    ("amiibo", "Amiibo"),
    ("new_3ds", "New3ds"),
    ("circle_pad_pro", "CirclePadPro"),
    ("ds_wireless", "DsWireless"),
    ("ds_download_play", "DsDownloadPlay"),
];
/// How a game was sold, or its original system.
const PLATFORMS: [(&str, &str); 10] = [
    ("card_download", "CardAndDownload"),
    ("card", "Card"),
    ("download", "Download"),
    ("nes", "Nes"),
    ("snes", "SuperNes"),
    ("game_boy", "GameBoy"),
    ("game_boy_color", "GameBoyColor"),
    ("game_boy_advance", "GameBoyAdvance"),
    ("game_gear", "GameGear"),
    ("pc_engine", "PcEngine"),
];
const LANGUAGES: [&str; 11] = ["en", "ja", "fr", "de", "it", "es", "nl", "pt", "ru", "ko", "zh"];
/// Joins the keys of one cell.
const KEY_SEPARATOR: char = '|';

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

/// Bits of a catalog code taken by the kind.
fn high_shift() -> u32 {
    (CATALOG_KINDS.len() - 1).bit_width()
}

/// Packs a version into 16 bits.
fn version(at: &str, text: &str) -> Option<u16> {
    if text.is_empty() {
        return None;
    }
    let parts: Vec<u32> = text.split('.').map(|part| part.parse().unwrap_or(u32::MAX)).collect();
    assert!(parts.len() == 3, "{at}: version `{text}` is not major.minor.micro");
    let version = Version { major: parts[0], minor: parts[1], micro: parts[2] };
    let packed = version.to_title().unwrap_or_else(|| panic!("{at}: version `{text}` is out of range"));
    assert!(packed != u16::MAX, "{at}: version `{text}` is reserved for none");
    Some(packed)
}

/// A release day; none for an empty cell.
fn day(at: &str, text: &str) -> Option<u16> {
    let days = (!text.is_empty()).then(|| text.parse::<u16>());
    let days = days.transpose().unwrap_or_else(|_| panic!("{at}: release `{text}` is not a day count"));
    assert!(days != Some(u16::MAX), "{at}: release `{text}` is reserved for none");
    days
}

/// The bits of `cell`'s keys, by their place in `keys`.
fn key_bits(at: &str, cell: &str, keys: &[&str]) -> u32 {
    let bit = |key: &str| {
        let place = keys.iter().position(|known| *known == key);
        1 << place.unwrap_or_else(|| panic!("{at}: unknown key `{key}`"))
    };
    cell.split(KEY_SEPARATOR).filter(|key| !key.is_empty()).map(bit).fold(0, |all, one| all | one)
}

/// A row's store data: three key sets and a platform.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Store {
    genres: u32,
    features: u32,
    languages: u32,
    /// Its place in `PLATFORMS` plus one; zero for none.
    platform: u32,
}

impl Store {
    fn of(at: &str, [genres, features, languages, platform]: [&String; 4]) -> Store {
        let keys = |list: &[(&'static str, &str)]| list.iter().map(|(key, _)| *key).collect::<Vec<_>>();
        let platform = (!platform.is_empty()).then(|| key_bits(at, platform, &keys(&PLATFORMS)).trailing_zeros() + 1);
        Store {
            genres: key_bits(at, genres, &keys(&GENRES)),
            features: key_bits(at, features, &keys(&FEATURES)),
            languages: key_bits(at, languages, &LANGUAGES),
            platform: platform.unwrap_or(0),
        }
    }
}

/// Each distinct value once, zero first, and every value's place.
fn dictionary(values: impl Iterator<Item = u32>) -> (Vec<u32>, Vec<u32>) {
    let (mut distinct, mut places) = (vec![0], HashMap::from([(0, 0)]));
    let found = values
        .map(|value| {
            *places.entry(value).or_insert_with(|| {
                distinct.push(value);
                distinct.len() as u32 - 1
            })
        })
        .collect();
    (distinct, found)
}

/// Bits that hold every place of `distinct`.
fn bits_for(distinct: &[u32]) -> u32 {
    (distinct.len().max(2) - 1).bit_width()
}

/// An enum of the variants in `list`, and their keys.
fn keyed_enum(code: &mut String, name: &str, keys: &str, list: &[(&str, &str)]) {
    tsv::write_enum(code, "pub", name, &list.iter().map(|(_, variant)| variant.to_string()).collect::<Vec<_>>());
    tsv::write_array(code, keys, "&str", &list.iter().map(|(key, _)| format!("{key:?}")).collect::<Vec<_>>());
}

/// The store tables: sets, packed entries, and each row's entry.
fn store_code(code: &mut String, stores: &[Store]) {
    let (genres, genre_at) = dictionary(stores.iter().map(|store| store.genres));
    let (features, feature_at) = dictionary(stores.iter().map(|store| store.features));
    let (languages, language_at) = dictionary(stores.iter().map(|store| store.languages));
    let widths = [bits_for(&genres), bits_for(&features), bits_for(&languages), PLATFORMS.len().bit_width()];
    assert!(widths.iter().sum::<u32>() <= u32::BITS, "{CATALOG}: store entries outgrow 32 bits");
    let pack = |at: usize| {
        let fields = [genre_at[at], feature_at[at], language_at[at], stores[at].platform];
        fields.iter().zip(widths).rev().fold(0u32, |packed, (field, width)| packed << width | field)
    };
    let (entries, entry_at) = dictionary((0..stores.len()).map(pack));
    assert!(u16::try_from(entries.len()).is_ok(), "{CATALOG}: too many store entries for 16-bit indexes");
    let [genre_bits, feature_bits, language_bits, _] = widths;
    let constants = [("GENRE_BITS", genre_bits), ("FEATURE_BITS", feature_bits), ("LANGUAGE_BITS", language_bits)];
    code.push_str("/// Bits of a store entry taken by each set's place.\n");
    constants.iter().for_each(|(name, bits)| writeln!(code, "const {name}: u32 = {bits};").unwrap());
    keyed_enum(code, "Genre", "GENRE_KEYS", &GENRES);
    keyed_enum(code, "Feature", "FEATURE_KEYS", &FEATURES);
    keyed_enum(code, "Platform", "PLATFORM_KEYS", &PLATFORMS);
    let codes: Vec<String> = LANGUAGES.iter().map(|code| format!("{:?}", code.to_uppercase())).collect();
    tsv::write_array(code, "LANGUAGE_CODES", "&str", &codes);
    let numbers = |values: &[u32]| values.iter().map(u32::to_string).collect::<Vec<_>>();
    tsv::write_array(code, "GENRE_SETS", "u32", &numbers(&genres));
    tsv::write_array(code, "FEATURE_SETS", "u16", &numbers(&features));
    tsv::write_array(code, "LANGUAGE_SETS", "u16", &numbers(&languages));
    tsv::write_array(code, "STORES", "u32", &numbers(&entries));
    tsv::write_array(code, "STORE", "u16", &numbers(&entry_at));
}

/// One checked row of `catalog.tsv`.
struct Listed {
    high: usize,
    low: u32,
    kind: usize,
    update: Option<u16>,
    dlc: Option<u16>,
    /// Days from 1970 to the release.
    released: Option<u16>,
    store: Store,
}

impl Listed {
    fn of(row: &tsv::Row) -> Listed {
        let tsv::Row { at, cells } = row;
        let [id, kind, update, dlc, released, genres, features, languages, platform, _] =
            <&[String; CATALOG_COLUMNS.len()]>::try_from(cells.as_slice()).unwrap();
        let is_hex = id.len() == 16 && id.bytes().all(|byte| byte.is_ascii_digit() || (b'A'..=b'F').contains(&byte));
        assert!(is_hex, "{at}: title `{id}` is not 16 upper-case hex digits");
        let value = |name: &&str| HIGHS.iter().find(|(high, ..)| high == name).map(|(_, value, _)| *value);
        let id_high = u32::from_str_radix(&id[..8], 16).unwrap();
        let high = CATALOG_HIGHS.iter().position(|name| value(name) == Some(id_high));
        let high = high.unwrap_or_else(|| panic!("{at}: title `{id}` has an unknown category"));
        let kind = CATALOG_KINDS.iter().position(|(key, _)| key == kind);
        let kind = kind.unwrap_or_else(|| panic!("{at}: unknown kind `{}`", cells[1]));
        Listed {
            high,
            low: u32::from_str_radix(&id[8..], 16).unwrap(),
            kind,
            update: version(at, update),
            dlc: version(at, dlc),
            released: day(at, released),
            store: Store::of(at, [genres, features, languages, platform]),
        }
    }
}

/// `catalog.tsv` as static arrays.
fn catalog() {
    let (columns, rows) = tsv::read(CATALOG);
    assert!(columns == CATALOG_COLUMNS, "{CATALOG}: the header is {CATALOG_COLUMNS:?}");
    let ordered = rows.windows(2).all(|pair| pair[0].cells[0] < pair[1].cells[0]);
    assert!(ordered, "{CATALOG}: a title is a duplicate or out of order");
    let mut listed: Vec<Listed> = rows.iter().map(Listed::of).collect();
    listed.sort_by_key(|row| row.low);
    assert!(listed.windows(2).all(|pair| pair[0].low < pair[1].low), "{CATALOG}: two titles share a low half");
    assert!(u16::try_from(listed.len()).is_ok(), "{CATALOG}: too many rows for 16-bit indexes");
    let lows: Vec<String> = listed.iter().map(|row| format!("0x{:08X}", row.low)).collect();
    let shift = high_shift();
    assert!(u8::try_from((CATALOG_HIGHS.len() - 1) << shift).is_ok(), "{CATALOG}: codes outgrow a byte");
    let codes: Vec<String> = listed.iter().map(|row| (row.kind | row.high << shift).to_string()).collect();
    let cell = |version: Option<u16>| version.map_or("NONE".to_string(), |version| version.to_string());
    let newest: Vec<String> = (listed.iter().enumerate())
        .filter(|(_, row)| row.update.is_some() || row.dlc.is_some())
        .map(|(at, row)| format!("Newest {{ row: {at}, update: {}, dlc: {} }}", cell(row.update), cell(row.dlc)))
        .collect();
    let released: Vec<String> = listed.iter().map(|row| cell(row.released)).collect();
    let mut code = format!("/// Bits of a code taken by the kind.\nconst HIGH_SHIFT: u32 = {shift};\n");
    let highs = CATALOG_HIGHS.map(|name| format!("title_id::{name}"));
    tsv::write_array(&mut code, "HIGHS", "u32", &highs);
    code.push_str("/// What a row says a title is; `Addon` is an update or DLC without its base.\n");
    keyed_enum(&mut code, "Listed", "KIND_KEYS", &CATALOG_KINDS);
    tsv::write_array(&mut code, "LOWS", "u32", &lows);
    tsv::write_array(&mut code, "CODES", "u8", &codes);
    tsv::write_array(&mut code, "RELEASED", "u16", &released);
    tsv::write_array(&mut code, "NEWEST", "Newest", &newest);
    store_code(&mut code, &listed.iter().map(|row| row.store).collect::<Vec<_>>());
    fs::write(out("catalog.rs"), code).unwrap();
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
    catalog();
}
