//! The settings file: written beside itself, then renamed.

use std::io;

use crate::platform::Fs;
use crate::storage::SETTINGS_FILE;
use crate::time::Formats;
use crate::{card, card::Wrap, card::read_capped};

use super::{Pin, RetiredPins, Settings, registry};

/// Far more than a settings file holds.
const MAX_SETTINGS_BYTES: u64 = 0x1_0000;

/// What reading the settings file found.
#[derive(Debug)]
pub enum Found {
    File,
    /// A spare from a cut save; saving again clears it.
    Spare,
    /// Neither file: the first start.
    Nothing,
    /// The file is left as found until a setting changes.
    Unreadable(io::Error),
}

/// The settings as stored, and how they were found.
pub struct Stored {
    pub settings: Settings,
    pub found: Found,
    /// A hand-set PIN under PIN on: retired, and apps told.
    pub set_pin: Option<Pin>,
    /// NAND PINs that programs may still send.
    pub retired_nand_pins: RetiredPins,
}

impl Settings {
    /// The settings file, or the spare a cut save left.
    #[optimize(size)]
    pub fn load(fs: &dyn Fs, console: Formats) -> Stored {
        let read = |path: &str| read_capped(fs, path, MAX_SETTINGS_BYTES);
        let parsed = |bytes: &[u8], found| {
            let text = String::from_utf8_lossy(bytes);
            let settings = Settings::parse(&text, console);
            let set_pin = registry::set_pin(&text).filter(|_| settings.is_pin_enabled);
            Stored { settings, found, set_pin, retired_nand_pins: registry::retired_nand_pins(&text) }
        };
        let defaults = |found| {
            let settings = Settings::defaults(console);
            Stored { settings, found, set_pin: None, retired_nand_pins: RetiredPins::default() }
        };
        let parts = card::part_paths(SETTINGS_FILE);
        let spare = parts.iter().find(|part| card::metadata(fs, part).is_ok_and(|entry| entry.is_some()));
        match read(SETTINGS_FILE) {
            Ok(bytes) => parsed(&bytes, if spare.is_some() { Found::Spare } else { Found::File }),
            Err(error) if error.kind() != io::ErrorKind::NotFound => defaults(Found::Unreadable(error)),
            Err(_) => match spare.map(|spare| read(spare)) {
                None => defaults(Found::Nothing),
                Some(Ok(bytes)) => parsed(&bytes, Found::Spare),
                Some(Err(error)) => defaults(Found::Unreadable(error)),
            },
        }
    }

    /// Saves the settings whole; `console`'s formats stay unset.
    pub fn save(&self, fs: &dyn Fs, console: Formats) -> io::Result<()> {
        self.save_beside(RetiredPins::default(), fs, console)
    }

    /// The same, with the `retired` NAND PINs.
    #[optimize(size)]
    pub fn save_beside(&self, retired: RetiredPins, fs: &dyn Fs, console: Formats) -> io::Result<()> {
        let text = self.serialize(console) + &registry::retired_line(retired);
        card::write_whole(fs, SETTINGS_FILE, text.as_bytes())?;
        // An earlier build's spare is read only once.
        card::discard(fs, &Wrap::OldPart.around(SETTINGS_FILE));
        Ok(())
    }
}
