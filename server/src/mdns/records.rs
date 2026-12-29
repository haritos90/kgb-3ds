//! The records the console answers for, and their wire form.

use std::net::Ipv4Addr;

use crate::net::dns::wire::{
    self, CLASS_IN, CLASS_TOP_BIT, HEADER_BYTES, Header, IS_AUTHORITATIVE, IS_RESPONSE, QUERY_KIND_MASK, RecordHead,
    TYPE_A, TYPE_ANY, TYPE_NSEC, TYPE_PTR, TYPE_SRV, TYPE_TXT, put_labels, put_name, put_question, put_record,
    question_at,
};

/// How long others may cache the address and the port.
const HOST_TTL_SECS: u32 = 120;
/// How long others may cache the service names.
const SERVICE_TTL_SECS: u32 = 4500;
/// The most a one-shot query may cache an answer.
const LEGACY_TTL_SECS: u32 = 10;
const MAX_QUESTIONS: u16 = 32;
/// Room a reply starts with.
const REPLY_BYTES: usize = 512;
/// The most a reply holds, as one Ethernet frame.
const MOST_REPLY_BYTES: usize = super::PACKET_BYTES;
const BROWSE: &str = "_services._dns-sd._udp.local";
const WEBDAV: &str = "_webdav._tcp.local";
const HTTP: &str = "_http._tcp.local";
const TXT_PATH: &str = "path=/";
/// NSEC's type bitmap: window 0, one byte, A alone.
const NSEC_A_ONLY: [u8; 3] = [0, 1, 0x40];
/// SRV's priority and weight, both zero.
const SRV_PRIORITY_WEIGHT: [u8; 4] = [0; 4];
const REPLY_FLAGS: u16 = IS_RESPONSE | IS_AUTHORITATIVE;
/// The host's address leads the list.
const ADDRESS_RECORD: usize = 0;

#[derive(Clone, Debug)]
#[expect(clippy::min_ident_chars, reason = "the DNS record type's name")]
enum Data {
    A(Ipv4Addr),
    Name(String),
    Srv { port: u16, target: String },
    Txt(&'static str),
    Nsec(String),
}

#[derive(Clone, Debug)]
struct Record {
    /// Dotted, in lower case.
    name: String,
    kind: u16,
    /// Held by this host alone; replies flush caches.
    is_unique: bool,
    ttl_secs: u32,
    data: Data,
}

/// Records of the list, or questions, by place.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Picks(u32);

impl Picks {
    fn has(self, at: usize) -> bool {
        (self.0 >> at) & 1 == 1
    }

    fn with(self, other: Picks) -> Picks {
        Picks(self.0 | other.0)
    }

    fn without(self, other: Picks) -> Picks {
        Picks(self.0 & !other.0)
    }

    fn is_empty(self) -> bool {
        self.0 == 0
    }

    fn count(self) -> u16 {
        self.0.count_ones() as u16
    }
}

/// A legacy query's answered questions, repeated in its reply.
#[derive(Clone, Copy)]
struct Echo<'a> {
    query: &'a [u8],
    /// By their place in the query.
    answered: Picks,
}

impl Echo<'_> {
    fn put(self, buffer: &mut Vec<u8>) {
        let mut at = HEADER_BYTES;
        for place in 0..usize::from(MAX_QUESTIONS) {
            let Some(question) = question_at(self.query, at) else { return };
            if self.answered.has(place) {
                put_labels(buffer, question.name.labels());
                buffer.extend(question.kind.to_be_bytes());
                buffer.extend(CLASS_IN.to_be_bytes());
            }
            at = question.end;
        }
    }
}

/// What the console offers, and where.
#[derive(Clone, Copy, Debug)]
pub struct Service {
    pub ip: Ipv4Addr,
    pub port: u16,
    /// The web page is served.
    pub has_web_page: bool,
}

/// A reply, and whether only the asker gets it.
pub(super) struct Reply {
    pub packet: Vec<u8>,
    pub is_unicast: bool,
}

/// The records this console answers for.
pub struct Records {
    list: Vec<Record>,
    host: String,
    ip: Ipv4Addr,
}

impl Records {
    #[inline(never)]
    #[optimize(size)]
    pub fn new(name: &str, advertised: Service) -> Records {
        let Service { ip, port, has_web_page: web } = advertised;
        let host = format!("{name}.local").to_ascii_lowercase();
        let record = |name: &str, kind, unique, ttl_secs, data| Record {
            name: name.to_ascii_lowercase(),
            kind,
            is_unique: unique,
            ttl_secs,
            data,
        };
        let mut list = vec![
            record(&host, TYPE_A, true, HOST_TTL_SECS, Data::A(ip)),
            record(&host, TYPE_NSEC, true, HOST_TTL_SECS, Data::Nsec(host.clone())),
        ];
        let services: &[&str] = if web { &[WEBDAV, HTTP] } else { &[WEBDAV] };
        for service in services {
            let instance = format!("{name}.{service}").to_ascii_lowercase();
            list.push(record(BROWSE, TYPE_PTR, false, SERVICE_TTL_SECS, Data::Name(service.to_string())));
            list.push(record(service, TYPE_PTR, false, SERVICE_TTL_SECS, Data::Name(instance.clone())));
            list.push(record(&instance, TYPE_SRV, true, HOST_TTL_SECS, Data::Srv { port, target: host.clone() }));
            list.push(record(&instance, TYPE_TXT, true, SERVICE_TTL_SECS, Data::Txt(TXT_PATH)));
        }
        Records { list, host, ip }
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    /// True when `record` gives our host name another address.
    pub(super) fn is_contested_by(&self, record: &wire::Record) -> bool {
        record.kind == TYPE_A && record.name.is(&self.host) && record.data != self.ip.octets()
    }

    /// Asks who else holds the host name, offering ours.
    #[optimize(size)]
    pub(super) fn probe(&self) -> Vec<u8> {
        let mut buffer = Vec::with_capacity(REPLY_BYTES);
        Header { questions: 1, authorities: 1, ..Header::default() }.put(&mut buffer);
        put_question(&mut buffer, &self.host, TYPE_ANY, CLASS_IN | CLASS_TOP_BIT);
        Self::put(&mut buffer, &self.list[ADDRESS_RECORD], HOST_TTL_SECS, false);
        buffer
    }

    /// Every record: `None` when starting, `Some(0)` when leaving.
    pub fn announcement(&self, ttl_secs: Option<u32>) -> Vec<u8> {
        self.message(0, None, self.pick(|record| record.kind != TYPE_NSEC), Picks::default(), ttl_secs)
    }

    /// The reply to the query `message`, if a record answers.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn answer(&self, message: &[u8], header: &Header, is_legacy: bool) -> Option<Reply> {
        if header.flags & QUERY_KIND_MASK != 0 {
            return None;
        }
        let questions = header.questions.min(MAX_QUESTIONS);
        let (mut answers, mut answered) = (Picks::default(), Picks::default());
        let mut is_unicast = true;
        let mut at = HEADER_BYTES;
        for place in 0..questions {
            let question = question_at(message, at)?;
            at = question.end;
            is_unicast &= question.class & CLASS_TOP_BIT != 0;
            let named = |record: &Record| question.name.is(&record.name);
            let kind = question.kind;
            let hits = self
                .pick(|record| named(record) && (record.kind == kind || kind == TYPE_ANY && record.kind != TYPE_NSEC));
            let denial = || self.pick(|record| named(record) && record.kind == TYPE_NSEC);
            let found = if hits.is_empty() { denial() } else { hits };
            answers = answers.with(found);
            answered = answered.with(Picks(u32::from(!found.is_empty()) << place));
        }
        if answers.is_empty() {
            return None;
        }
        let extra = self.extra_for(answers).without(answers);
        let echo = is_legacy.then_some(Echo { query: message, answered });
        let packet = self.message(if is_legacy { header.id } else { 0 }, echo, answers, extra, None);
        (packet.len() <= MOST_REPLY_BYTES).then_some(Reply { packet, is_unicast: is_legacy || is_unicast })
    }

    fn pick(&self, wanted: impl Fn(&Record) -> bool) -> Picks {
        let at = self.list.iter().enumerate().filter(|(_, record)| wanted(record));
        Picks(at.fold(0, |picks, (at, _)| picks | (1 << at)))
    }

    fn picked(&self, picks: Picks) -> impl Iterator<Item = &Record> {
        self.list.iter().enumerate().filter(move |(at, _)| picks.has(*at)).map(|(_, record)| record)
    }

    /// What a resolver needs besides `answers`: SRV, TXT, the address.
    #[optimize(size)]
    fn extra_for(&self, answers: Picks) -> Picks {
        let needs = |answer: &Record| match &answer.data {
            Data::Name(instance)
                if self.list.iter().any(|record| record.name == *instance && record.kind == TYPE_SRV) =>
            {
                let host = &self.host;
                self.pick(|record| {
                    record.name == *instance && matches!(record.kind, TYPE_SRV | TYPE_TXT)
                        || record.name == *host && record.kind == TYPE_A
                })
            }
            Data::Srv { target, .. } => self.pick(|record| record.name == *target && record.kind == TYPE_A),
            _ => Picks::default(),
        };
        self.picked(answers).fold(Picks::default(), |extra, answer| extra.with(needs(answer)))
    }

    #[inline(never)]
    #[optimize(size)]
    fn put(buffer: &mut Vec<u8>, record: &Record, ttl_secs: u32, has_cache_flush: bool) {
        let class = if has_cache_flush && record.is_unique { CLASS_IN | CLASS_TOP_BIT } else { CLASS_IN };
        let head = RecordHead { name: &record.name, kind: record.kind, class, ttl_secs };
        put_record(buffer, &head, |data| match &record.data {
            Data::A(ip) => data.extend(ip.octets()),
            Data::Name(name) => put_name(data, name),
            Data::Srv { port, target } => {
                data.extend(SRV_PRIORITY_WEIGHT);
                data.extend(port.to_be_bytes());
                put_name(data, target);
            }
            Data::Txt(text) => {
                data.push(text.len() as u8);
                data.extend_from_slice(text.as_bytes());
            }
            Data::Nsec(next) => {
                put_name(data, next);
                data.extend(NSEC_A_ONLY);
            }
        });
    }

    /// A response; `echo` repeats a legacy query's questions.
    #[inline(never)]
    #[optimize(size)]
    fn message(&self, id: u16, echo: Option<Echo>, answers: Picks, extra: Picks, ttl_secs: Option<u32>) -> Vec<u8> {
        let legacy = echo.is_some();
        let mut buffer = Vec::with_capacity(REPLY_BYTES);
        let questions = echo.map_or(0, |echo| echo.answered.count());
        let header = Header {
            id,
            flags: REPLY_FLAGS,
            questions,
            answers: answers.count(),
            authorities: 0,
            additionals: extra.count(),
        };
        header.put(&mut buffer);
        if let Some(echo) = echo {
            echo.put(&mut buffer);
        }
        for record in self.picked(answers).chain(self.picked(extra)) {
            let ttl = ttl_secs.unwrap_or(if legacy { record.ttl_secs.min(LEGACY_TTL_SECS) } else { record.ttl_secs });
            Self::put(&mut buffer, record, ttl, !legacy);
        }
        buffer
    }
}

/// Packets and services the tests here and above build.
#[cfg(test)]
pub(super) mod fixture {
    use super::*;

    pub fn query(name: &str, kind: u16, id: u16) -> Vec<u8> {
        let mut packet = Vec::new();
        Header { id, questions: 1, ..Header::default() }.put(&mut packet);
        put_question(&mut packet, name, kind, CLASS_IN);
        packet
    }

    /// A response with one PTR answer; names keep their case.
    pub fn reverse_response(name: &str, target: &str) -> Vec<u8> {
        let mut message = Vec::new();
        Header { flags: REPLY_FLAGS, answers: 1, ..Header::default() }.put(&mut message);
        let head = RecordHead { name, kind: TYPE_PTR, class: CLASS_IN | CLASS_TOP_BIT, ttl_secs: HOST_TTL_SECS };
        put_record(&mut message, &head, |data| put_name(data, target));
        message
    }

    pub fn service(ip: Ipv4Addr, port: u16, has_web_page: bool) -> Service {
        Service { ip, port, has_web_page }
    }
}

#[cfg(test)]
mod tests {
    use super::super::NAME;
    use super::fixture::{query, service};
    use super::*;
    use crate::bytes::{u16_be, u32_be};
    use crate::net::dns::wire::{name_at, record_at};

    fn records() -> Records {
        Records::new(NAME, service(Ipv4Addr::new(192, 168, 1, 50), 8080, true))
    }

    fn answer(records: &Records, message: &[u8], is_legacy: bool) -> Option<Reply> {
        records.answer(message, &Header::read(message)?, is_legacy)
    }

    #[test]
    fn every_record_has_a_place_in_the_picks() {
        assert!(records().list.len() <= u32::BITS as usize);
    }

    #[test]
    fn answers_host_address() {
        let reply = answer(&records(), &query("KgB.local", TYPE_A, 7), false).unwrap();
        assert!(!reply.is_unicast);
        let header = Header::read(&reply.packet).unwrap();
        assert_eq!((header.id, header.answers), (0, 1));
        assert!(reply.packet.windows(4).any(|w| w == [192, 168, 1, 50]));
        assert!(answer(&records(), &query("other.local", TYPE_A, 7), false).is_none());
    }

    #[test]
    fn legacy_unicast_echoes_question() {
        let reply = answer(&records(), &query("kgb.local", TYPE_A, 42), true).unwrap();
        assert!(reply.is_unicast);
        let header = Header::read(&reply.packet).unwrap();
        assert_eq!((header.id, header.questions), (42, 1));
        let asked = question_at(&reply.packet, HEADER_BYTES).unwrap();
        assert!(asked.name.is("kgb.local"));
        let record = record_at(&reply.packet, asked.end).unwrap();
        assert_eq!(record.class, CLASS_IN);
        assert_eq!(u32_be(&reply.packet, record.name.end + 4), Some(LEGACY_TTL_SECS));
    }

    #[test]
    fn missing_ipv6_is_denied() {
        let reply = answer(&records(), &query("kgb.local", 28, 0), false).unwrap();
        let name = name_at(&reply.packet, HEADER_BYTES).unwrap();
        assert_eq!(u16_be(&reply.packet, name.end), Some(TYPE_NSEC));
    }

    #[test]
    fn browsing_finds_webdav_with_address() {
        let reply = answer(&records(), &query("_webdav._tcp.local", TYPE_PTR, 0), false).unwrap();
        let header = Header::read(&reply.packet).unwrap();
        assert_eq!((header.answers, header.additionals), (1, 3));
        assert!(reply.packet.windows(2).any(|w| w == 8080u16.to_be_bytes()));
        let web = Records::new(NAME, service(Ipv4Addr::LOCALHOST, 80, false));
        assert!(answer(&web, &query("_http._tcp.local", TYPE_PTR, 0), false).is_none());
    }

    #[test]
    fn ignores_responses_and_garbage() {
        let mut packet = query("kgb.local", TYPE_A, 0);
        packet[2] = 0x84;
        assert!(answer(&records(), &packet, false).is_none());
        assert!(answer(&records(), &[0xFF; 20], false).is_none());
        let mut looped = query("kgb.local", TYPE_A, 0);
        looped.truncate(HEADER_BYTES);
        looped.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1]);
        assert!(answer(&records(), &looped, false).is_none());
    }
}
