//! Who uses the Wi-Fi radio beside the app.

use std::fmt;

use crate::json::Object;

/// The background services, in the system's order.
const SERVICES: [&str; 4] = ["streetpass", "spotpass", "shop", "friends"];
/// What a service does, by the system's number.
const ACTIVITIES: [&str; 4] = ["busy", "idle", "suspending", "suspended"];
/// A value the console did not tell.
const UNKNOWN: &str = "?";

/// How the app's claim on the radio stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hold {
    /// Not asked for: nothing is served.
    #[default]
    Off,
    Held,
    /// The system refused, with this result.
    Refused(i32),
}

impl fmt::Display for Hold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Hold::Off => f.write_str("off"),
            Hold::Held => f.write_str("held"),
            Hold::Refused(code) => write!(f, "refused:{code:08X}"),
        }
    }
}

/// The radio's users, as the system reports them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Radio {
    pub hold: Hold,
    /// The system's number for who holds the radio alone.
    pub exclusive: Option<u8>,
    /// The system's number for what its network manager does.
    pub state: Option<u8>,
    /// Each background service's activity, as `ACTIVITIES` orders them.
    pub services: [Option<u8>; 4],
    /// The pause between background scans, in the system's unit.
    pub scan_interval: Option<u32>,
}

/// A number, or the unknown mark.
fn told<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(|| UNKNOWN.to_string(), |value| value.to_string())
}

/// As the debug log carries it, `hold=held exclusive=1 …`.
impl fmt::Display for Radio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let services: String = self.services.iter().map(|activity| told(*activity)).collect();
        write!(f, "hold={} exclusive={} ndm={}", self.hold, told(self.exclusive), told(self.state))?;
        write!(f, " services={services} scan={}", told(self.scan_interval))
    }
}

impl Radio {
    /// The same figures by name, for the debug route.
    pub fn json(&self) -> Object {
        let numbers = [
            ("exclusive", self.exclusive.map(u64::from)),
            ("state", self.state.map(u64::from)),
            ("scan", self.scan_interval.map(u64::from)),
        ];
        let numbered =
            numbers.into_iter().fold(Object::new().string("hold", &self.hold.to_string()), |obj, (key, value)| {
                match value {
                    Some(number) => obj.number(key, number),
                    None => obj.string(key, UNKNOWN),
                }
            });
        let activity = |at: Option<u8>| at.and_then(|at| ACTIVITIES.get(usize::from(at))).copied().unwrap_or(UNKNOWN);
        SERVICES.iter().zip(self.services).fold(numbered, |obj, (name, at)| obj.string(name, activity(at)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_as_words_and_as_json() {
        let radio = Radio {
            hold: Hold::Held,
            exclusive: Some(1),
            state: Some(3),
            services: [Some(3), Some(1), Some(0), None],
            scan_interval: Some(30_000),
        };
        assert_eq!(radio.to_string(), "hold=held exclusive=1 ndm=3 services=310? scan=30000");
        let json = radio.json().end();
        assert!(
            json.starts_with(r#"{"hold":"held","exclusive":1,"state":3,"scan":30000,"streetpass":"suspended""#),
            "{json}"
        );
        assert!(json.ends_with(r#""spotpass":"idle","shop":"busy","friends":"?"}"#), "{json}");
    }

    #[test]
    fn an_unasked_or_refused_hold_says_so() {
        assert_eq!(Radio::default().to_string(), "hold=off exclusive=? ndm=? services=???? scan=?");
        let refused = Radio { hold: Hold::Refused(-0x375F_7FCB), ..Radio::default() };
        assert!(refused.to_string().starts_with("hold=refused:C8A08035 "), "{refused}");
        assert!(refused.json().end().contains(r#""exclusive":"?""#));
    }
}
