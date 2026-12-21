//! A keyboard file's rows as keys: one rule for all.

/// The keyboard's width on the touch screen.
pub const KEYBOARD_PX: i32 = 320;
/// The parts of a row that one letter key takes.
pub const LETTER_PARTS: u8 = 4;
/// Narrowest tap cell, mm: Old 5.0, New 5.5, XL 6.9.
pub const LEAST_KEY_PX: i32 = 26;
/// Rows of letters; the fourth row spreads its keys.
const LETTER_ROWS: usize = 3;
/// The row Shift starts, when letters have capitals.
const SHIFT_ROW: usize = 2;

/// What a laid-out key types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Char(char),
    Shift,
}

/// A key and the room it takes in its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaidKey {
    pub cap: Cap,
    /// Parts of the row it is wide.
    pub span: u8,
    /// Blank parts before it.
    pub skip: u8,
}

/// A row of keys and the parts its width holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaidRow {
    pub parts: u8,
    pub keys: Vec<LaidKey>,
}

/// A row holding more keys than fit, counted from one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooManyKeys {
    pub row: usize,
    pub keys: usize,
    pub has_shift: bool,
}

impl TooManyKeys {
    /// What the build says, after the file's name.
    pub fn message(self) -> String {
        let (row, keys, most) = (self.row, self.keys, most_keys());
        let shift = if self.has_shift { ", Shift included" } else { "" };
        format!("row {row} has {keys} keys{shift}, but only {most} fit at {LEAST_KEY_PX} px or wider")
    }
}

/// Where part `part` of `parts` falls across the keyboard.
pub fn part_x(part: u8, parts: u8) -> i32 {
    KEYBOARD_PX * i32::from(part) / i32::from(parts)
}

/// The most keys a row holds, none under the floor.
pub fn most_keys() -> usize {
    let cell = |i: u8, parts: u8| part_x((i + 1) * LETTER_PARTS, parts) - part_x(i * LETTER_PARTS, parts);
    let fits = |n: &u8| (0..*n).all(|i| cell(i, n * LETTER_PARTS) >= LEAST_KEY_PX);
    (1..=u8::MAX / LETTER_PARTS).take_while(fits).last().map_or(1, usize::from)
}

/// One unit a letter key, rows centred; row four spreads.
pub fn lay_out(rows: &[Vec<char>], has_case: bool) -> Result<Vec<LaidRow>, TooManyKeys> {
    let caps: Vec<Vec<Cap>> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let shift = (has_case && i == SHIFT_ROW).then_some(Cap::Shift);
            shift.into_iter().chain(row.iter().map(|key| Cap::Char(*key))).collect()
        })
        .collect();
    for (i, row) in caps.iter().enumerate() {
        if row.len() > most_keys() {
            let has_shift = row.first() == Some(&Cap::Shift);
            return Err(TooManyKeys { row: i + 1, keys: row.len(), has_shift });
        }
    }
    let widest = caps.iter().take(LETTER_ROWS).map(Vec::len).max().unwrap_or(1);
    let parts = widest as u8 * LETTER_PARTS;
    let laid = caps.iter().enumerate().map(|(i, row)| match i {
        _ if i >= LETTER_ROWS => spread(row),
        SHIFT_ROW if has_case => shift_row(row, parts),
        _ => centred(row, parts),
    });
    Ok(laid.collect())
}

fn key(cap: Cap, span: u8) -> LaidKey {
    LaidKey { cap, span, skip: 0 }
}

/// One unit a key, the spare room split either side.
fn centred(row: &[Cap], parts: u8) -> LaidRow {
    let spare = parts - row.len() as u8 * LETTER_PARTS;
    let mut keys: Vec<LaidKey> = row.iter().map(|cap| key(*cap, LETTER_PARTS)).collect();
    keys[0].skip = spare / 2;
    LaidRow { parts, keys }
}

/// Shift and the last key widened to fill the row.
fn shift_row(row: &[Cap], parts: u8) -> LaidRow {
    let spare = parts - row.len() as u8 * LETTER_PARTS;
    let mut keys: Vec<LaidKey> = row.iter().map(|cap| key(*cap, LETTER_PARTS)).collect();
    let last = keys.len() - 1;
    keys[0].span += spare / 2;
    keys[last].span += spare - spare / 2;
    LaidRow { parts, keys }
}

/// The row's own keys, evenly over the whole width.
fn spread(row: &[Cap]) -> LaidRow {
    LaidRow { parts: row.len() as u8, keys: row.iter().map(|cap| key(*cap, 1)).collect() }
}
