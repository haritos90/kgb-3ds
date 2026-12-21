//! The undo space: room kept for deleted and replaced files.

/// Whether the undo space is asked about and shown.
pub const UNDO_SPACE_OFFERED: bool = true;
const MEGABYTE_BYTES: u64 = 1 << 20;
/// A suggestion takes at most this share of free space.
const FREE_SHARE: u64 = 10;

/// Each size's word in the file, as `ALL` orders them.
const WORDS: [&str; 7] = ["off", "64", "128", "256", "512", "1024", "2048"];

/// Room kept for deleted and replaced files; none is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UndoSpace {
    /// No word kept here: settings stay small enough to copy.
    megabytes: u32,
}

impl UndoSpace {
    pub const OFF: UndoSpace = UndoSpace { megabytes: 0 };
    /// In the order of the setting's options.
    pub const ALL: [UndoSpace; 7] = [
        UndoSpace::OFF,
        UndoSpace { megabytes: 64 },
        UndoSpace::DEFAULT,
        UndoSpace { megabytes: 256 },
        UndoSpace { megabytes: 512 },
        UndoSpace { megabytes: 1024 },
        UndoSpace { megabytes: 2048 },
    ];
    const DEFAULT: UndoSpace = UndoSpace { megabytes: 128 };

    pub fn megabytes(self) -> u32 {
        self.megabytes
    }

    pub fn bytes(self) -> u64 {
        u64::from(self.megabytes) * MEGABYTE_BYTES
    }

    pub(super) fn word(self) -> &'static str {
        let mut words = UndoSpace::ALL.into_iter().zip(WORDS);
        words.find_map(|(size, word)| (size == self).then_some(word)).unwrap_or_default()
    }

    /// The default, smaller within a tenth of `free`, else off.
    pub fn suggested(free: Option<u64>) -> UndoSpace {
        let Some(free) = free else { return UndoSpace::DEFAULT };
        let fits =
            |size: &UndoSpace| size.megabytes <= UndoSpace::DEFAULT.megabytes && size.bytes() * FREE_SHARE <= free;
        UndoSpace::ALL.into_iter().rev().find(fits).unwrap_or(UndoSpace::OFF)
    }
}

impl Default for UndoSpace {
    fn default() -> UndoSpace {
        UndoSpace::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = MEGABYTE_BYTES;

    #[test]
    fn the_suggestion_keeps_nine_tenths_of_the_free_space() {
        let suggested = |free: u64| UndoSpace::suggested(Some(free)).megabytes();
        assert_eq!(suggested(64 * 1024 * MB), 128);
        assert_eq!(suggested(1280 * MB), 128);
        assert_eq!(suggested(1280 * MB - 1), 64);
        assert_eq!(suggested(640 * MB), 64);
        assert_eq!(suggested(640 * MB - 1), 0);
        assert_eq!(suggested(0), 0);
        assert_eq!(UndoSpace::suggested(None), UndoSpace::default());
    }

    #[test]
    fn sizes_rise_from_off_and_the_default_is_listed() {
        let sizes = UndoSpace::ALL.map(UndoSpace::megabytes);
        assert_eq!(sizes, [0, 64, 128, 256, 512, 1024, 2048]);
        assert_eq!(UndoSpace::default().bytes(), 128 * MB);
        assert!(UndoSpace::ALL.iter().all(|size| size.word() == "off" || size.word() == size.megabytes.to_string()));
    }
}
