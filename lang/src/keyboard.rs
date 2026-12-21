//! The keyboards of `keyboards/`: their codes and names.

use super::generated::{KEYBOARD_CODES, KEYBOARD_NAMES, KeyboardId};

impl KeyboardId {
    /// Every build has it, and it cannot be unticked.
    pub const ENGLISH: KeyboardId = KeyboardId::ALL[0];

    /// The keyboard whose file is `code`.tsv.
    pub fn from_code(code: &str) -> Option<KeyboardId> {
        KeyboardId::ALL.into_iter().find(|keyboard| keyboard.code() == code)
    }

    /// Its file's name before `.tsv`; its word in the settings.
    pub fn code(self) -> &'static str {
        KEYBOARD_CODES[self as usize]
    }

    /// Its name in its own language, as Settings lists it.
    pub fn name(self) -> &'static str {
        KEYBOARD_NAMES[self as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_comes_first_and_each_code_finds_its_keyboard() {
        assert_eq!((KeyboardId::ENGLISH.code(), KeyboardId::ENGLISH.name()), ("en", "English"));
        for keyboard in KeyboardId::ALL {
            assert_eq!(KeyboardId::from_code(keyboard.code()), Some(keyboard));
        }
        assert_eq!(KeyboardId::from_code("EN"), None);
    }
}
