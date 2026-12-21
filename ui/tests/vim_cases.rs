//! The vim mode against what vim itself did.

use ui::edit::{Document, Layout, Vim, VimKey};
use ui::model::{CaretMove, VimMode, VimNote};

const CASES: &str = include_str!("vim_cases.tsv");
const MOST_BYTES: usize = 1 << 16;
/// Keys come further apart than `jj` waits.
const KEY_GAP_MS: u64 = 10_000;

/// One row per line, so rows and vim's lines agree.
struct Unwrapped;

impl Layout for Unwrapped {
    fn shown(&self) -> usize {
        20
    }

    fn wrap(&self, line: &str, row: &mut dyn FnMut(usize, usize)) {
        row(0, line.len());
    }

    fn width(&self, text: &str) -> i32 {
        text.chars().count() as i32
    }
}

static UNWRAPPED: Unwrapped = Unwrapped;

/// Joined emoji in a line, as the table writes it.
const EMOJI: &str = "x 👩\u{200d}💻 code 👨\u{200d}👩\u{200d}👧 end\\n";

/// Cases KGB does otherwise on purpose, as text and keys.
const DIFFERENT: &[(&str, &str)] = &[
    // Vim keeps an empty last line no file holds.
    (r"alpha beta, gamma\n  delta(epsilon) zeta\n\nlast line here", "dd"),
    (r"alpha beta, gamma\n  delta(epsilon) zeta\n\nlast line here", "Vd"),
    // Vim adds a line end to an empty file's line.
    ("", "iX<Esc>"),
    ("", "oX<Esc>"),
    // An operator that changes nothing leaves no step to undo.
    (r"alpha beta, gamma\n  delta(epsilon) zeta\n\nlast line here\n", "xjxjx2u"),
    // Joined emoji are one letter here; vim overwrites each part.
    (EMOJI, "RX<Esc>"),
    (EMOJI, "RXYZ<Esc>"),
    (EMOJI, "R👩\u{200d}💻<Esc>"),
    (EMOJI, "rX"),
];

/// A table cell with its escapes read back.
fn unescape(cell: &str) -> String {
    let mut out = String::with_capacity(cell.len());
    let mut chars = cell.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        out.push(match chars.next() {
            Some('n') => '\n',
            Some('r') => '\r',
            Some('t') => '\t',
            other => other.unwrap_or('\\'),
        });
    }
    out
}

/// Keys in vim's notation; vim's Ctrl-R redo is `U`.
fn keys(notation: &str) -> Vec<VimKey> {
    let named = [
        ("<Esc>", VimKey::Escape),
        ("<CR>", VimKey::NewLine),
        ("<BS>", VimKey::Backspace),
        ("<C-R>", VimKey::Char('U')),
        ("<Left>", VimKey::Move(CaretMove::Left)),
        ("<Right>", VimKey::Move(CaretMove::Right)),
        ("<Up>", VimKey::Move(CaretMove::Up)),
        ("<Down>", VimKey::Move(CaretMove::Down)),
        ("<Space>", VimKey::Char(' ')),
        ("<Tab>", VimKey::Char('\t')),
    ];
    let mut keys = Vec::new();
    let mut rest = notation;
    while let Some(character) = rest.chars().next() {
        if let Some((name, key)) = named.iter().find(|(name, _)| rest.starts_with(name)) {
            keys.push(*key);
            rest = &rest[name.len()..];
        } else {
            keys.push(VimKey::Char(character));
            rest = &rest[character.len_utf8()..];
        }
    }
    keys
}

fn mode_name(mode: VimMode) -> &'static str {
    match mode {
        VimMode::Normal => "normal",
        VimMode::Insert => "insert",
        VimMode::Visual => "visual",
        VimMode::VisualLine => "line",
        VimMode::Replace => "replace",
    }
}

/// The case's differences from vim, if any.
fn differences(cells: &[&str]) -> Option<String> {
    let [group, text, caret, notation, after, caret_after, register, kind, mode, start, note, ..] = cells else {
        return Some(format!("a short row: {cells:?}"));
    };
    let mut document = Document::new(unescape(text), MOST_BYTES, &UNWRAPPED);
    let Ok(from) = caret.parse() else { return Some(format!("a caret that is no number: {caret}")) };
    document.put_caret(from);
    let mut vim = Vim::new();
    for (i, key) in keys(notation).into_iter().enumerate() {
        vim.press(&mut document, key, i as u64 * KEY_GAP_MS);
    }
    let held = vim.register();
    let kept = held.text.replace("\r\n", "\n");
    let held_kind = if held.is_lines { "lines" } else { "chars" };
    let shown_start = vim.visual_start().map_or_else(String::new, |at| at.to_string());
    let found = (document.text(), document.caret().to_string(), mode_name(vim.mode()), shown_start.as_str());
    let wanted = (unescape(after), caret_after.to_string(), *mode, *start);
    let is_note_right = (vim.note() == Some(VimNote::NotFound)) == (*note == "not found");
    let is_register_right = register.is_empty() || (kept == unescape(register) && held_kind == *kind);
    if found.0 == wanted.0
        && found.1 == wanted.1
        && found.2 == wanted.2
        && found.3 == wanted.3
        && is_register_right
        && is_note_right
    {
        return None;
    }
    Some(format!(
        "{group} {text:?} at {caret}, {notation}\n  vim:  {:?} at {} {} {} reg {register:?} {kind} {note}\n  here: {:?} at {} {} {} reg {kept:?} {held_kind} {:?}",
        wanted.0,
        wanted.1,
        wanted.2,
        wanted.3,
        found.0,
        found.1,
        found.2,
        found.3,
        vim.note()
    ))
}

fn rows() -> Vec<Vec<&'static str>> {
    CASES
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(|line| line.split('\t').collect())
        .collect()
}

fn is_different(cells: &[&str]) -> bool {
    DIFFERENT.iter().any(|(text, keys)| cells.get(1) == Some(text) && cells.get(3) == Some(keys))
}

#[test]
fn every_case_ends_as_vim_left_it() {
    let rows = rows();
    let failures: Vec<String> =
        rows.iter().filter(|cells| !is_different(cells)).filter_map(|cells| differences(cells)).collect();
    assert!(
        failures.is_empty(),
        "{} of {} cases differ from vim:\n{}",
        failures.len(),
        rows.len(),
        failures.join("\n")
    );
}

#[test]
fn each_case_set_apart_is_in_the_table_and_still_differs() {
    let rows = rows();
    for (text, keys) in DIFFERENT {
        let cells = rows.iter().find(|cells| cells[1] == *text && cells[3] == *keys);
        let cells = cells.unwrap_or_else(|| panic!("{keys} on {text:?} is not in the table"));
        assert!(differences(cells).is_some(), "{keys} on {text:?} now does as vim does");
    }
}
