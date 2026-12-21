//! What other hosts' responses say: names taken, devices named.

use std::net::Ipv4Addr;

use super::records::Records;
use crate::net::dns::wire::{
    CLASS_IN, CLASS_TOP_BIT, HEADER_BYTES, Header, Name, TYPE_PTR, name_at, question_at, record_at,
};

/// Records read from one response.
const MAX_RECORDS: usize = 64;
/// The longest device name kept, in bytes.
const MAX_DEVICE_NAME_BYTES: usize = 63;
/// The suffix a bare name may not be.
const LOCAL: &str = "local";
/// The zone after a reverse name's four octets.
const REVERSE_ZONE: [&[u8]; 2] = [b"in-addr", b"arpa"];

/// A device's name, as a reverse answer gives it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct DeviceName {
    pub ip: Ipv4Addr,
    pub name: String,
}

/// What one response says.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Heard {
    /// Another host gives our name its address.
    pub is_conflict: bool,
    pub names: Vec<DeviceName>,
}

/// Reads the response `message` in one pass; queries say nothing.
pub(super) fn read(message: &[u8], header: &Header, ours: &Records) -> Heard {
    let mut heard = Heard::default();
    if !header.is_response() {
        return heard;
    }
    let mut at = HEADER_BYTES;
    for _ in 0..header.questions {
        let Some(question) = question_at(message, at) else { return heard };
        at = question.end;
    }
    for index in 0..header.records().min(MAX_RECORDS) {
        let Some(record) = record_at(message, at) else { break };
        if ours.is_contested_by(&record) {
            return Heard { is_conflict: true, names: Vec::new() };
        }
        let is_answer = index < usize::from(header.answers);
        if is_answer
            && record.kind == TYPE_PTR
            && record.class & !CLASS_TOP_BIT == CLASS_IN
            && let Some(ip) = reverse_address(record.name)
            && let Some(name) = name_at(message, record.data_at).and_then(device_name)
        {
            heard.names.push(DeviceName { ip, name });
        }
        at = record.end;
    }
    heard
}

/// A decimal octet as reverse names spell it, unpadded.
fn octet(label: &[u8]) -> Option<u8> {
    let is_plain = label.iter().all(u8::is_ascii_digit) && (label.len() == 1 || label.first() != Some(&b'0'));
    std::str::from_utf8(label).ok().filter(|_| is_plain)?.parse().ok()
}

/// The address a reverse name stands for.
fn reverse_address(name: Name) -> Option<Ipv4Addr> {
    let mut labels = name.labels();
    let mut octets = [0u8; 4];
    for slot in octets.iter_mut().rev() {
        *slot = octet(labels.next()?)?;
    }
    let is_zone = REVERSE_ZONE.iter().all(|zone| labels.next().is_some_and(|label| label.eq_ignore_ascii_case(zone)));
    (is_zone && labels.next().is_none()).then(|| Ipv4Addr::from(octets))
}

/// A host's first label, if fit to show.
fn device_name(name: Name) -> Option<String> {
    let mut labels = name.labels();
    let first = labels.next()?;
    let is_bare_suffix = first.eq_ignore_ascii_case(LOCAL.as_bytes()) && labels.next().is_none();
    let shown = String::from_utf8_lossy(first);
    let is_fit = !is_bare_suffix
        && first.len() <= MAX_DEVICE_NAME_BYTES
        && shown.chars().all(|character| !character.is_control() && character != char::REPLACEMENT_CHARACTER);
    is_fit.then(|| shown.into_owned())
}

#[cfg(test)]
mod tests {
    use super::super::NAME;
    use super::super::records::fixture::{reverse_response, service};
    use super::*;

    fn ours() -> Records {
        Records::new(NAME, service(Ipv4Addr::new(192, 168, 1, 50), 8080, true))
    }

    fn heard(message: &[u8]) -> Heard {
        Header::read(message).map_or_else(Heard::default, |header| read(message, &header, &ours()))
    }

    #[test]
    fn detects_a_name_held_by_another_console() {
        let other = Records::new(NAME, service(Ipv4Addr::new(192, 168, 1, 77), 80, false));
        assert!(heard(&other.announcement(None)).is_conflict);
        assert!(!heard(&ours().announcement(None)).is_conflict);
        let elsewhere = Records::new("kgb-2", service(Ipv4Addr::new(10, 0, 0, 1), 80, true));
        assert!(!heard(&elsewhere.announcement(None)).is_conflict);
        assert!(!heard(&other.probe()).is_conflict);
        assert!(!heard(&[0x84; 40]).is_conflict);
    }

    #[test]
    fn reverse_answers_name_devices() {
        let named = heard(&reverse_response("20.1.168.192.IN-ADDR.arpa", "Spare-Phone.local"));
        let device = DeviceName { ip: Ipv4Addr::new(192, 168, 1, 20), name: "Spare-Phone".into() };
        assert_eq!(named.names, [device]);
        for (target, shown) in
            [("router.home", "router"), ("Router.Lan", "Router"), ("a.b.c.local", "a"), ("solo", "solo")]
        {
            let names = heard(&reverse_response("1.1.168.192.in-addr.arpa", target)).names;
            assert_eq!(names.first().map(|n| n.name.as_str()), Some(shown), "{target}");
        }
        for (reverse, target) in [("020.1.168.192.in-addr.arpa", "a.local"), ("20.1.168.192.ip6.arpa", "a.local")] {
            assert!(heard(&reverse_response(reverse, target)).names.is_empty(), "{reverse}");
        }
        for target in ["local", "bell\u{7}.local", &format!("{}.local", "n".repeat(64))] {
            assert!(heard(&reverse_response("20.1.168.192.in-addr.arpa", target)).names.is_empty(), "{target}");
        }
    }

    #[test]
    fn the_reverse_question_spells_the_octets_backwards() {
        let asked = crate::net::dns::reverse_question(0, 0, Ipv4Addr::new(192, 168, 1, 20));
        let question = question_at(&asked, HEADER_BYTES).unwrap();
        assert!(question.name.is("20.1.168.192.in-addr.arpa") && question.kind == TYPE_PTR);
        assert_eq!(question.end, asked.len());
    }
}
