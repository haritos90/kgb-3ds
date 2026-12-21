//! The label table: its languages, rows, checks and code.

#![expect(clippy::panic, reason = "invalid table stops the build or test")]

use std::fmt::Write;

use crate::tsv;

#[path = "reference.rs"]
mod reference;

/// Faces a label may use; `ui` has their sizes.
pub const FACES: [&str; 8] = ["SMALL", "LABEL", "BODY", "BOLD", "TITLE", "BIG", "FINE", "TINY"];
/// The columns before the languages.
pub const LAYOUT: [&str; 4] = ["key", "face", "px", "letters"];
/// The row that holds each language's own name.
pub const NAME_ROW: &str = "language_name";
/// The row that names each language's plural rule.
pub const PLURAL_ROW: &str = "language_plural";
/// Plural rules by name, with how many forms each takes.
pub const PLURALS: [(&str, usize); 3] = [("other", 1), ("one_other", 2), ("one_few_many", 3)];
/// Parts a counted text's forms; one form per plural category.
pub const FORM_MARK: char = '|';
/// The layout cell of a row that is not drawn.
const UNDRAWN: &str = "-";
/// Rows that read as sentences: log lines, errors, fixes.
const SENTENCE_ROWS: [&str; 3] = ["log_", "error_", "fix_"];

/// One label: where it is drawn and its texts.
pub struct Row {
    /// The file and line, for errors.
    pub at: String,
    pub key: String,
    pub face: String,
    pub px: u32,
    /// About how many letters fit `px`.
    pub letters: u32,
    /// By language, in the header's order.
    pub texts: Vec<String>,
}

/// Languages by code, the first being the fallback; the rows.
pub struct Table {
    pub file: String,
    pub codes: Vec<String>,
    /// How many of `codes` a setting offers; tests add more.
    pub offered: usize,
    /// Each language's plural rule, when the table names them.
    pub plurals: Option<Vec<String>>,
    /// Names of other rows are filled.
    pub rows: Vec<Row>,
    /// What is wrong with the rows' names of other rows.
    references: Vec<String>,
}

/// How the screens draw a face; tests pass the fonts.
pub trait Drawing {
    fn width(&self, face: &str, text: &str) -> i32;
    fn has_glyph(&self, face: &str, character: char) -> bool;
}

/// The table in `file`.
pub fn read(file: &str) -> Table {
    let (columns, rows) = tsv::read(file);
    of(file, &columns, rows)
}

/// The table in `text`, named `file` in errors.
pub fn parse(file: &str, text: &str) -> Table {
    let (columns, rows) = tsv::parse(file, text);
    of(file, &columns, rows)
}

fn of(file: &str, columns: &[String], mut rows: Vec<tsv::Row>) -> Table {
    let is_layout = columns.len() > LAYOUT.len() && columns.iter().zip(LAYOUT).all(|(column, name)| column == name);
    assert!(is_layout, "{file}: the header is {LAYOUT:?}, then a code per language");
    let codes = columns[LAYOUT.len()..].to_vec();
    let is_new = |(i, code): (usize, &String)| !codes[..i].contains(code);
    assert!(codes.iter().all(|code| tsv::is_key(code)), "{file}: a language code is not lower-case words");
    assert!(codes.iter().enumerate().all(is_new), "{file}: a language code is used twice");
    tsv::check_keys(&rows);
    let plurals = rows.iter().position(|row| row.cells[0] == PLURAL_ROW).map(|at| {
        let tsv::Row { at, mut cells } = rows.remove(at);
        let texts = cells.split_off(LAYOUT.len());
        assert!(cells[1..].iter().all(|cell| cell == UNDRAWN), "{at}: `{PLURAL_ROW}` is not drawn, its layout is -");
        texts
    });
    let offered = codes.len();
    let mut rows: Vec<Row> = rows.into_iter().map(Row::of).collect();
    let references = reference::fill(&mut rows, &codes);
    Table { file: file.into(), codes, offered, plurals, rows, references }
}

impl Row {
    fn of(row: tsv::Row) -> Row {
        let tsv::Row { at, mut cells } = row;
        let texts = cells.split_off(LAYOUT.len());
        let [key, face, px, letters] = <[String; LAYOUT.len()]>::try_from(cells).unwrap();
        assert!(FACES.contains(&face.as_str()), "{at}: unknown face `{face}`");
        let number = |name: &str, cell: &str| {
            cell.parse::<u32>().unwrap_or_else(|_| panic!("{at}: {name} `{cell}` is not a number"))
        };
        Row { px: number("px", &px), letters: number("letters", &letters), at, key, face, texts }
    }

    /// The default language's text.
    fn first(&self) -> &str {
        &self.texts[0]
    }

    /// The names of its gaps, in the default text's order.
    pub fn names(&self) -> Vec<&str> {
        forms(self.first()).next().map_or_else(Vec::new, names)
    }

    /// Whether the text has a form per plural category.
    fn is_counted(&self) -> bool {
        self.first().contains(FORM_MARK)
    }
}

/// A counted text's forms; a plain text is one form.
pub fn forms(text: &str) -> impl Iterator<Item = &str> {
    text.split(FORM_MARK)
}

/// How many forms the rule `name` takes, if known.
fn forms_of(name: &str) -> Option<usize> {
    PLURALS.iter().find(|(rule, _)| *rule == name).map(|(_, forms)| *forms)
}

impl Table {
    /// Faults that would make the written code wrong.
    pub fn problems(&self) -> Vec<String> {
        let mut found = self.references.clone();
        found.extend(self.rows.iter().flat_map(|row| self.row_problems(row)));
        match self.rows.iter().find(|row| row.key == NAME_ROW) {
            None => found.push(format!("{}: no `{NAME_ROW}` row", self.file)),
            Some(row) => found.extend(self.empty(row).map(|code| format!("{}: `{code}` has no own name", row.at))),
        }
        let unknown = |(code, rule): (&String, &String)| {
            forms_of(rule).is_none().then(|| format!("{}: `{code}` has no plural rule `{rule}`", self.file))
        };
        match &self.plurals {
            None => found.push(format!("{}: no `{PLURAL_ROW}` row", self.file)),
            Some(rules) => found.extend(self.codes.iter().zip(rules).filter_map(unknown)),
        }
        found
    }

    fn row_problems(&self, row: &Row) -> Vec<String> {
        if row.first().is_empty() {
            return vec![format!("{}: `{}` has no `{}` text", row.at, row.key, self.codes[0])];
        }
        let is_sentence = SENTENCE_ROWS.iter().any(|start| row.key.starts_with(start));
        if is_sentence && !without_gaps(row.first()).chars().any(char::is_alphabetic) {
            return vec![format!("{}: `{}` holds only gaps; its words belong in the row", row.at, row.key)];
        }
        let names = row.names();
        let gapped = forms(row.first()).next().and_then(|form| places(form, &names)).map_or(0, |places| places.len());
        let fault = |(code, text): (&str, &str)| {
            let count = forms(text).count();
            match self.forms_in(row, code) {
                Some(wanted) if count != wanted => {
                    Some(format!("`{}` has {count} forms in `{code}`, its plural rule takes {wanted}", row.key))
                }
                _ => forms(text)
                    .any(|form| !has_gaps(form, &names, gapped))
                    .then(|| format!("`{}` has other gaps in `{code}`", row.key)),
            }
        };
        self.translations(row).filter_map(fault).map(|fault| format!("{}: {fault}", row.at)).collect()
    }

    /// How many forms `row` takes in `code`, if known.
    fn forms_in(&self, row: &Row, code: &str) -> Option<usize> {
        if !row.is_counted() {
            return Some(1);
        }
        let at = self.codes.iter().position(|known| known == code)?;
        forms_of(self.plurals.as_ref()?.get(at)?)
    }

    /// Rows a language leaves empty where the first has text.
    pub fn untranslated(&self) -> Vec<String> {
        let rows = self.rows.iter().filter(|row| !row.first().is_empty());
        let missing = |row: &Row| -> Vec<String> {
            self.empty(row).map(|code| format!("{}: `{}` has no `{code}` text", row.at, row.key)).collect()
        };
        rows.flat_map(missing).collect()
    }

    /// Texts too wide for their room or lacking a glyph.
    pub fn drawing_problems(&self, drawing: &dyn Drawing) -> Vec<String> {
        let drawn = |row: &Row| -> Vec<String> {
            let texts = self.translations(row).flat_map(|(code, text)| forms(text).map(move |form| (code, form)));
            texts.flat_map(|(code, form)| drawn(drawing, row, code, form)).collect()
        };
        self.rows.iter().flat_map(drawn).collect()
    }

    /// Codes of the languages that leave `row` empty.
    fn empty<'a>(&'a self, row: &'a Row) -> impl Iterator<Item = &'a str> {
        self.codes.iter().zip(&row.texts).filter(|(_, text)| text.is_empty()).map(|(code, _)| code.as_str())
    }

    /// Each language's code and text of `row`, if any.
    fn translations<'a>(&'a self, row: &'a Row) -> impl Iterator<Item = (&'a str, &'a str)> {
        let texts = self.codes.iter().map(String::as_str).zip(row.texts.iter().map(String::as_str));
        texts.filter(|(_, text)| !text.is_empty())
    }
}

/// Each gap's inside; none if a brace stays open.
fn insides(text: &str) -> Option<Vec<&str>> {
    let mut insides = Vec::new();
    let mut rest = text;
    while let Some((_, after)) = rest.split_once('{') {
        let (inside, tail) = after.split_once('}')?;
        insides.push(inside);
        rest = tail;
    }
    Some(insides)
}

/// A text's gap names, such as `path`, in order.
pub fn names(text: &str) -> Vec<&str> {
    insides(text).unwrap_or_default().into_iter().filter(|inside| tsv::is_key(inside)).collect()
}

/// Which value each gap takes; a name's is its place.
pub fn places(text: &str, names: &[&str]) -> Option<Vec<usize>> {
    let insides = insides(text)?;
    let numbered = insides.iter().filter(|inside| !inside.is_empty()).count();
    // Gaps are all named, all in turn or all numbered.
    if names.is_empty() && numbered != 0 && numbered != insides.len() {
        return None;
    }
    let place = |(at, inside): (usize, &str)| match inside {
        _ if !names.is_empty() => names.iter().position(|name| *name == inside),
        "" => Some(at),
        number => number.parse::<usize>().ok()?.checked_sub(1),
    };
    insides.into_iter().enumerate().map(place).collect()
}

/// `text` with each named gap numbered by its place.
pub fn numbered(text: &str, names: &[&str]) -> String {
    if names.is_empty() {
        return text.into();
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        let (inside, tail) = after.split_once('}').unwrap_or((after, ""));
        let place = names.iter().position(|name| *name == inside).map_or(0, |at| at + 1);
        write!(out, "{before}{{{place}}}").unwrap();
        rest = tail;
    }
    out.push_str(rest);
    out
}

/// `text` as drawn with every value empty.
pub fn without_gaps(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        rest = after.split_once('}').map_or("", |(_, tail)| tail);
    }
    out.push_str(rest);
    out
}

/// What is wrong with one form of a row.
fn drawn(drawing: &dyn Drawing, row: &Row, code: &str, form: &str) -> Vec<String> {
    let bare = without_gaps(form);
    let width = drawing.width(&row.face, &bare);
    let lacking: String = bare.chars().filter(|character| !drawing.has_glyph(&row.face, *character)).collect();
    let wide = (width > row.px as i32).then(|| format!("`{}` needs {width} px of {} in `{code}`", row.key, row.px));
    let unknown = (!lacking.is_empty()).then(|| format!("`{}` in `{code}` needs {lacking} in {}", row.key, row.face));
    wide.into_iter().chain(unknown).map(|problem| format!("{}: {problem}", row.at)).collect()
}

/// Whether `text` takes each of `count` values once.
fn has_gaps(text: &str, names: &[&str], count: usize) -> bool {
    places(text, names).is_some_and(|mut places| {
        places.sort_unstable();
        places.into_iter().eq(0..count)
    })
}

/// The code alike for every table: faces and plural rules.
pub fn shared() -> String {
    let mut code = String::new();
    tsv::write_enum(&mut code, "pub", "FaceName", &FACES.map(face_name));
    tsv::write_enum(&mut code, "pub", "Plural", &PLURALS.map(|(rule, _)| tsv::camel(rule)));
    code
}

fn face_name(face: &str) -> String {
    tsv::camel(&face.to_lowercase())
}

impl Table {
    /// `Label`, `Language` and the tables their methods read.
    pub fn code(&self) -> String {
        let mut code = String::new();
        let camel = |names: &mut dyn Iterator<Item = &String>| names.map(|name| tsv::camel(name)).collect::<Vec<_>>();
        let labels = camel(&mut self.rows.iter().map(|row| &row.key));
        writeln!(code, "#[derive(Clone, Copy, PartialEq, Eq, Debug)]\npub enum Label {{").unwrap();
        labels.iter().for_each(|variant| writeln!(code, "    {variant},").unwrap());
        writeln!(code, "}}\n\nstatic ALL_LABELS: [Label; {}] = [", labels.len()).unwrap();
        labels.iter().for_each(|variant| writeln!(code, "    Label::{variant},").unwrap());
        code.push_str("];\n\nimpl Label {\n    pub const ALL: &[Label] = &ALL_LABELS;\n}\n\n");
        tsv::write_enum_listing(&mut code, "pub", "Language", &camel(&mut self.codes.iter()), self.offered);
        let cells = |cell: &dyn Fn(&Row) -> String| self.rows.iter().map(cell).collect::<Vec<_>>();
        tsv::write_array(&mut code, "LABEL_KEYS", "&str", &cells(&|row| format!("{:?}", row.key)));
        let faces = cells(&|row| format!("FaceName::{}", face_name(&row.face)));
        tsv::write_array(&mut code, "FACE_OF", "FaceName", &faces);
        tsv::write_array(&mut code, "PX", "u32", &cells(&|row| row.px.to_string()));
        tsv::write_array(&mut code, "LETTERS", "u32", &cells(&|row| row.letters.to_string()));
        writeln!(code, "pub(crate) const FORM_MARK: char = {FORM_MARK:?};").unwrap();
        let quoted: Vec<String> = self.codes.iter().map(|code| format!("{code:?}")).collect();
        tsv::write_array(&mut code, "CODES", "&str", &quoted);
        let rules = self.plurals.iter().flatten().map(|rule| format!("Plural::{}", tsv::camel(rule)));
        tsv::write_array(&mut code, "PLURALS", "Plural", &rules.collect::<Vec<_>>());
        let columns: Vec<String> = (0..self.codes.len()).map(|i| format!("TEXTS_{i}")).collect();
        for (i, column) in columns.iter().enumerate() {
            let text = |row: &Row| format!("{:?}", numbered(&row.texts[i], &row.names()));
            tsv::write_array(&mut code, column, "&str", &cells(&text));
        }
        let texts: Vec<String> = columns.iter().map(|column| format!("&{column}")).collect();
        tsv::write_array(&mut code, "TEXTS", &format!("&[&str; {}]", self.rows.len()), &texts);
        code
    }
}
