//! Whole handshakes and data both ways against the scripted server.

use super::super::hello::server_name;
use super::super::keys::Suite;
use super::super::messages::PASSED_MOST_BYTES;
use super::super::record::{Kind, PLAIN_MOST_BYTES};
use super::server::{Close, Ended, Framing, PATIENCE, REQUEST, Script, Served, exchange, message, plain_record};
use crate::homebrew::fetch::FetchError;

/// Checks both ends read what the other sent.
fn reads_whole(script: &Script, name: &str) -> Served {
    let (ended, served, elapsed) = exchange(script);
    assert_eq!(ended, Ended::Read(script.suite, script.reply.clone()), "{name}");
    let served = served.unwrap_or_else(|error| panic!("{name}: the server failed: {error}"));
    assert_eq!(served.request, REQUEST, "{name}");
    assert!(elapsed < PATIENCE, "{name} took {elapsed:?}");
    served
}

#[test]
fn every_suite_agrees_with_or_without_the_extended_secret_and_a_request() {
    for suite in Suite::OFFERED {
        for (is_extended, asks_certificate) in [(true, false), (false, false), (true, true), (false, true)] {
            let script = Script { is_extended, asks_certificate, ..Script::new(suite) };
            reads_whole(&script, &format!("{suite:?}, extended {is_extended}, asked {asks_certificate}"));
        }
    }
}

#[test]
fn messages_split_across_records_or_joined_read_alike() {
    for framing in [Framing::Joined, Framing::Every(1), Framing::Every(3), Framing::Every(5), Framing::Every(4096)] {
        let script = Script { framing, asks_certificate: true, ..Script::new(Suite::EcdsaAes256) };
        reads_whole(&script, &format!("{framing:?}"));
    }
}

#[test]
fn long_replies_arrive_whole_in_largest_and_smallest_records() {
    let long: Vec<u8> = (0..300_000_u32).map(|n| (n % 251) as u8).collect();
    let cases = [(Suite::RsaAes128, PLAIN_MOST_BYTES, &long[..]), (Suite::RsaAes256, 1, &long[..3000])];
    for (suite, reply_record_bytes, reply) in cases {
        let script = Script { reply: reply.to_vec(), reply_record_bytes, ..Script::new(suite) };
        reads_whole(&script, &format!("{suite:?} in records of {reply_record_bytes}"));
    }
}

#[test]
fn warnings_empty_records_and_hello_requests_pass_up_to_the_bound() {
    let mut script = Script::new(Suite::RsaAes128);
    script.before = vec![plain_record(Kind::Alert, &[1, 112]); 16];
    script.before.extend(vec![plain_record(Kind::Handshake, &[0, 0, 0, 0]); 16]);
    script.after = vec![(Kind::Data, Vec::new()); 31];
    script.after.push((Kind::Alert, vec![1, 112]));
    reads_whole(&script, "32 of each");
}

#[test]
fn a_renegotiation_request_is_refused_and_the_reply_still_arrives() {
    let script = Script { after: vec![(Kind::Handshake, vec![0, 0, 0, 0])], ..Script::new(Suite::EcdsaAes128) };
    let served = reads_whole(&script, "refused");
    assert_eq!(served.alerts, [[1, 100]], "a no_renegotiation warning");
}

#[test]
fn unknown_extensions_in_the_hello_are_passed_over() {
    let mut script = Script::new(Suite::RsaAes256);
    script.edit = |flight| {
        let hello = &flight.messages[0];
        let extensions = [&hello[4 + 40..], &[0x12, 0x34, 0, 2, 7, 7][..]].concat();
        let body = [&hello[4..4 + 38], &(extensions.len() as u16).to_be_bytes(), &extensions].concat();
        flight.messages[0] = message(2, &body);
    };
    reads_whole(&script, "unknown extension");
}

#[test]
fn a_reply_ending_without_goodbye_ends_and_a_cut_record_fails() {
    let quietly = Script { close: Close::Quietly, ..Script::new(Suite::RsaAes128) };
    reads_whole(&quietly, "quietly");
    let cut = Script { close: Close::Cut, ..Script::new(Suite::RsaAes128) };
    let (ended, _, elapsed) = exchange(&cut);
    assert_eq!(ended, Ended::Broke(FetchError::Lost(crate::failure::Failure::ConnectionClosed.into())));
    assert!(elapsed < PATIENCE);
}

#[test]
fn a_certificate_list_at_its_bound_passes_in_many_records() {
    let mut script = Script { framing: Framing::Every(PLAIN_MOST_BYTES), ..Script::new(Suite::RsaAes128) };
    script.edit = |flight| {
        let lengths = [1, 0x8F, 0xFD, 1, 0x8F, 0xFA];
        flight.messages[1] = message(11, &[&lengths[..], &vec![0x30; PASSED_MOST_BYTES - lengths.len()]].concat());
    };
    reads_whole(&script, "100 KiB of certificates");
}

#[test]
fn server_name_omits_addresses_and_non_ascii_names() {
    assert_eq!(server_name("files.example.net"), Some("files.example.net"));
    assert_eq!(server_name("files.example.net."), Some("files.example.net"));
    for omitted in ["", ".", "192.168.1.20", "192.168.1.20.", "::1", "[::1]", "café.example.net"] {
        assert_eq!(server_name(omitted), None, "{omitted:?}");
    }
}
