//! The key schedule and record protection against the oracles' answers.

use zeroize::Zeroizing;

use super::super::Cause;
use super::super::keys::{
    Hash, Keys, Side, Suite, Transcript, extended_master_secret, master_secret, prf, verify_data,
};
use super::super::record::{HEADER_BYTES, Kind, Protection};
use super::vectors::*;

/// The request the script sealed, sent after Finished.
const REQUEST: &[u8] = b"GET /file.cia HTTP/1.1\r\nHost: 192.168.1.20\r\n\r\n";
/// The sequence number the script sealed the server's reply under.
const LATE_NUMBER: u64 = 0x0102_0304_0506_0708;

#[test]
fn the_prf_gives_both_oracles_answers_and_the_published_one() {
    let mut out = [0; 100];
    prf(Hash::Sha256, &PRF_SECRET, PRF_LABEL, &[&PRF_SEED], &mut out).unwrap();
    assert_eq!(out, PRF_SHA256);
    let mut out = [0; 148];
    prf(Hash::Sha384, &PRF_SECRET, PRF_LABEL, &[&PRF_SEED], &mut out).unwrap();
    assert_eq!(out, PRF_SHA384);
    let mut out = [0; 100];
    prf(Hash::Sha256, &PUBLISHED_SECRET, b"test label", &[&PUBLISHED_SEED], &mut out).unwrap();
    assert_eq!(out, PUBLISHED_SHA256);
    // Seeds in parts read as one.
    let mut out = [0; 100];
    prf(Hash::Sha256, &PRF_SECRET, PRF_LABEL, &[&PRF_SEED[..5], &[], &PRF_SEED[5..]], &mut out).unwrap();
    assert_eq!(out, PRF_SHA256);
}

#[test]
fn master_secrets_classic_and_extended_match() {
    let cases = [
        (Hash::Sha256, MASTER_SHA256, &SESSION_HASH_SHA256[..], EXTENDED_MASTER_SHA256),
        (Hash::Sha384, MASTER_SHA384, &SESSION_HASH_SHA384[..], EXTENDED_MASTER_SHA384),
    ];
    for (hash, classic, session_hash, extended) in cases {
        assert_eq!(*master_secret(hash, &PRE_MASTER, &CLIENT_RANDOM, &SERVER_RANDOM).unwrap(), classic, "{hash:?}");
        assert_eq!(*extended_master_secret(hash, &PRE_MASTER, session_hash).unwrap(), extended, "{hash:?}");
    }
}

#[test]
fn finished_values_match_for_both_sides() {
    let cases = [
        (Hash::Sha256, EXTENDED_MASTER_SHA256, &TRANSCRIPT_SHA256[..], CLIENT_FINISHED_SHA256, SERVER_FINISHED_SHA256),
        (Hash::Sha384, EXTENDED_MASTER_SHA384, &TRANSCRIPT_SHA384[..], CLIENT_FINISHED_SHA384, SERVER_FINISHED_SHA384),
    ];
    for (hash, master, transcript, client, server) in cases {
        let master = Zeroizing::new(master);
        assert_eq!(verify_data(hash, &master, Side::Client, transcript).unwrap(), client, "{hash:?}");
        assert_eq!(verify_data(hash, &master, Side::Server, transcript).unwrap(), server, "{hash:?}");
    }
}

/// The keys the script expanded for `suite`.
fn keys(suite: Suite) -> Keys {
    let session_hash: &[u8] = if suite.hash() == Hash::Sha256 { &SESSION_HASH_SHA256 } else { &SESSION_HASH_SHA384 };
    let master = extended_master_secret(suite.hash(), &PRE_MASTER, session_hash).unwrap();
    Keys::expand(suite, &master, &CLIENT_RANDOM, &SERVER_RANDOM).unwrap()
}

#[test]
fn key_blocks_split_into_keys_and_salts() {
    for (suite, block) in [(Suite::RsaAes128, &KEY_BLOCK_SHA256[..]), (Suite::EcdsaAes256, &KEY_BLOCK_SHA384[..])] {
        let keys = keys(suite);
        assert_eq!(keys.client_key().len(), suite.key_bytes());
        assert_eq!([keys.client_key(), keys.server_key(), keys.client_salt(), keys.server_salt()].concat(), block);
    }
}

/// One suite's records, as the script sealed them.
struct Sealed {
    suite: Suite,
    client_finished: [u8; 12],
    finished_record: &'static [u8],
    data_record: &'static [u8],
    reply: &'static [u8],
    reply_record: &'static [u8],
    empty_record: &'static [u8],
}

const SEALED: [Sealed; 2] = [
    Sealed {
        suite: Suite::RsaAes128,
        client_finished: CLIENT_FINISHED_SHA256,
        finished_record: &CLIENT_FINISHED_RECORD_SHA256,
        data_record: &CLIENT_DATA_RECORD_SHA256,
        reply: &SERVER_REPLY_SHA256,
        reply_record: &SERVER_DATA_RECORD_SHA256,
        empty_record: &SERVER_EMPTY_RECORD_SHA256,
    },
    Sealed {
        suite: Suite::RsaAes256,
        client_finished: CLIENT_FINISHED_SHA384,
        finished_record: &CLIENT_FINISHED_RECORD_SHA384,
        data_record: &CLIENT_DATA_RECORD_SHA384,
        reply: &SERVER_REPLY_SHA384,
        reply_record: &SERVER_DATA_RECORD_SHA384,
        empty_record: &SERVER_EMPTY_RECORD_SHA384,
    },
];

#[test]
fn records_seal_as_the_oracles_seal_them() {
    for sealed in SEALED {
        let keys = keys(sealed.suite);
        let mut client = Protection::new(keys.client_key(), keys.client_salt()).unwrap();
        let mut out = [0; 128];
        let finished = [&[20, 0, 0, 12][..], &sealed.client_finished].concat();
        let length = client.seal(Kind::Handshake, &finished, &mut out).unwrap();
        assert_eq!(&out[..length], sealed.finished_record, "{:?}", sealed.suite);
        let length = client.seal(Kind::Data, REQUEST, &mut out).unwrap();
        assert_eq!(&out[..length], sealed.data_record, "{:?}", sealed.suite);
    }
}

#[test]
fn records_the_oracles_sealed_open() {
    for sealed in SEALED {
        let keys = keys(sealed.suite);
        let mut server = Protection::new(keys.server_key(), keys.server_salt()).unwrap().at(LATE_NUMBER);
        let mut body = sealed.reply_record[HEADER_BYTES..].to_vec();
        let plain = server.open(Kind::Data, &mut body).unwrap();
        assert_eq!(&body[plain], sealed.reply, "{:?}", sealed.suite);
        let mut server = Protection::new(keys.server_key(), keys.server_salt()).unwrap().at(2);
        let mut body = sealed.empty_record[HEADER_BYTES..].to_vec();
        assert!(server.open(Kind::Data, &mut body).unwrap().is_empty(), "{:?}", sealed.suite);
    }
}

#[test]
fn a_record_changed_anywhere_or_misplaced_fails_to_open() {
    let sealed = &SEALED[0];
    let keys = keys(sealed.suite);
    let server = || Protection::new(keys.server_key(), keys.server_salt()).unwrap().at(LATE_NUMBER);
    for at in HEADER_BYTES..sealed.reply_record.len() {
        let mut body = sealed.reply_record[HEADER_BYTES..].to_vec();
        body[at - HEADER_BYTES] ^= 0x01;
        assert_eq!(server().open(Kind::Data, &mut body), Err(Cause::Unopened), "byte {at}");
    }
    let mut body = sealed.reply_record[HEADER_BYTES..].to_vec();
    assert_eq!(server().open(Kind::Handshake, &mut body), Err(Cause::Unopened), "another kind");
    let mut body = sealed.reply_record[HEADER_BYTES..].to_vec();
    let mut early = Protection::new(keys.server_key(), keys.server_salt()).unwrap().at(LATE_NUMBER - 1);
    assert_eq!(early.open(Kind::Data, &mut body), Err(Cause::Unopened), "another number");
    let mut short = [0; 23];
    assert_eq!(server().open(Kind::Data, &mut short), Err(Cause::Malformed), "shorter than nonce and tag");
}

#[test]
fn sequence_numbers_end_rather_than_wrap() {
    let mut out = [0; 64];
    let mut writing = Protection::new(&[7; 16], &[1; 4]).unwrap().at(u64::MAX);
    let last = writing.seal(Kind::Data, b"last", &mut out).unwrap();
    assert_eq!(out[HEADER_BYTES..HEADER_BYTES + 8], u64::MAX.to_be_bytes());
    assert_eq!(writing.seal(Kind::Data, b"one more", &mut out), Err(Cause::Exhausted));
    let mut sealed = out[..last].to_vec();
    let mut reading = Protection::new(&[7; 16], &[1; 4]).unwrap().at(u64::MAX);
    assert!(reading.open(Kind::Data, &mut sealed[HEADER_BYTES..]).is_ok());
    let mut again = out[HEADER_BYTES..last].to_vec();
    assert_eq!(reading.open(Kind::Data, &mut again), Err(Cause::Exhausted));
}

#[test]
fn the_transcript_keeps_one_hash_once_chosen() {
    let mut transcript = Transcript::default();
    transcript.update(b"client hello");
    let both = transcript.clone();
    transcript.update(b" and more");
    transcript.keep(Hash::Sha384);
    assert!(transcript.hash(Hash::Sha256).is_none());
    let mut whole = both;
    whole.update(b" and more");
    assert_eq!(transcript.hash(Hash::Sha384), whole.hash(Hash::Sha384));
    assert_eq!(whole.hash(Hash::Sha384).unwrap().as_ref().len(), 48);
    assert_eq!(whole.hash(Hash::Sha256).unwrap().as_ref().len(), 32);
}
