//! The theme table: each role's value in every theme.

#![expect(clippy::panic, reason = "invalid theme table stops the build or test")]

use crate::tsv;

/// The columns before the themes.
pub const LAYOUT: [&str; 2] = ["role", "on"];
/// What a row's values are drawn on.
pub const SCREEN: &str = "screen";
pub const PAGE: &str = "page";
/// Pictures are decoded once, for every theme.
pub const PICTURE: &str = "picture";
const SURFACES: [&str; 3] = [SCREEN, PAGE, PICTURE];
/// A colour is `#RRGGBB`, or `#RRGGBBAA` with its alpha.
const COLOUR_MARK: char = '#';
const RGB_DIGITS: usize = 6;
const RGBA_DIGITS: usize = 8;
const ALPHA_BITS: u32 = 8;

/// What one cell holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Value {
    /// 0xRRGGBB, and its alpha when given.
    Colour { rgb: u32, alpha: Option<u8> },
    /// A share of 255.
    Share(u8),
}

/// One role on one surface, valued in every theme.
pub struct Row {
    /// The file and line, for errors.
    pub at: String,
    pub role: String,
    pub on: String,
    /// By theme, in the header's order.
    pub values: Vec<Value>,
}

/// Theme keys, the default first, and the rows.
pub struct Themes {
    pub keys: Vec<String>,
    pub rows: Vec<Row>,
}

pub fn read(file: &str) -> Themes {
    let (columns, rows) = tsv::read(file);
    let is_layout = columns.len() > LAYOUT.len() && columns.iter().zip(LAYOUT).all(|(column, name)| column == name);
    assert!(is_layout, "{file}: the header is {LAYOUT:?}, then a key per theme");
    let keys = columns[LAYOUT.len()..].to_vec();
    let is_new = |(i, key): (usize, &String)| !keys[..i].contains(key);
    assert!(keys.iter().all(|key| tsv::is_key(key)), "{file}: a theme key is not lower-case words");
    assert!(keys.iter().enumerate().all(is_new), "{file}: a theme key is used twice");
    let rows: Vec<Row> = rows.into_iter().map(Row::of).collect();
    let is_twin = |(i, row): (usize, &Row)| rows[..i].iter().any(|seen| (&seen.role, &seen.on) == (&row.role, &row.on));
    let twin = rows.iter().enumerate().find(|pair| is_twin(*pair));
    assert!(twin.is_none(), "{}: a role is valued twice on its surface", twin.map_or("", |(_, row)| &row.at));
    Themes { keys, rows }
}

impl Row {
    fn of(row: tsv::Row) -> Row {
        let tsv::Row { at, mut cells } = row;
        let texts = cells.split_off(LAYOUT.len());
        let [role, on] = <[String; LAYOUT.len()]>::try_from(cells).unwrap();
        assert!(tsv::is_key(&role), "{at}: role `{role}` is not lower-case words joined by underscores");
        assert!(SURFACES.contains(&on.as_str()), "{at}: `{on}` is not one of {SURFACES:?}");
        let values: Vec<Value> = texts.iter().map(|cell| value(&at, cell)).collect();
        let is_share = |value: &Value| matches!(value, Value::Share(_));
        assert!(
            values.iter().all(|value| is_share(value) == is_share(&values[0])),
            "{at}: `{role}` mixes kinds of value"
        );
        Row { at, role, on, values }
    }
}

impl Themes {
    /// The rows drawn on `surface`.
    pub fn on<'a>(&'a self, surface: &'a str) -> impl Iterator<Item = &'a Row> + 'a {
        self.rows.iter().filter(move |row| row.on == surface)
    }
}

fn value(at: &str, cell: &str) -> Value {
    let Some(hex) = cell.strip_prefix(COLOUR_MARK) else {
        let share = cell.parse().unwrap_or_else(|_| panic!("{at}: `{cell}` is neither a colour nor a share of 255"));
        return Value::Share(share);
    };
    let is_hex =
        matches!(hex.len(), RGB_DIGITS | RGBA_DIGITS) && hex.chars().all(|character| character.is_ascii_hexdigit());
    assert!(is_hex, "{at}: `{cell}` is not #RRGGBB or #RRGGBBAA");
    let digits = u32::from_str_radix(hex, 16).unwrap();
    if hex.len() == RGB_DIGITS {
        Value::Colour { rgb: digits, alpha: None }
    } else {
        Value::Colour { rgb: digits >> ALPHA_BITS, alpha: Some(digits as u8) }
    }
}
