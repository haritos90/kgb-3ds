//! The app password: what programs other than a browser send.

use std::{fmt, io};

use super::is_same_secret;
use crate::failure::Failure;

/// Letters in an app password.
pub const APP_PASSWORD_LETTERS: usize = 16;
/// Letters between the dashes it is shown with.
const GROUP_LETTERS: usize = 4;
const ALPHABET_LETTERS: u8 = 26;
/// Bytes from here up would favour the first letters.
const FAIR_BYTES: u8 = ALPHABET_LETTERS * 9;
/// Draws with no fair byte mean a broken source.
const DRAWS: usize = 8;
const DASH: u8 = b'-';

/// Sixteen lower-case letters; any case and dashes are taken.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AppPassword([u8; APP_PASSWORD_LETTERS]);

/// `text`'s letters in lower case, without dashes.
fn letters(text: &str) -> Vec<u8> {
    text.bytes().filter(|byte| *byte != DASH).map(|byte| byte.to_ascii_lowercase()).collect()
}

impl AppPassword {
    /// The password `text` spells.
    pub fn parse(text: &str) -> Option<AppPassword> {
        let letters: [u8; APP_PASSWORD_LETTERS] = letters(text).try_into().ok()?;
        letters.iter().all(u8::is_ascii_lowercase).then_some(AppPassword(letters))
    }

    /// A new one; none without random bytes.
    pub fn new(mut random: impl FnMut(&mut [u8]) -> io::Result<()>) -> io::Result<AppPassword> {
        let mut letters = Vec::with_capacity(APP_PASSWORD_LETTERS);
        for _ in 0..DRAWS {
            let mut bytes = [0u8; APP_PASSWORD_LETTERS];
            random(&mut bytes)?;
            let fair = bytes.into_iter().filter(|byte| *byte < FAIR_BYTES);
            letters.extend(fair.map(|byte| b'a' + byte % ALPHABET_LETTERS));
            if letters.len() >= APP_PASSWORD_LETTERS {
                letters.truncate(APP_PASSWORD_LETTERS);
                return letters.try_into().map(AppPassword).map_err(|_| io::ErrorKind::InvalidData.into());
            }
        }
        Err(Failure::RandomUnavailable.io(io::ErrorKind::InvalidData))
    }

    /// Whether `typed` spells it, in time that hides the letters.
    pub fn matches(&self, typed: &str) -> bool {
        is_same_secret(&self.0, &letters(typed))
    }

    /// The letters alone, as the settings file holds them.
    pub fn word(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or_default()
    }
}

/// In groups of four: `abcd-efgh-ijkl-mnop`.
impl fmt::Display for AppPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let groups: Vec<&str> =
            self.word().as_bytes().chunks(GROUP_LETTERS).filter_map(|group| std::str::from_utf8(group).ok()).collect();
        f.write_str(&groups.join("-"))
    }
}

/// Never its letters: settings are printed whole.
impl fmt::Debug for AppPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AppPassword(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::time::Formats;

    const SPELLED: &str = "kmtprvxehwqabzcn";

    fn known() -> AppPassword {
        AppPassword::parse(SPELLED).unwrap()
    }

    #[test]
    fn it_is_typed_with_or_without_dashes_in_any_case() {
        let password = known();
        assert_eq!(password.to_string(), "kmtp-rvxe-hwqa-bzcn");
        for typed in [SPELLED, "kmtp-rvxe-hwqa-bzcn", "KMTP-RVXE-HWQA-BZCN", "kmtprvxe-hwqabzcn"] {
            assert!(password.matches(typed), "{typed}");
            assert_eq!(AppPassword::parse(typed), Some(password), "{typed}");
        }
        for wrong in
            ["", "kmtp-rvxe-hwqa-bzc", "kmtp-rvxe-hwqa-bzcnn", "kmtp-rvxe-hwqa-bzcm", "123456", "kmtp rvxe hwqa bzcn"]
        {
            assert!(!password.matches(wrong), "{wrong}");
        }
        assert_eq!(AppPassword::parse("kmtp-rvxe-hwqa-bzc1"), None);
    }

    #[test]
    fn it_never_prints_its_letters_in_debug() {
        let printed = format!("{:?}", Some(known()));
        assert!(!printed.contains(SPELLED) && !printed.contains("kmtp"), "{printed}");
    }

    #[test]
    fn a_new_one_takes_fair_bytes_only_and_fails_without_random() {
        // Bytes past the fair range are drawn again.
        let mut draws = [[255u8; APP_PASSWORD_LETTERS], [27u8; APP_PASSWORD_LETTERS]].into_iter();
        let made = AppPassword::new(|bytes| {
            bytes.copy_from_slice(&draws.next().unwrap());
            Ok(())
        });
        assert_eq!(made.unwrap().word(), "b".repeat(APP_PASSWORD_LETTERS));
        let mut counted = 0u8;
        let spread = AppPassword::new(|bytes| {
            bytes.iter_mut().for_each(|byte| (*byte, counted) = (counted, counted.wrapping_add(1)));
            Ok(())
        });
        assert_eq!(spread.unwrap().word(), "abcdefghijklmnop");
        assert!(AppPassword::new(|_| Err(io::ErrorKind::Unsupported.into())).is_err());
        let stuck = AppPassword::new(|bytes| {
            bytes.fill(u8::MAX);
            Ok(())
        });
        assert!(stuck.is_err(), "a source stuck past the fair bytes fails rather than spin");
    }

    #[test]
    fn it_is_made_when_first_turned_on_and_kept_while_off() {
        let formats = Formats::default();
        let ones = |bytes: &mut [u8]| {
            bytes.fill(1);
            Ok(())
        };
        let mut off = Settings::default();
        off.fill_secrets(&[], ones).unwrap();
        assert_eq!((off.has_app_password, off.app_password, off.apps_password()), (false, None, None));
        let file = off.serialize(formats);
        assert!(!file.contains("apps=") && !file.contains("app_password="), "{file}");
        let mut on = Settings { has_app_password: true, ..off };
        on.fill_secrets(&[], ones).unwrap();
        let made = AppPassword::parse(&"b".repeat(APP_PASSWORD_LETTERS));
        assert_eq!((on.app_password, on.apps_password()), (made, made));
        let file = on.serialize(formats);
        assert!(file.contains("\napps=on\napp_password=bbbbbbbbbbbbbbbb\n"), "{file}");
        let kept = Settings { has_app_password: false, ..Settings::parse(&file, formats) };
        assert_eq!((kept.app_password, kept.apps_password()), (made, None));
        assert!(kept.serialize(formats).contains("\napp_password=bbbbbbbbbbbbbbbb\n"));
        // It opens only behind the PIN.
        assert_eq!(Settings { is_pin_enabled: false, ..on }.apps_password(), None);
        for bad in ["app_password=", "app_password=abc", "app_password=kmtp-rvxe-hwqa-bzc1"] {
            assert_eq!(Settings::parse(bad, formats).app_password, None, "{bad}");
        }
    }
}
