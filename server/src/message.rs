//! The log's messages, from `messages.tsv`.

use lang::Label;

use crate::state::Note;

pub mod level;
mod value;

pub use level::Level;
pub use value::Value;

/// What a message is about; it alone sets its colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Everything else.
    Info,
    /// A task the user asked for ended well.
    Success,
    /// Still working, but the user should know.
    Warning,
    /// Something failed.
    Error,
}

impl Kind {
    /// The name in the API and on the page.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Info => "info",
            Kind::Success => "success",
            Kind::Warning => "warning",
            Kind::Error => "error",
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/messages.rs"));

impl Message {
    /// The message's name in the table.
    pub fn key(self) -> &'static str {
        KEYS[self as usize]
    }

    pub fn kind(self) -> Kind {
        KINDS[self as usize]
    }

    /// How much it matters; views show up to a level.
    pub fn level(self) -> Level {
        LEVELS[self as usize]
    }

    /// The translation that gives the message's text.
    pub fn label(self) -> Label {
        LABELS[self as usize]
    }

    /// Its values' names, in the order kept.
    pub fn names(self) -> &'static [&'static str] {
        NAMES[self as usize]
    }

    /// The place of the count that picks its text's form.
    pub fn plural_at(self) -> Option<usize> {
        PLURAL_AT[self as usize]
    }

    /// Whether this message stays on the console screen alone.
    pub fn is_console_only(self) -> bool {
        matches!(self, Message::NandPin)
    }
}

#[cfg(test)]
mod tests {
    use lang::Language;

    use super::*;

    #[test]
    fn every_message_renders_with_its_values() {
        for message in Message::ALL {
            let values: Vec<String> = (0..message.names().len()).map(|i| format!("v{i}")).collect();
            let refs: Vec<&str> = values.iter().map(String::as_str).collect();
            let text = match message.plural_at() {
                Some(_) => Language::DEFAULT.counted_with(message.label(), 2, &refs),
                None => Language::DEFAULT.fill(message.label(), &refs),
            };
            assert!(!text.contains(['{', '}', '|']), "{}: {text}", message.key());
            assert!(values.iter().all(|value| text.contains(value.as_str())), "{}: {text}", message.key());
        }
    }

    #[test]
    fn a_counted_line_takes_the_form_of_its_count() {
        let apps = |n| Note::homebrew_updated(n).text(Language::DEFAULT.locale());
        assert_eq!(
            [apps(1), apps(12)],
            ["Check homebrew 1 app, table updated", "Check homebrew 12 apps, table updated"]
        );
        let parts =
            |removed, parts| Note::title_uninstall_cancelled("Game", removed, parts).text(Language::DEFAULT.locale());
        assert_eq!(parts(0, 1), "UNINSTALL Game: cancelled, 0 of 1 part removed");
        assert_eq!(Message::TitleUninstallCancelled.plural_at(), Some(2));
    }

    #[test]
    fn keys_are_unique_and_kinds_all_occur() {
        let mut keys: Vec<_> = Message::ALL.iter().map(|message| message.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), Message::ALL.len());
        for kind in [Kind::Info, Kind::Success, Kind::Warning, Kind::Error] {
            assert!(Message::ALL.iter().any(|message| message.kind() == kind), "{kind:?}");
        }
    }

    #[test]
    fn warnings_and_errors_are_key_and_every_level_occurs() {
        let is_trouble = |message: &&Message| matches!(message.kind(), Kind::Warning | Kind::Error);
        assert!(Message::ALL.iter().filter(is_trouble).all(|message| message.level() == Level::Key));
        for level in Level::ALL {
            assert!(Message::ALL.iter().any(|message| message.level() == level), "{level:?}");
        }
        assert_eq!(
            (Message::TransferStatsIn.level(), Message::DeviceConnected.level()),
            (Level::Verbose, Level::Normal)
        );
    }

    #[test]
    fn a_message_fills_gaps_in_order() {
        assert_eq!(Language::DEFAULT.fill(Message::WifiLost.label(), &["Home"]), "WIFI Home lost");
        assert_eq!(Message::WifiLost.kind(), Kind::Warning);
        assert_eq!(Message::DavCopied.names(), ["path", "target"]);
    }

    #[test]
    fn every_log_translation_is_used_by_a_message() {
        for label in Label::ALL.iter().filter(|label| label.key().starts_with("log_")) {
            assert!(Message::ALL.iter().any(|message| message.label() == *label), "{} has no message", label.key());
        }
        assert!(Message::ALL.iter().all(|message| message.label().key().starts_with("log_")));
    }
}
