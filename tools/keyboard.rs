//! Keyboard files, one per keyboard: the reader the builds share.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// The keyboard every build has; it leads every list.
pub const ENGLISH: &str = "en";
/// The rows of a letters page.
pub const ROWS: usize = 4;
const EXTENSION: &str = "tsv";
/// Starts a line that only explains.
const NOTE: char = '#';
const KEY_GAP: char = ' ';
const FIELDS: &str = "name, label, shift, row, upper and held";

/// A keyboard as its file gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyboardFile {
    /// The file's name without its extension.
    pub code: String,
    /// As Settings lists it.
    pub name: String,
    /// What the key opening the letters shows.
    pub label: String,
    /// Letters have capitals, so row three starts with Shift.
    pub has_case: bool,
    pub rows: Vec<Vec<char>>,
    /// Capitals Shift would not give by itself.
    pub upper: Vec<Capital>,
    pub held: Vec<Held>,
}

/// A letter and its capital.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capital {
    pub letter: char,
    pub capital: char,
}

/// A letter and what holding it offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub letter: char,
    pub offered: Vec<char>,
}

impl KeyboardFile {
    /// Its file's name, for messages.
    pub fn file(&self) -> String {
        file_name(&self.code)
    }

    /// Shift's `key`: its given capital, else the plain one.
    pub fn capital(&self, key: char) -> char {
        let given = self.upper.iter().find(|upper| upper.letter == key).map(|upper| upper.capital);
        given.unwrap_or_else(|| plain_capital(key))
    }

    /// Every character its keys and held letters type.
    fn typed(&self) -> BTreeSet<char> {
        let held = self.held.iter().flat_map(|held| held.offered.iter().copied());
        self.rows.iter().flatten().copied().chain(held).collect()
    }

    /// Each typed letter that Shift changes, with what it types.
    pub fn capitals(&self) -> Vec<Capital> {
        let letters = self.typed().into_iter().filter(|_| self.has_case);
        let capitals = letters.map(|letter| Capital { letter, capital: self.capital(letter) });
        capitals.filter(|each| each.letter != each.capital).collect()
    }

    /// Every character it types or shows.
    pub fn chars(&self) -> BTreeSet<char> {
        let capitals = self.capitals().into_iter().map(|each| each.capital);
        self.typed().into_iter().chain(capitals).chain(self.label.chars()).collect()
    }
}

/// `key`'s own one-character capital, else `key` itself.
pub fn plain_capital(key: char) -> char {
    let mut upper = key.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(capital), None) => capital,
        _ => key,
    }
}

fn file_name(code: &str) -> String {
    format!("{code}.{EXTENSION}")
}

/// Lower-case letters, digits and underscores, a letter first.
fn is_code(code: &str) -> bool {
    code.starts_with(|first: char| first.is_ascii_lowercase())
        && code
            .chars()
            .all(|character| character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_')
}

/// The fields seen so far.
#[derive(Default)]
struct Found {
    name: Option<String>,
    label: Option<String>,
    has_case: Option<bool>,
    rows: Vec<Vec<char>>,
    upper: Vec<Capital>,
    held: Vec<Held>,
}

/// The keyboard in `text`, the file of keyboard `code`.
pub fn parse(code: &str, text: &str) -> Result<KeyboardFile, String> {
    let file = file_name(code);
    if !is_code(code) {
        return Err(format!("{file}: the name before .{EXTENSION} is the code: a-z, 0-9 and _, a letter first"));
    }
    let mut found = Found::default();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with(NOTE) {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        read_line(&mut found, &cells).map_err(|why| format!("{file} line {}: {why}", i + 1))?;
    }
    finish(code, found).map_err(|why| format!("{file}: {why}"))
}

fn read_line(found: &mut Found, cells: &[&str]) -> Result<(), String> {
    let (field, values) = (cells[0], &cells[1..]);
    let takes = match field {
        "name" | "label" | "shift" | "row" => 1,
        "upper" | "held" => 2,
        _ => return Err(format!("`{field}` is not a field; the fields are {FIELDS}")),
    };
    if values.len() != takes {
        let wanted = if takes == 1 { "one value" } else { "two values" };
        return Err(format!("`{field}` takes {wanted} after a tab, not {}", values.len()));
    }
    match field {
        "name" => once(&mut found.name, field, values[0].to_string()),
        "label" => once(&mut found.label, field, values[0].to_string()),
        "shift" => match values[0] {
            "yes" | "no" => once(&mut found.has_case, field, values[0] == "yes"),
            other => Err(format!("`shift` is yes or no, not `{other}`")),
        },
        "row" => {
            found.rows.push(keys(values[0])?);
            Ok(())
        }
        "upper" => {
            found.upper.push(Capital { letter: one(values[0])?, capital: one(values[1])? });
            Ok(())
        }
        _ => {
            found.held.push(Held { letter: one(values[0])?, offered: keys(values[1])? });
            Ok(())
        }
    }
}

/// Sets a field that a file gives once.
fn once<T>(slot: &mut Option<T>, field: &str, value: T) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("a second `{field}` line"));
    }
    *slot = Some(value);
    Ok(())
}

/// Keys apart by one space, each one character.
fn keys(text: &str) -> Result<Vec<char>, String> {
    if text.is_empty() {
        return Err("no keys after the tab".to_string());
    }
    text.split(KEY_GAP).map(one).collect()
}

fn one(text: &str) -> Result<char, String> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(key), None) if !key.is_control() => Ok(key),
        (None, _) => Err("two spaces in a row: keys are apart by one".to_string()),
        _ => Err(format!("`{text}` is not one character: a key types one")),
    }
}

fn finish(code: &str, found: Found) -> Result<KeyboardFile, String> {
    let needed = |field: &str| format!("no `{field}` line");
    let name = found.name.filter(|name| !name.trim().is_empty()).ok_or_else(|| needed("name"))?;
    let label = found.label.filter(|label| !label.trim().is_empty()).ok_or_else(|| needed("label"))?;
    let has_case = found.has_case.ok_or_else(|| needed("shift"))?;
    if found.rows.len() != ROWS {
        return Err(format!("{} rows; a letters page has {ROWS}", found.rows.len()));
    }
    let mut keys = BTreeSet::new();
    if let Some(twice) = found.rows.iter().flatten().find(|key| !keys.insert(**key)) {
        return Err(format!("`{twice}` is a key twice"));
    }
    if !has_case && !found.upper.is_empty() {
        return Err("`upper` lines need `shift` yes".to_string());
    }
    check_letters(&keys, found.upper.iter().map(|upper| upper.letter), "upper")?;
    check_letters(&keys, found.held.iter().map(|held| held.letter), "held")?;
    for held in &found.held {
        let mut offered = BTreeSet::from([held.letter]);
        if let Some(twice) = held.offered.iter().find(|each| !offered.insert(**each)) {
            return Err(format!("held `{}` offers `{twice}` twice or itself", held.letter));
        }
    }
    let (upper, held) = (found.upper, found.held);
    Ok(KeyboardFile { code: code.to_string(), name, label, has_case, rows: found.rows, upper, held })
}

/// Each `field` line names a key, one line per key.
fn check_letters(keys: &BTreeSet<char>, letters: impl Iterator<Item = char>, field: &str) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for letter in letters {
        if !keys.contains(&letter) {
            return Err(format!("`{letter}` is not a key, so it takes no `{field}` line"));
        }
        if !seen.insert(letter) {
            return Err(format!("`{letter}` has two `{field}` lines"));
        }
    }
    Ok(())
}

/// Every keyboard in `folder`, English first, then by code.
pub fn read_folder(folder: &Path) -> Result<Vec<KeyboardFile>, String> {
    let shown = folder.display();
    let entries = fs::read_dir(folder).map_err(|why| format!("{shown}: {why}"))?;
    let mut paths: Vec<_> = entries.filter_map(|entry| entry.ok().map(|entry| entry.path())).collect();
    paths.retain(|path| path.extension().is_some_and(|extension| extension == EXTENSION));
    let read = |path: &Path| {
        let code = path.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
        let text = fs::read_to_string(path).map_err(|why| format!("{}: {why}", path.display()))?;
        parse(&code, &text).map_err(|why| format!("{shown}/{why}"))
    };
    let mut keyboards = paths.iter().map(|path| read(path)).collect::<Result<Vec<_>, _>>()?;
    keyboards.sort_by(|one, other| (one.code != ENGLISH, &one.code).cmp(&(other.code != ENGLISH, &other.code)));
    Ok(keyboards)
}

/// The app's keyboards: English leads, and no name repeats.
pub fn read_all(folder: &Path) -> Result<Vec<KeyboardFile>, String> {
    let keyboards = read_folder(folder)?;
    check_set(&keyboards).map_err(|why| format!("{}: {why}", folder.display()))?;
    Ok(keyboards)
}

/// English leads, and no two keyboards share a name.
pub fn check_set(keyboards: &[KeyboardFile]) -> Result<(), String> {
    if keyboards.first().is_none_or(|first| first.code != ENGLISH) {
        return Err(format!("no {}: English is the keyboard every build has", file_name(ENGLISH)));
    }
    for (i, keyboard) in keyboards.iter().enumerate() {
        let same = |other: &&KeyboardFile| other.name.to_lowercase() == keyboard.name.to_lowercase();
        if let Some(other) = keyboards[..i].iter().find(same) {
            return Err(format!("{} and {} share the name `{}`", other.file(), keyboard.file(), keyboard.name));
        }
    }
    Ok(())
}

/// Every character of `keyboards`; refused where `can_draw` says no.
pub fn drawn(keyboards: &[KeyboardFile], can_draw: impl Fn(char) -> bool) -> Result<BTreeSet<char>, String> {
    let mut all = BTreeSet::new();
    for keyboard in keyboards {
        let chars = keyboard.chars();
        let is_missing = |character: &&char| u16::try_from(u32::from(**character)).is_err() || !can_draw(**character);
        if let Some(missing) = chars.iter().find(is_missing) {
            let file = keyboard.file();
            return Err(format!("{file}: no font of the app draws `{missing}` (U+{:04X})", u32::from(*missing)));
        }
        all.extend(chars);
    }
    Ok(all)
}
