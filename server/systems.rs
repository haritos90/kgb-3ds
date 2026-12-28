//! `systems.tsv` and `cores.tsv` as code: older systems and their cores.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::fs;
use std::ops::RangeInclusive;
use std::path::Path;

use crate::tsv;

const SYSTEMS: &str = "systems.tsv";
const SYSTEM_COLUMNS: [&str; 6] = ["key", "form", "name", "endings", "folder", "cores"];
const CORES: &str = "cores.tsv";
const CORE_COLUMNS: [&str; 6] = ["key", "name", "short", "product", "unique", "endings"];
/// Joins the parts of one cell.
const SEPARATOR: char = '|';
/// RetroArch's core titles have these unique IDs and product start.
const CORE_UNIQUES: RangeInclusive<u32> = 0xBAC01..=0xBACFF;
const CORE_PRODUCT: &str = "RARCH-";
/// A title keeps this many bytes of its product code.
const PRODUCT_MAX_BYTES: usize = 16;
/// Each system's own games folder lies in here.
const GAMES_ROOT: &str = "/roms/";

/// A core row as Rust, and the endings it takes.
struct Core {
    code: String,
    endings: HashSet<String>,
}

/// Whether `part` is an ending as info files write them.
fn is_ending(part: &str) -> bool {
    !part.is_empty() && part.chars().all(|character| character.is_ascii_lowercase() || character.is_ascii_digit())
}

/// Each core row, by its key.
fn cores() -> HashMap<String, Core> {
    let (columns, rows) = tsv::read(CORES);
    assert!(columns == CORE_COLUMNS, "{CORES}: the header is {CORE_COLUMNS:?}");
    tsv::check_keys(&rows);
    let mut uniques = HashSet::new();
    let mut core = |row: &tsv::Row| {
        let [key, name, short, product, unique, endings] =
            <[&String; 6]>::try_from(row.cells.iter().collect::<Vec<_>>()).unwrap();
        let unique = u32::from_str_radix(unique, 16).ok().filter(|unique| CORE_UNIQUES.contains(unique));
        let unique = unique.unwrap_or_else(|| panic!("{}: the unique ID is not one of RetroArch's cores", row.at));
        assert!(uniques.insert(unique), "{}: the unique ID {unique:X} is taken", row.at);
        assert!(product.starts_with(CORE_PRODUCT), "{}: the product does not start {CORE_PRODUCT}", row.at);
        let fits = product.len() <= PRODUCT_MAX_BYTES;
        assert!(fits, "{}: a title keeps only {PRODUCT_MAX_BYTES} bytes of the product", row.at);
        assert!(!name.is_empty() && !short.is_empty(), "{}: the core has no name", row.at);
        let endings = parts(&row.at, endings, is_ending);
        let quoted: Vec<String> = endings.iter().map(|part| format!("{part:?}")).collect();
        let (named, quoted) = (format!("{key:?}, name: {name:?}, short: {short:?}"), quoted.join(", "));
        let code = format!("Core {{ key: {named}, product: {product:?}, unique: 0x{unique:X}, endings: &[{quoted}] }}");
        (key.clone(), Core { code, endings: endings.iter().map(ToString::to_string).collect() })
    };
    rows.iter().map(&mut core).collect()
}

/// `text`'s parts, each checked by `is_fit`.
fn parts<'a>(at: &str, text: &'a str, is_fit: impl Fn(&str) -> bool) -> Vec<&'a str> {
    let parts: Vec<&str> = text.split(SEPARATOR).collect();
    assert!(parts.iter().all(|part| is_fit(part)), "{at}: `{text}` has a part that does not fit");
    parts
}

/// The enum of systems, in the table's order.
fn write_enum(code: &mut String, variants: &[String]) {
    code.push_str("/// An older system whose games RetroArch's core titles run.\n");
    code.push_str("#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]\npub enum System {\n");
    variants.iter().for_each(|variant| writeln!(code, "    {variant},").unwrap());
    writeln!(code, "}}\n\nimpl System {{\n    pub const ALL: [System; {}] = [", variants.len()).unwrap();
    variants.iter().for_each(|variant| writeln!(code, "        System::{variant},").unwrap());
    code.push_str("    ];\n}\n\n");
}

/// Writes the systems, their endings, folders and cores.
pub fn write(out: &Path) {
    let cores = cores();
    let (columns, rows) = tsv::read(SYSTEMS);
    assert!(columns == SYSTEM_COLUMNS, "{SYSTEMS}: the header is {SYSTEM_COLUMNS:?}");
    tsv::check_keys(&rows);
    let (mut folders, mut used) = (HashMap::<String, Vec<String>>::new(), HashSet::new());
    let mut cells: [Vec<String>; 6] = Default::default();
    for row in &rows {
        let [key, form, name, ending, folder, listed] =
            <[&String; 6]>::try_from(row.cells.iter().collect::<Vec<_>>()).unwrap();
        assert!(tsv::is_key(form) && tsv::is_key(name), "{}: a label is not a key", row.at);
        let ending = parts(&row.at, ending, |part| tsv::is_key(part) && !part.contains('_'));
        ending.iter().for_each(|part| folders.entry(part.to_string()).or_default().push(folder.to_lowercase()));
        let is_folder = folder.starts_with(GAMES_ROOT) && !folder.ends_with('/') && !folder.contains("//");
        assert!(is_folder, "{}: the folder is not one under {GAMES_ROOT}", row.at);
        let listed = parts(&row.at, listed, |part| cores.contains_key(part));
        used.extend(listed.iter().map(ToString::to_string));
        let untaken: Vec<&&str> =
            ending.iter().filter(|part| listed.iter().all(|core| !cores[*core].endings.contains(**part))).collect();
        assert!(untaken.is_empty(), "{}: no core listed names {untaken:?}", row.at);
        let quoted: Vec<String> = ending.iter().map(|part| format!("{part:?}")).collect();
        let written: Vec<&str> = listed.iter().map(|part| cores[*part].code.as_str()).collect();
        cells[0].push(format!("{key:?}"));
        cells[1].push(format!("Label::{}", tsv::camel(form)));
        cells[2].push(format!("Label::{}", tsv::camel(name)));
        cells[3].push(format!("&[{}]", quoted.join(", ")));
        cells[4].push(format!("{folder:?}"));
        cells[5].push(format!("&[{}]", written.join(", ")));
    }
    // Systems sharing an ending are told apart by their folder.
    let blind = folders.iter().filter(|(_, held)| held.iter().collect::<HashSet<_>>().len() < held.len());
    let blind: Vec<&String> = blind.map(|(ending, _)| ending).collect();
    assert!(blind.is_empty(), "{SYSTEMS}: one folder takes {blind:?} twice");
    let unused: Vec<&String> = cores.keys().filter(|key| !used.contains(*key)).collect();
    assert!(unused.is_empty(), "{CORES}: no system runs {unused:?}");
    let mut code = String::new();
    write_enum(&mut code, &rows.iter().map(|row| tsv::camel(&row.cells[0])).collect::<Vec<_>>());
    let arrays = [
        ("KEYS", "&str"),
        ("FORMS", "Label"),
        ("NAMES", "Label"),
        ("ENDINGS", "&[&str]"),
        ("FOLDERS", "&str"),
        ("CORES", "&[Core]"),
    ];
    for ((name, kind), items) in arrays.into_iter().zip(&cells) {
        tsv::write_array(&mut code, name, kind, items);
    }
    fs::write(out, code).unwrap();
}
