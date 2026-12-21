//! Hostile servers: each case ends in a failure, in time.

use super::super::keys::Suite;
use super::super::messages::{KEPT_MOST_BYTES, PASSED_MOST_BYTES};
use super::super::record::{Kind, PLAIN_MOST_BYTES};
use super::super::{Cause, Step};
use super::server::{Ended, Flight, Framing, PATIENCE, Script, exchange, message, plain_record};
use crate::homebrew::fetch::FetchError;

/// A server hello's extensions: renegotiation, point formats, RFC 7627.
const GOOD_EXTENSIONS: [u8; 15] = [0xFF, 1, 0, 1, 0, 0, 11, 0, 2, 1, 0, 0, 23, 0, 0];

/// A ServerHello message from its parts.
fn hello(session: &[u8], suite: u16, extensions: &[u8]) -> Vec<u8> {
    let length = (extensions.len() as u16).to_be_bytes();
    let parts = [&[3, 3][..], &[0x11; 32], &[session.len() as u8], session, &suite.to_be_bytes(), &[0], &length];
    message(2, &[&parts.concat()[..], extensions].concat())
}

/// A ServerKeyExchange message carrying `point` on P-256.
fn exchange_message(point: &[u8], scheme: [u8; 2]) -> Vec<u8> {
    let signature = [&scheme[..], &[0, 4, 9, 9, 9, 9]].concat();
    message(12, &[&[3, 0, 23][..], &[point.len() as u8], point, &signature].concat())
}

/// The scripted server's own point, from its key exchange.
fn own_point(flight: &Flight) -> Vec<u8> {
    flight.messages[2][8..8 + 65].to_vec()
}

fn base() -> Script {
    Script::new(Suite::RsaAes128)
}

/// The first flight changed by `edit`.
fn edited(edit: fn(&mut Flight)) -> Script {
    Script { edit, ..base() }
}

/// Plain records sent before the first flight.
fn before(records: Vec<Vec<u8>>) -> Script {
    Script { before: records, ..base() }
}

/// Sealed records sent after the server's Finished.
fn after(kind: Kind, plain: &[u8], count: usize) -> Script {
    Script { after: vec![(kind, plain.to_vec()); count], ..base() }
}

fn refused(step: Step, cause: Cause) -> Ended {
    Ended::Refused(step, Some(cause))
}

fn broke(detail: &str) -> Ended {
    Ended::Broke(FetchError::Tls(detail.to_string()))
}

fn check(cases: Vec<(&str, Script, Ended)>) {
    for (name, script, wanted) in cases {
        let (ended, _, elapsed) = exchange(&script);
        assert_eq!(ended, wanted, "{name}");
        assert!(elapsed < PATIENCE, "{name} took {elapsed:?}");
    }
}

#[test]
fn alerts_and_records_out_of_place_end_the_handshake() {
    let alert = |body: &[u8]| before(vec![plain_record(Kind::Alert, body)]);
    let header = |head: &[u8]| before(vec![[head, &[0, 2, 1, 1][..]].concat()]);
    let hello = Step::ServerHello;
    check(vec![
        ("handshake failure", alert(&[2, 40]), refused(hello, Cause::Alert(40))),
        ("protocol version", alert(&[2, 70]), refused(hello, Cause::Alert(70))),
        ("goodbye", alert(&[1, 0]), refused(hello, Cause::Alert(0))),
        ("alert of three bytes", alert(&[1, 112, 0]), refused(hello, Cause::Malformed)),
        ("alert of level 3", alert(&[3, 112]), refused(hello, Cause::Malformed)),
        ("data early", before(vec![plain_record(Kind::Data, b"x")]), refused(hello, Cause::Unexpected)),
        ("change early", before(vec![plain_record(Kind::ChangeCipherSpec, &[1])]), refused(hello, Cause::Unexpected)),
        ("empty handshake record", before(vec![plain_record(Kind::Handshake, &[])]), refused(hello, Cause::Malformed)),
        (
            "2^14 + 1 bytes",
            before(vec![plain_record(Kind::Handshake, &vec![0; PLAIN_MOST_BYTES + 1])]),
            refused(hello, Cause::TooLarge),
        ),
        ("unknown record kind", header(&[24, 3, 3]), refused(hello, Cause::Unexpected)),
        ("record version 3.4", header(&[22, 3, 4]), refused(hello, Cause::Version)),
        ("record version 2.3", header(&[22, 2, 3]), refused(hello, Cause::Version)),
        ("33 warnings", before(vec![plain_record(Kind::Alert, &[1, 112]); 33]), refused(hello, Cause::Idle)),
        (
            "33 hello requests",
            before(vec![plain_record(Kind::Handshake, &[0, 0, 0, 0]); 33]),
            refused(hello, Cause::Idle),
        ),
    ]);
}

#[test]
fn messages_out_of_order_end_the_handshake() {
    check(vec![
        (
            "hello twice",
            edited(|flight| flight.messages.insert(1, flight.messages[0].clone())),
            refused(Step::Certificate, Cause::Unexpected),
        ),
        (
            "no certificate",
            edited(|flight| drop(flight.messages.remove(1))),
            refused(Step::Certificate, Cause::Unexpected),
        ),
        ("exchange first", edited(|flight| flight.messages.swap(1, 2)), refused(Step::Certificate, Cause::Unexpected)),
        (
            "no exchange",
            edited(|flight| drop(flight.messages.remove(2))),
            refused(Step::KeyExchange, Cause::Unexpected),
        ),
        (
            "finished for done",
            edited(|flight| flight.messages[3] = message(20, &[0; 12])),
            refused(Step::HelloDone, Cause::Unexpected),
        ),
        (
            "request after done",
            edited(|flight| flight.messages.push(message(13, &[0, 0, 0, 0, 0]))),
            refused(Step::ChangeCipherSpec, Cause::Unexpected),
        ),
        (
            "done with a body",
            edited(|flight| flight.messages[3] = message(14, &[0])),
            refused(Step::HelloDone, Cause::Malformed),
        ),
        (
            "a client hello",
            edited(|flight| flight.messages.insert(0, message(1, &[3, 3]))),
            refused(Step::ServerHello, Cause::Unexpected),
        ),
    ]);
}

#[test]
fn hellos_the_client_never_offered_are_refused() {
    let hello_step = Step::ServerHello;
    check(vec![
        (
            "static RSA suite",
            edited(|flight| flight.messages[0] = hello(&[], 0x009C, &GOOD_EXTENSIONS)),
            refused(hello_step, Cause::Suite),
        ),
        (
            "TLS 1.3 suite",
            edited(|flight| flight.messages[0] = hello(&[], 0x1301, &GOOD_EXTENSIONS)),
            refused(hello_step, Cause::Suite),
        ),
        (
            "CBC suite",
            edited(|flight| flight.messages[0] = hello(&[], 0xC013, &GOOD_EXTENSIONS)),
            refused(hello_step, Cause::Suite),
        ),
        ("TLS 1.1", edited(|flight| flight.messages[0][5] = 2), refused(hello_step, Cause::Version)),
        (
            "TLS 1.3 downgraded",
            edited(|flight| flight.messages[0][30..38].copy_from_slice(b"DOWNGRD\x01")),
            refused(hello_step, Cause::Downgrade),
        ),
        (
            "TLS 1.1 downgraded",
            edited(|flight| flight.messages[0][30..38].copy_from_slice(b"DOWNGRD\x00")),
            refused(hello_step, Cause::Downgrade),
        ),
        ("deflate", edited(|flight| flight.messages[0][4 + 37] = 1), refused(hello_step, Cause::Compression)),
        (
            "session id of 33",
            edited(|flight| flight.messages[0] = hello(&[7; 33], 0xC02F, &GOOD_EXTENSIONS)),
            refused(hello_step, Cause::Malformed),
        ),
        (
            "no uncompressed points",
            edited(|flight| flight.messages[0] = hello(&[], 0xC02F, &[0, 11, 0, 2, 1, 1])),
            refused(hello_step, Cause::PointFormat),
        ),
        (
            "supported versions",
            edited(|flight| flight.messages[0] = hello(&[], 0xC02F, &[0, 43, 0, 2, 3, 4])),
            refused(hello_step, Cause::Version),
        ),
        (
            "renegotiated",
            edited(|flight| flight.messages[0] = hello(&[], 0xC02F, &[0xFF, 1, 0, 2, 1, 9])),
            refused(hello_step, Cause::Extension),
        ),
        (
            "RFC 7627 twice",
            edited(|flight| flight.messages[0] = hello(&[], 0xC02F, &[0, 23, 0, 0, 0, 23, 0, 0])),
            refused(hello_step, Cause::Extension),
        ),
        (
            "RFC 7627 with data",
            edited(|flight| flight.messages[0] = hello(&[], 0xC02F, &[0, 23, 0, 1, 0])),
            refused(hello_step, Cause::Malformed),
        ),
        (
            "extensions overrun",
            edited(|flight| flight.messages[0] = hello(&[], 0xC02F, &[0, 23, 0, 9])),
            refused(hello_step, Cause::Malformed),
        ),
        (
            "hello over 4 KiB",
            edited(|flight| {
                flight.messages[0] = hello(&[], 0xC02F, &[&[0x12, 0x34, 0x10, 0][..], &[0; 4096]].concat());
            }),
            refused(hello_step, Cause::TooLarge),
        ),
        (
            "hello cut short",
            edited(|flight| flight.messages[0] = message(2, &[3, 3, 0])),
            refused(hello_step, Cause::Malformed),
        ),
    ]);
}

#[test]
fn key_exchanges_off_the_curve_or_unoffered_are_refused() {
    let step = Step::KeyExchange;
    check(vec![
        ("secp384r1", edited(|flight| flight.messages[2][4 + 2] = 24), refused(step, Cause::Curve)),
        ("x25519", edited(|flight| flight.messages[2][4 + 2] = 29), refused(step, Cause::Curve)),
        ("explicit curve", edited(|flight| flight.messages[2][4] = 1), refused(step, Cause::Curve)),
        (
            "compressed point",
            edited(|flight| {
                flight.messages[2] = exchange_message(&[&[2][..], &own_point(flight)[1..33]].concat(), [4, 1]);
            }),
            refused(step, Cause::Point),
        ),
        (
            "hybrid point",
            edited(|flight| {
                flight.messages[2] = exchange_message(&[&[6][..], &own_point(flight)[1..]].concat(), [4, 1]);
            }),
            refused(step, Cause::Point),
        ),
        (
            "point at infinity",
            edited(|flight| flight.messages[2] = exchange_message(&[0], [4, 1])),
            refused(step, Cause::Point),
        ),
        ("point off the curve", edited(|flight| flight.messages[2][8 + 64] ^= 1), refused(step, Cause::Point)),
        (
            "zero point",
            edited(|flight| flight.messages[2] = exchange_message(&[&[4][..], &[0; 64]].concat(), [4, 1])),
            refused(step, Cause::Point),
        ),
        (
            "unoffered scheme",
            edited(|flight| flight.messages[2] = exchange_message(&own_point(flight), [1, 1])),
            refused(step, Cause::Scheme),
        ),
        (
            "empty signature",
            edited(|flight| {
                let point = own_point(flight);
                flight.messages[2] = message(12, &[&[3, 0, 23, 65][..], &point, &[4, 1, 0, 0]].concat());
            }),
            refused(step, Cause::Malformed),
        ),
        (
            "ecdsa scheme on rsa",
            edited(|flight| flight.messages[2] = exchange_message(&own_point(flight), [4, 3])),
            refused(step, Cause::Scheme),
        ),
        (
            "ecdsa scheme on rsa 256",
            Script {
                edit: |flight| flight.messages[2] = exchange_message(&own_point(flight), [5, 3]),
                ..Script::new(Suite::RsaAes256)
            },
            refused(step, Cause::Scheme),
        ),
        (
            "rsa pkcs1 on ecdsa",
            Script {
                edit: |flight| flight.messages[2] = exchange_message(&own_point(flight), [4, 1]),
                ..Script::new(Suite::EcdsaAes128)
            },
            refused(step, Cause::Scheme),
        ),
        (
            "rsa pss on ecdsa",
            Script {
                edit: |flight| flight.messages[2] = exchange_message(&own_point(flight), [8, 4]),
                ..Script::new(Suite::EcdsaAes256)
            },
            refused(step, Cause::Scheme),
        ),
        (
            "bytes left over",
            edited(|flight| flight.messages[2] = message(12, &[&flight.messages[2][4..], &[0][..]].concat())),
            refused(step, Cause::Malformed),
        ),
        (
            "over 4 KiB",
            edited(|flight| flight.messages[2] = message(12, &vec![3; KEPT_MOST_BYTES + 1])),
            refused(step, Cause::TooLarge),
        ),
    ]);
}

#[test]
fn certificate_messages_out_of_their_bounds_are_refused() {
    let step = Step::Certificate;
    let large = Script {
        framing: Framing::Every(PLAIN_MOST_BYTES),
        ..edited(|flight| flight.messages[1] = message(11, &vec![0; PASSED_MOST_BYTES + 1]))
    };
    let asked = |edit: fn(&mut Flight)| Script { asks_certificate: true, ..edited(edit) };
    check(vec![
        ("list longer", edited(|flight| flight.messages[1][4 + 2] += 1), refused(step, Cause::Malformed)),
        ("empty list", edited(|flight| flight.messages[1] = message(11, &[0, 0, 0])), refused(step, Cause::Malformed)),
        ("entry longer", edited(|flight| flight.messages[1][4 + 5] += 1), refused(step, Cause::Malformed)),
        (
            "empty entry",
            edited(|flight| flight.messages[1] = message(11, &[0, 0, 3, 0, 0, 0])),
            refused(step, Cause::Malformed),
        ),
        ("over 100 KiB", large, refused(step, Cause::TooLarge)),
        (
            "request overrun",
            asked(|flight| flight.messages[3] = message(13, &[2, 1])),
            refused(Step::CertificateRequest, Cause::Malformed),
        ),
        (
            "request empty types",
            asked(|flight| flight.messages[3] = message(13, &[0, 0, 2, 4, 1, 0, 0])),
            refused(Step::CertificateRequest, Cause::Malformed),
        ),
        (
            "request empty schemes",
            asked(|flight| flight.messages[3] = message(13, &[1, 1, 0, 0, 0, 0])),
            refused(Step::CertificateRequest, Cause::Malformed),
        ),
        (
            "request odd schemes",
            asked(|flight| flight.messages[3] = message(13, &[1, 1, 0, 3, 4, 1, 4, 0, 0])),
            refused(Step::CertificateRequest, Cause::Malformed),
        ),
        (
            "request left over",
            asked(|flight| flight.messages[3] = message(13, &[1, 1, 0, 2, 4, 1, 0, 0, 9])),
            refused(Step::CertificateRequest, Cause::Malformed),
        ),
    ]);
}

#[test]
fn a_wrong_or_unopened_finished_ends_the_handshake() {
    let finished = |finished: fn(&mut Vec<u8>)| Script { finished, ..base() };
    let second = |second: fn(&mut Vec<u8>)| Script { second, ..base() };
    let cut = |at| Script { cut: Some(at), ..base() };
    let joined_tail = Script { framing: Framing::Joined, ..edited(|flight| flight.messages.push(vec![20])) };
    check(vec![
        ("wrong verify data", finished(|sent| sent[4] ^= 1), refused(Step::Finished, Cause::Finished)),
        (
            "short verify data",
            finished(|sent| *sent = message(20, &sent[4..15])),
            refused(Step::Finished, Cause::Finished),
        ),
        ("not Finished", finished(|sent| sent[0] = 14), refused(Step::Finished, Cause::Unexpected)),
        (
            "bytes after Finished",
            finished(|sent| sent.extend_from_slice(&[2, 0, 0, 0])),
            refused(Step::Finished, Cause::Unexpected),
        ),
        ("Finished version 3.1", second(|out| out[6 + 2] = 1), refused(Step::Finished, Cause::Version)),
        ("Finished version 3.2", second(|out| out[6 + 2] = 2), refused(Step::Finished, Cause::Version)),
        ("tag changed", second(|out| out[6 + 44] ^= 1), refused(Step::Finished, Cause::Unopened)),
        (
            "change of two bytes",
            second(|out| *out = [&[20, 3, 3, 0, 2, 1, 1][..], &out[6..]].concat()),
            refused(Step::ChangeCipherSpec, Cause::Malformed),
        ),
        ("no change", second(|out| drop(out.drain(..6))), refused(Step::ChangeCipherSpec, Cause::Unexpected)),
        ("bytes after done", joined_tail, refused(Step::HelloDone, Cause::Unexpected)),
        ("cut in a header", cut(3), refused(Step::ServerHello, Cause::Closed)),
        ("cut in the hello", cut(30), refused(Step::ServerHello, Cause::Closed)),
        ("cut between records", cut(5 + 4 + 38 + 2 + 15), refused(Step::Certificate, Cause::Closed)),
    ]);
}

#[test]
fn records_out_of_place_after_finished_break_the_reply() {
    let unopened = Script { second: |out| *out.last_mut().unwrap() ^= 1, ..after(Kind::Data, b"x", 1) };
    check(vec![
        ("fatal alert", after(Kind::Alert, &[2, 80], 1), broke("TLS 1.2 Data: alert 80")),
        ("fatal goodbye", after(Kind::Alert, &[2, 0], 1), broke("TLS 1.2 Data: alert 0")),
        ("change again", after(Kind::ChangeCipherSpec, &[1], 1), broke("TLS 1.2 Data: Unexpected")),
        ("a server hello", after(Kind::Handshake, &[2, 0, 0, 0], 1), broke("TLS 1.2 Data: Unexpected")),
        (
            "split hello request",
            Script { after: vec![(Kind::Handshake, vec![0, 0]), (Kind::Handshake, vec![0, 0])], ..base() },
            broke("TLS 1.2 Data: Unexpected"),
        ),
        ("33 empty records", after(Kind::Data, &[], 33), broke("TLS 1.2 Data: Idle")),
        ("33 warnings", after(Kind::Alert, &[1, 112], 33), broke("TLS 1.2 Data: Idle")),
        ("record unopened", unopened, broke("TLS 1.2 Data: Unopened")),
    ]);
}
