//! Three-number versions and how the console packs them.

use std::fmt;

/// Title versions pack 6, 6 and 4 bits.
const TITLE_MAJOR_SHIFT: u32 = 10;
const TITLE_MINOR_SHIFT: u32 = 4;
const TITLE_MAJOR_MAX: u32 = 63;
const TITLE_MINOR_MAX: u32 = 63;
const TITLE_MICRO_MAX: u32 = 15;
/// `SYSTEM_VERSION` packs a byte each, the lowest spare.
const SYSTEM_MAJOR_SHIFT: u32 = 24;
const SYSTEM_MINOR_SHIFT: u32 = 16;
const SYSTEM_MICRO_SHIFT: u32 = 8;
const SYSTEM_PART_MASK: u32 = 0xFF;

/// Up to three numbers: major, minor and micro.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub micro: u32,
}

impl Version {
    /// As a title version packs it: 6, 6, 4 bits.
    pub fn of_title(version: u16) -> Version {
        let version = u32::from(version);
        let (minor, micro) = ((version >> TITLE_MINOR_SHIFT) & TITLE_MINOR_MAX, version & TITLE_MICRO_MAX);
        Version { major: version >> TITLE_MAJOR_SHIFT, minor, micro }
    }

    /// Packed as a title version; none when a part overflows.
    pub fn to_title(self) -> Option<u16> {
        let fits = self.major <= TITLE_MAJOR_MAX && self.minor <= TITLE_MINOR_MAX && self.micro <= TITLE_MICRO_MAX;
        let packed = self.major << TITLE_MAJOR_SHIFT | self.minor << TITLE_MINOR_SHIFT | self.micro;
        fits.then_some(packed as u16)
    }

    /// As `SYSTEM_VERSION` packs it: a byte each, lowest spare.
    pub fn of_system(packed: u32) -> Version {
        let part = |shift: u32| (packed >> shift) & SYSTEM_PART_MASK;
        Version { major: part(SYSTEM_MAJOR_SHIFT), minor: part(SYSTEM_MINOR_SHIFT), micro: part(SYSTEM_MICRO_SHIFT) }
    }

    /// Homebrew and DSiWare leave 0 for no version.
    pub fn of_app(version: u16) -> Option<Version> {
        (version != 0).then(|| Version::of_title(version))
    }

    /// Leading letters dropped, then numbers joined by dots.
    pub fn parse(text: &str) -> Option<Version> {
        let mut rest =
            text.trim_start_matches(|character: char| character.is_alphabetic() || character.is_whitespace());
        let mut numbers = [0u32; 3];
        let mut count = 0;
        while count < numbers.len() {
            let end = rest.find(|character: char| !character.is_ascii_digit()).unwrap_or(rest.len());
            if end == 0 {
                break;
            }
            numbers[count] = rest[..end].parse().ok()?;
            count += 1;
            let Some(next) = rest[end..].strip_prefix('.') else { break };
            rest = next;
        }
        let [major, minor, micro] = numbers;
        (count > 0).then_some(Version { major, minor, micro })
    }
}

/// As `major.minor.micro`.
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.micro)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_read_from_free_text() {
        let read = |text| Version::parse(text).map(|version| version.to_string());
        assert_eq!(read("v5.3.0").as_deref(), Some("5.3.0"));
        assert_eq!(read("V1.11").as_deref(), Some("1.11.0"));
        assert_eq!(read("b0.4.0").as_deref(), Some("0.4.0"));
        assert_eq!(read("1.1alpha").as_deref(), Some("1.1.0"));
        assert_eq!(read("2.6.1").as_deref(), Some("2.6.1"));
        assert_eq!(read("Version 3").as_deref(), Some("3.0.0"));
        assert_eq!(read("1.2.3.4").as_deref(), Some("1.2.3"));
        assert_eq!(read("nightly"), None);
        assert_eq!(read(""), None);
        assert_eq!(read("99999999999"), None);
        assert!(Version::parse("1.10").unwrap() > Version::parse("1.9.9").unwrap());
        let title = |packed| Version::of_title(packed).to_string();
        assert_eq!([title(0), title(1 << 10 | 2 << 4), title(5 << 10 | 10 << 4 | 1)], ["0.0.0", "1.2.0", "5.10.1"]);
        assert_eq!(title(u16::MAX), "63.63.15");
        assert_eq!(
            [0, 1 << 10 | 2 << 4, u16::MAX].map(|packed| Version::of_title(packed).to_title()),
            [0, 1 << 10 | 2 << 4, u16::MAX].map(Some)
        );
        assert_eq!(Version { major: 64, minor: 0, micro: 0 }.to_title(), None);
        assert_eq!(Version::of_system(13 << 24 | 4 << 16 | 2 << 8 | 7).to_string(), "13.4.2");
    }
}
