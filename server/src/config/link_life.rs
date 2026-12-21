//! How long a QR code link signs a browser in.

use std::time::Duration;

/// How long a link's ticket works once made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkLife {
    minutes: u8,
}

impl LinkLife {
    /// In the order of the setting's options.
    pub const ALL: [LinkLife; 6] = [
        LinkLife { minutes: 1 },
        LinkLife { minutes: 2 },
        LinkLife::DEFAULT,
        LinkLife { minutes: 5 },
        LinkLife { minutes: 10 },
        LinkLife { minutes: 15 },
    ];
    /// Three minutes: `LINK_TICKET_LIFE`.
    const DEFAULT: LinkLife = LinkLife { minutes: 3 };

    pub fn minutes(self) -> u32 {
        u32::from(self.minutes)
    }

    pub fn after(self) -> Duration {
        Duration::from_mins(u64::from(self.minutes))
    }

    /// Its word in the settings file.
    pub(super) fn word(self) -> &'static str {
        match self.minutes {
            1 => "1",
            2 => "2",
            3 => "3",
            5 => "5",
            10 => "10",
            _ => "15",
        }
    }
}

impl Default for LinkLife {
    fn default() -> LinkLife {
        LinkLife::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::period::LINK_TICKET_LIFE;
    use crate::time::Formats;

    fn parse(text: &str) -> LinkLife {
        Settings::parse(text, Formats::default()).link_life
    }

    #[test]
    fn lives_rise_from_a_minute_to_a_quarter_hour_and_the_default_is_the_period() {
        assert_eq!(LinkLife::ALL.map(LinkLife::minutes), [1, 2, 3, 5, 10, 15]);
        assert_eq!(LinkLife::default().after(), LINK_TICKET_LIFE);
        assert_eq!(LinkLife::ALL[2], LinkLife::default());
        assert_eq!(LinkLife::ALL[5].after(), Duration::from_mins(15));
        assert!(LinkLife::ALL.iter().all(|life| life.word() == life.minutes().to_string()));
    }

    #[test]
    fn the_file_keeps_minutes_and_leaves_the_default_out() {
        let serialize = |settings: &Settings| settings.serialize(Formats::default());
        assert!(!serialize(&Settings::default()).contains("link_life"));
        for life in LinkLife::ALL.into_iter().filter(|life| *life != LinkLife::default()) {
            let settings = Settings { link_life: life, ..Settings::default() };
            assert!(serialize(&settings).contains(&format!("\nlink_life={}\n", life.word())), "{life:?}");
            assert_eq!(parse(&serialize(&settings)), life);
        }
        // A file without the key means three minutes.
        assert_eq!(parse("theme=dark"), LinkLife::default());
    }

    #[test]
    fn a_word_outside_the_list_reads_as_the_default() {
        for text in ["link_life=4", "link_life=0", "link_life=16", "link_life=3m", "link_life=-5", "link_life=", ""] {
            assert_eq!(parse(text), LinkLife::default(), "{text:?}");
        }
        // A later good line still counts.
        assert_eq!(parse("link_life=4\nlink_life=10").minutes(), 10);
        assert_eq!(parse("link_life=15").minutes(), 15);
    }
}
