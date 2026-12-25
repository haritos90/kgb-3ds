//! The text editor: the file above, its keys below.

mod keys;

use super::List;
use crate::lang::KeyboardId;

pub use keys::{Capital, ENGLISH, HeldLetter, KeyRow, LETTERS, Letters, ROW_KEYS};

/// A row of the file, as wide as the page.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EditorRow {
    /// The line's number on its first row only.
    pub number: Option<usize>,
    pub text: String,
    /// Part of the line the caret is on.
    pub is_current: bool,
    /// What Visual selects of this row.
    pub band: Option<Band>,
}

/// The selected bytes of a row's text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Band {
    pub start: usize,
    pub end: usize,
    /// The line end after the row is selected too.
    pub takes_line_end: bool,
}

/// Where the caret stands among the rows shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Caret {
    /// Index into the rows shown.
    pub row: usize,
    /// A byte of that row's text, on a character's start.
    pub at: usize,
}

/// The file being edited, on the top screen.
#[derive(Clone, PartialEq, Debug)]
pub struct EditorPage {
    /// The path up to the name, drawn dimmer.
    pub folders: String,
    pub name: String,
    pub is_unsaved: bool,
    /// The caret's line and column, from one.
    pub line: usize,
    pub column: usize,
    pub rows: List<EditorRow>,
    /// None while the Circle Pad has scrolled it away.
    pub caret: Option<Caret>,
    /// What the vim mode shows; none with the standard keys.
    pub vim: Option<VimPage>,
}

/// What the vim mode adds to the page.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VimPage {
    pub mode: VimMode,
    /// Keys typed toward a command, such as `2d` or `ci`.
    pub pending: String,
    /// The search or ex line being typed, its lead first.
    pub line: Option<String>,
    pub note: Option<VimNote>,
}

/// A page of keys; L and R step through them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyPage {
    Letters,
    Digits,
    Marks,
    /// Keys that move the caret.
    Move,
}

impl KeyPage {
    pub const ALL: [KeyPage; 4] = [KeyPage::Letters, KeyPage::Digits, KeyPage::Marks, KeyPage::Move];

    /// `by` pages on, round the ends.
    pub fn step(self, by: i32) -> KeyPage {
        let at = KeyPage::ALL.iter().position(|page| *page == self).unwrap_or_default() as i32;
        KeyPage::ALL[(at + by).rem_euclid(KeyPage::ALL.len() as i32) as usize]
    }
}

/// How letters are typed: as shown, once capital, or all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shift {
    Off,
    Once,
    Locked,
}

impl Shift {
    /// Off, once, locked, then off again.
    pub fn next(self) -> Shift {
        match self {
            Shift::Off => Shift::Once,
            Shift::Once => Shift::Locked,
            Shift::Locked => Shift::Off,
        }
    }

    pub fn is_up(self) -> bool {
        self != Shift::Off
    }
}

/// Where a move key takes the caret.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaretMove {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    PageUp,
    PageDown,
    FileStart,
    FileEnd,
}

/// The vim mode's modes; the strip names the current one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VimMode {
    Normal,
    Insert,
    /// Selecting by character.
    Visual,
    /// Selecting whole lines.
    VisualLine,
    /// Typing writes over the letters.
    Replace,
}

/// What the keyboard's keys do in the vim mode.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VimBoard {
    /// Normal and Visual: keys are commands, letters always English.
    Commands,
    Insert,
    /// The `/` or `?` line takes the keys.
    Search,
    /// The `:` line takes the keys, in English letters.
    Ex,
}

/// What the vim mode says on the key line.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VimNote {
    /// A search found nothing.
    NotFound,
    /// The ex line held a command the mode lacks.
    UnknownCommand,
}

/// What a key does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyAction {
    /// Types the character, a letter as the shift says.
    Char(char),
    Shift,
    Space,
    /// Deletes the character before the caret.
    Backspace,
    /// Starts a new line in the file's own line ends.
    Enter,
    Tab,
    Page(KeyPage),
    Move(CaretMove),
    /// Deletes from the caret to the line's end.
    DeleteToEnd,
    /// Takes back the last edit.
    Undo,
    /// Does again what Undo took back.
    Redo,
    /// Empties the one line being typed.
    Clear,
    /// Goes on in the console's own keyboard.
    System,
}

/// A key and the room it takes in its row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyDef {
    pub action: KeyAction,
    /// Parts of the row it is wide.
    pub span: u8,
    /// Blank parts before it.
    pub skip: u8,
}

/// What a tap reaches on the keyboard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Spot {
    /// One of the file's own words, by place.
    Word(usize),
    /// A key on the strip, before the words.
    Strip(usize),
    /// The cross that empties the one line.
    Clear,
    /// A key: its row, the page tabs last, and place.
    Key { row: usize, index: usize },
}

/// What B does, as the strip's left key says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Back {
    /// Closes, asking first if something is unsaved.
    Close,
    /// The vim mode's Escape.
    Escape,
}

/// The one line being typed, shown on the strip.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LineField {
    pub text: String,
    /// A byte of `text`, on a character's start.
    pub caret: usize,
    /// What to type, shown while `text` is empty.
    pub hint: &'static str,
    /// Typing never takes `text` past this many characters.
    pub most: usize,
}

/// The keyboard on the touch screen.
#[derive(Clone, PartialEq, Debug)]
pub struct Keyboard {
    /// The one line the keys type; none for a file.
    pub line: Option<LineField>,
    pub page: KeyPage,
    pub shift: Shift,
    /// Words of the file that fit the caret, likeliest first.
    pub words: Vec<String>,
    /// A key a finger holds, lit until it lifts.
    pub pressed: Option<Spot>,
    /// Something is unsaved, so Save answers; a line's Done.
    pub can_save: bool,
    /// Undo and Redo have a step to take.
    pub can_undo: bool,
    pub can_redo: bool,
    /// What keys do in vim; none for standard keys.
    pub vim: Option<VimBoard>,
    /// What B does; standard keys always close.
    pub back: Back,
    /// The ticked keyboards, English first.
    pub keyboards: Vec<&'static Letters>,
    /// Which of `keyboards` types where letters are not commands.
    pub chosen: usize,
    /// A held letter, its offers on the strip.
    pub held: Option<char>,
}

/// Normal and Visual's strip: commands otherwise a page away.
const COMMAND_STRIP: [KeyAction; 6] = [
    KeyAction::Char('0'),
    KeyAction::Char('^'),
    KeyAction::Char('$'),
    KeyAction::Char('{'),
    KeyAction::Char('}'),
    KeyAction::Char('?'),
];

impl Default for Keyboard {
    /// Letters, nothing unsaved.
    fn default() -> Keyboard {
        Keyboard {
            line: None,
            page: KeyPage::Letters,
            shift: Shift::Off,
            words: Vec::new(),
            pressed: None,
            can_save: false,
            can_undo: false,
            can_redo: false,
            vim: None,
            back: Back::Close,
            keyboards: vec![ENGLISH],
            chosen: 0,
            held: None,
        }
    }
}

impl Keyboard {
    /// The page's rows, then the page tabs.
    pub fn rows(&self) -> [KeyRow; ROW_KEYS] {
        keys::rows(self.page, self.letters(), self.line.is_some())
    }

    /// Normal or Visual: keys give commands, in English letters.
    pub fn is_command_mode(&self) -> bool {
        self.vim == Some(VimBoard::Commands)
    }

    /// Commands and the `:` line take English letters only.
    fn is_english_only(&self) -> bool {
        self.is_command_mode() || self.vim == Some(VimBoard::Ex)
    }

    /// The keyboard the letters page shows.
    pub fn letters(&self) -> &'static Letters {
        let chosen = self.keyboards.get(self.chosen).copied();
        if self.is_english_only() { ENGLISH } else { chosen.unwrap_or(ENGLISH) }
    }

    /// Ticks the keyboards of `ids`; English always stays, first.
    pub fn tick(&mut self, ids: &[KeyboardId]) {
        let current = self.letters();
        let others = ids.iter().filter(|id| **id != KeyboardId::ENGLISH).map(|id| Letters::of(*id));
        self.keyboards = std::iter::once(ENGLISH).chain(others).collect();
        self.chosen = self.keyboards.iter().position(|each| *each == current).unwrap_or_default();
    }

    /// START or the open letters key would change keyboards.
    pub fn can_switch(&self) -> bool {
        self.keyboards.len() > 1 && !self.is_english_only()
    }

    /// Steps to the next ticked keyboard; false where none can.
    pub fn next_keyboard(&mut self) -> bool {
        if !self.can_switch() {
            return false;
        }
        self.chosen = (self.chosen + 1) % self.keyboards.len();
        self.held = None;
        if !self.letters().has_case {
            self.shift = Shift::Off;
        }
        true
    }

    /// The letter `spot` types, when holding it offers others.
    fn offering(&self, spot: Spot) -> Option<char> {
        let Some(KeyAction::Char(letter)) = self.def(spot).map(|def| def.action) else { return None };
        (!self.letters().offered(letter).is_empty()).then_some(letter)
    }

    /// Whether holding `spot` puts offers on the strip.
    pub fn can_hold(&self, spot: Spot) -> bool {
        self.held.is_none() && self.offering(spot).is_some()
    }

    /// Whether `spot` types again while a finger stays on it.
    pub fn repeats(&self, spot: Spot) -> bool {
        use CaretMove::{Down, Left, Right, Up};
        let action = self.def(spot).map(|def| def.action);
        matches!(action, Some(KeyAction::Backspace | KeyAction::Space | KeyAction::Move(Left | Right | Up | Down)))
    }

    /// Holding `spot` puts its letter's offers on the strip.
    pub fn hold(&mut self, spot: Spot) -> bool {
        let Some(letter) = self.offering(spot) else { return false };
        self.held = Some(letter);
        true
    }

    /// Puts the strip back after a hold.
    pub fn drop_held(&mut self) {
        self.held = None;
    }

    /// `character` as the shift and the keyboard type it.
    pub fn typed(&self, character: char) -> char {
        if self.shift.is_up() { self.letters().capital(character) } else { character }
    }

    /// Keys on the strip before the words.
    pub fn strip_keys(&self) -> &'static [KeyAction] {
        if let Some(letter) = self.held {
            return self.letters().offered(letter);
        }
        // B's own key is Esc, so typing needs none here.
        if self.is_command_mode() { &COMMAND_STRIP } else { &[] }
    }

    /// The file's words on the strip, when typing the file.
    pub fn strip_words(&self) -> &[String] {
        let is_typing = matches!(self.vim, None | Some(VimBoard::Insert));
        if is_typing && self.held.is_none() { &self.words } else { &[] }
    }

    /// The one line, unless a held letter's offers cover it.
    pub fn strip_line(&self) -> Option<&LineField> {
        self.line.as_ref().filter(|_| self.held.is_none())
    }

    /// The strip's keys, its line's cross, then its words.
    fn strip_spots(&self) -> Vec<Spot> {
        let keys = (0..self.strip_keys().len()).map(Spot::Strip);
        let clear = self.strip_line().map(|_| Spot::Clear);
        keys.chain(clear).chain((0..self.strip_words().len()).map(Spot::Word)).collect()
    }

    /// What `spot` stands for; none past the end.
    pub fn def(&self, spot: Spot) -> Option<KeyDef> {
        match spot {
            Spot::Word(_) | Spot::Strip(_) | Spot::Clear => None,
            Spot::Key { row, index } => self.rows().get(row)?.keys.get(index).copied(),
        }
    }

    /// Every spot, strip first, in the order taps number them.
    pub fn spots(&self) -> Vec<Spot> {
        let rows = self.rows();
        let keys = rows.iter().enumerate().flat_map(|(row, keys)| (0..keys.keys.len()).map(move |index| (row, index)));
        let mut spots = self.strip_spots();
        spots.extend(keys.map(|(row, index)| Spot::Key { row, index }));
        spots
    }

    /// Off, once, locked, then off again; offers go.
    pub fn step_shift(&mut self) {
        self.held = None;
        self.shift = self.shift.next();
    }

    /// Presses `spot`; pages, keyboards and the shift change here.
    pub fn press(&mut self, spot: Spot) -> Option<KeyAction> {
        let action = match spot {
            Spot::Strip(i) => self.strip_keys().get(i).copied(),
            Spot::Clear => Some(KeyAction::Clear),
            _ => self.def(spot).map(|def| def.action),
        };
        // Past a hold, only an offered letter types.
        if self.held.take().is_some() && !matches!(spot, Spot::Strip(_)) {
            return None;
        }
        match action? {
            KeyAction::Shift => self.step_shift(),
            KeyAction::Page(KeyPage::Letters) if self.page == KeyPage::Letters => {
                self.next_keyboard();
            }
            KeyAction::Page(page) => self.page = page,
            KeyAction::Char(character) => {
                let typed = self.typed(character);
                if self.shift == Shift::Once && typed != character {
                    self.shift = Shift::Off;
                }
                return Some(KeyAction::Char(typed));
            }
            other => return Some(other),
        }
        None
    }
}

#[cfg(test)]
mod tests;
