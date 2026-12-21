//! The client's handshake: each state takes one message, in order.

use std::io::{Read, Write};

use p256::ecdh::diffie_hellman;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{NonZeroScalar, PublicKey};
use rand_core::{CryptoRng, RngCore};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use super::hello::{self, POINT_BYTES, RANDOM_BYTES, ServerHello};
use super::keys::{self, Keys, Master, Side, Suite};
use super::messages::{
    CERTIFICATE, CERTIFICATE_REQUEST, CLIENT_KEY_EXCHANGE, FINISHED, HEADER_BYTES, Messages, SERVER_HELLO,
    SERVER_HELLO_DONE, SERVER_KEY_EXCHANGE,
};
use super::record::{Kind, Protection};
use super::{Broken, Cause, Error, Step};

/// Draws for a secret scalar; out-of-range ones are rare.
const SCALAR_TRIES: usize = 8;
/// Bytes of a P-256 scalar.
const SCALAR_BYTES: usize = 32;
/// An empty Certificate, for a server that asks for one.
const NO_CERTIFICATE: [u8; HEADER_BYTES + 3] = [CERTIFICATE, 0, 0, 3, 0, 0, 0];
/// A ClientKeyExchange body's bytes: the point's length, the point.
const KEY_EXCHANGE_BYTES: u8 = 1 + POINT_BYTES as u8;
const VERIFY_BYTES: u8 = keys::VERIFY_BYTES as u8;

/// What the server's first flight settled.
struct Offer {
    hello: ServerHello,
    key: PublicKey,
    /// Whether the server asked for a client certificate.
    is_asked: bool,
}

/// The master secret for Finished, and the server's protection.
struct Agreed {
    master: Master,
    server: Protection,
}

fn at(step: Step) -> impl Fn(Broken) -> Error {
    move |broken| broken.at(step)
}

/// Runs the handshake over `messages`; the suite agreed.
pub fn run<S: Read + Write>(
    messages: &mut Messages<S>,
    random: &mut (impl RngCore + CryptoRng),
    host: &str,
) -> Result<Suite, Error> {
    let mut client_random = [0; RANDOM_BYTES];
    random.try_fill_bytes(&mut client_random).map_err(|_| Broken::from(Cause::Random).at(Step::ClientHello))?;
    let hello = hello::client_hello(&client_random, host);
    messages.transcript.update(&hello);
    let records = &mut messages.records;
    records.send(Kind::Handshake, &hello).and_then(|()| records.flush()).map_err(at(Step::ClientHello))?;
    let offer = offer(messages)?;
    let suite = offer.hello.suite;
    let agreed = flight(messages, random, &client_random, &offer).map_err(at(Step::ClientFlight))?;
    finish(messages, suite, agreed)?;
    Ok(suite)
}

/// Reads the server's flight, ServerHello to ServerHelloDone.
#[optimize(size)]
fn offer<S: Read + Write>(messages: &mut Messages<S>) -> Result<Offer, Error> {
    let header = messages.expect(SERVER_HELLO).map_err(at(Step::ServerHello))?;
    let hello = messages.body(header).and_then(|body| Ok(hello::server_hello(body)?)).map_err(at(Step::ServerHello))?;
    messages.transcript.keep(hello.suite.hash());
    let header = messages.expect(CERTIFICATE).map_err(at(Step::Certificate))?;
    messages.certificates(header).map_err(at(Step::Certificate))?;
    let header = messages.expect(SERVER_KEY_EXCHANGE).map_err(at(Step::KeyExchange))?;
    let body = messages.body(header).map_err(at(Step::KeyExchange))?;
    let key = server_key(body, hello.suite).map_err(|cause| Broken::from(cause).at(Step::KeyExchange))?;
    let mut header = messages.header().map_err(at(Step::HelloDone))?;
    let is_asked = header.kind == CERTIFICATE_REQUEST;
    if is_asked {
        messages.certificate_request(header).map_err(at(Step::CertificateRequest))?;
        header = messages.header().map_err(at(Step::HelloDone))?;
    }
    match header {
        header if header.kind != SERVER_HELLO_DONE => Err(Broken::from(Cause::Unexpected).at(Step::HelloDone)),
        header if header.length > 0 => Err(Broken::from(Cause::Malformed).at(Step::HelloDone)),
        _ if !messages.records.unread().is_empty() => Err(Broken::from(Cause::Unexpected).at(Step::HelloDone)),
        _ => Ok(Offer { hello, key, is_asked }),
    }
}

/// The server's ephemeral key, checked as an uncompressed P-256 point.
#[optimize(size)]
fn server_key(body: &[u8], suite: Suite) -> Result<PublicKey, Cause> {
    let point = hello::key_exchange(body, suite)?;
    PublicKey::from_sec1_bytes(point).map_err(|_| Cause::Point)
}

/// A secret scalar from `random`, wiped when dropped.
#[optimize(size)]
fn secret_scalar(random: &mut (impl RngCore + CryptoRng)) -> Result<Zeroizing<NonZeroScalar>, Cause> {
    for _ in 0..SCALAR_TRIES {
        let mut bytes = Zeroizing::new([0; SCALAR_BYTES]);
        random.try_fill_bytes(bytes.as_mut()).map_err(|_| Cause::Random)?;
        if let Ok(scalar) = NonZeroScalar::try_from(&bytes[..]) {
            return Ok(Zeroizing::new(scalar));
        }
    }
    Err(Cause::Random)
}

/// Sends the client's flight and derives both sides' keys.
#[optimize(size)]
fn flight<S: Read + Write>(
    messages: &mut Messages<S>,
    random: &mut (impl RngCore + CryptoRng),
    client_random: &[u8; RANDOM_BYTES],
    offer: &Offer,
) -> Result<Agreed, Broken> {
    let (suite, server_random) = (offer.hello.suite, &offer.hello.random);
    let hash = suite.hash();
    let secret = secret_scalar(random)?;
    let point = PublicKey::from_secret_scalar(&secret).to_encoded_point(false);
    let scalar: &NonZeroScalar = &secret;
    let shared = diffie_hellman(scalar, offer.key.as_affine());
    drop(secret);
    let mut sent = Vec::with_capacity(NO_CERTIFICATE.len() + HEADER_BYTES + 1 + POINT_BYTES);
    if offer.is_asked {
        sent.extend_from_slice(&NO_CERTIFICATE);
    }
    sent.extend_from_slice(&[CLIENT_KEY_EXCHANGE, 0, 0, KEY_EXCHANGE_BYTES, POINT_BYTES as u8]);
    sent.extend_from_slice(point.as_bytes());
    messages.transcript.update(&sent);
    let session_hash = messages.transcript.hash(hash).ok_or(Cause::Internal)?;
    let pre_master = shared.raw_secret_bytes();
    let master = if offer.hello.is_extended {
        keys::extended_master_secret(hash, pre_master, session_hash.as_ref())?
    } else {
        keys::master_secret(hash, pre_master, client_random, server_random)?
    };
    drop(shared);
    let keys = Keys::expand(suite, &master, client_random, server_random)?;
    let client = Protection::new(keys.client_key(), keys.client_salt())?;
    let server = Protection::new(keys.server_key(), keys.server_salt())?;
    drop(keys);
    let handshake_hash = messages.transcript.hash(hash).ok_or(Cause::Internal)?;
    let verify = keys::verify_data(hash, &master, Side::Client, handshake_hash.as_ref())?;
    let finished = [&[FINISHED, 0, 0, VERIFY_BYTES][..], &verify].concat();
    messages.transcript.update(&finished);
    let records = &mut messages.records;
    records.send(Kind::Handshake, &sent)?;
    records.send(Kind::ChangeCipherSpec, &[1])?;
    records.protect_writes(client);
    records.send(Kind::Handshake, &finished)?;
    records.flush()?;
    Ok(Agreed { master, server })
}

/// Reads the server's ChangeCipherSpec and Finished, checked in constant time.
#[optimize(size)]
fn finish<S: Read + Write>(messages: &mut Messages<S>, suite: Suite, agreed: Agreed) -> Result<(), Error> {
    messages.change_cipher_spec().map_err(at(Step::ChangeCipherSpec))?;
    messages.records.protect_reads(agreed.server);
    let hash = suite.hash();
    let handshake_hash = messages.transcript.hash(hash).ok_or(Cause::Internal);
    let wanted =
        handshake_hash.and_then(|hashed| keys::verify_data(hash, &agreed.master, Side::Server, hashed.as_ref()));
    let wanted = wanted.map_err(|cause| Broken::from(cause).at(Step::Finished))?;
    let header = messages.expect(FINISHED).map_err(at(Step::Finished))?;
    let body = messages.body(header).map_err(at(Step::Finished))?;
    if !bool::from(body.ct_eq(&wanted)) {
        return Err(Broken::from(Cause::Finished).at(Step::Finished));
    }
    if !messages.records.unread().is_empty() {
        return Err(Broken::from(Cause::Unexpected).at(Step::Finished));
    }
    Ok(())
}
