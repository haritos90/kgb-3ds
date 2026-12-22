//! A scripted TLS 1.2 server across a socket pair.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::thread;
use std::time::{Duration, Instant};

use p256::ecdh::diffie_hellman;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{NonZeroScalar, PublicKey};
use rand_core::{CryptoRng, RngCore, impls};
use sha2::{Digest, Sha256};

use super::super::keys::{self, Keys, Side, Suite, Transcript};
use super::super::record::{HEADER_BYTES, Kind, Protection};
use super::super::{Broken, Cause, Step, Tls12};
use crate::homebrew::fetch::FetchError;

/// How long either end waits; no case should take it.
pub const PATIENCE: Duration = Duration::from_secs(5);
/// The request the client sends once the handshake is done.
pub const REQUEST: &[u8] = b"GET /file.cia HTTP/1.1\r\nHost: files.example.net\r\n\r\n";
pub const HOST: &str = "files.example.net";

/// Random numbers counted through SHA-256: the same every run.
pub struct Counted(pub u64);

impl RngCore for Counted {
    fn next_u32(&mut self) -> u32 {
        impls::next_u32_via_fill(self)
    }

    fn next_u64(&mut self) -> u64 {
        impls::next_u64_via_fill(self)
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        for part in dest.chunks_mut(32) {
            self.0 += 1;
            part.copy_from_slice(&Sha256::digest(self.0.to_be_bytes())[..part.len()]);
        }
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.fill_bytes(dest);
        Ok(())
    }
}

impl CryptoRng for Counted {}

/// How the first flight's messages are cut into records.
#[derive(Clone, Copy, Debug)]
pub enum Framing {
    /// One record per message.
    Alone,
    /// All in one record.
    Joined,
    /// Records of this many bytes, cutting through messages.
    Every(usize),
}

/// The first flight, before framing; edits change any of it.
pub struct Flight {
    /// Each message whole, from its type byte.
    pub messages: Vec<Vec<u8>>,
    pub framing: Framing,
}

/// What the scripted server does; each case changes one part.
#[derive(Clone)]
pub struct Script {
    pub suite: Suite,
    pub is_extended: bool,
    pub asks_certificate: bool,
    pub framing: Framing,
    /// Records sent whole before the first flight.
    pub before: Vec<Vec<u8>>,
    pub edit: fn(&mut Flight),
    /// Changes the whole Finished message before it is sealed.
    pub finished: fn(&mut Vec<u8>),
    /// Changes the second flight's bytes: ChangeCipherSpec, Finished, `after`.
    pub second: fn(&mut Vec<u8>),
    /// Sends this many bytes of the first flight, then closes.
    pub cut: Option<usize>,
    /// Records sealed and sent after Finished, before any reply.
    pub after: Vec<(Kind, Vec<u8>)>,
    /// The body sent once asked, in records of this size.
    pub reply: Vec<u8>,
    pub reply_record_bytes: usize,
    pub close: Close,
}

/// How the server ends the connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    Notify,
    /// The stream ends between records.
    Quietly,
    /// The stream ends inside a record.
    Cut,
}

impl Script {
    pub fn new(suite: Suite) -> Script {
        Script {
            suite,
            is_extended: true,
            asks_certificate: false,
            framing: Framing::Alone,
            before: Vec::new(),
            edit: |_| {},
            finished: |_| {},
            second: |_| {},
            cut: None,
            after: Vec::new(),
            reply: b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec(),
            reply_record_bytes: 1000,
            close: Close::Notify,
        }
    }
}

/// A record header and body, unprotected.
pub fn plain_record(kind: Kind, body: &[u8]) -> Vec<u8> {
    let [high, low] = (body.len() as u16).to_be_bytes();
    [&[kind.byte(), 3, 3, high, low][..], body].concat()
}

/// A handshake message whole: type, 24-bit length, body.
pub fn message(kind: u8, body: &[u8]) -> Vec<u8> {
    let length = (body.len() as u32).to_be_bytes();
    [&[kind, length[1], length[2], length[3]][..], body].concat()
}

fn read_record(stream: &mut UnixStream) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0; HEADER_BYTES];
    stream.read_exact(&mut head)?;
    let mut body = vec![0; usize::from(u16::from_be_bytes([head[3], head[4]]))];
    stream.read_exact(&mut body)?;
    Ok((head[0], body))
}

fn sealed(protection: &mut Protection, kind: Kind, plain: &[u8]) -> Vec<u8> {
    let mut out = vec![0; plain.len() + 64];
    let length = protection.seal(kind, plain, &mut out).unwrap_or(0);
    out.truncate(length);
    out
}

/// The server's ephemeral key and the flight that carries it.
fn first_flight(script: &Script, random: &mut Counted) -> (NonZeroScalar, [u8; 32], Flight) {
    let secret = NonZeroScalar::random(random);
    let point = PublicKey::from_secret_scalar(&secret).to_encoded_point(false);
    let mut server_random = [0; 32];
    random.fill_bytes(&mut server_random);
    let mut extensions = vec![0xFF, 0x01, 0, 1, 0, 0, 11, 0, 2, 1, 0];
    if script.is_extended {
        extensions.extend_from_slice(&[0, 23, 0, 0]);
    }
    let hello = [&[3, 3][..], &server_random, &[0], &script.suite.code().to_be_bytes(), &[0]].concat();
    let hello = [hello, (extensions.len() as u16).to_be_bytes().to_vec(), extensions].concat();
    let certificate = [&[0, 1, 47, 0, 1, 44][..], &[0x30; 300]].concat();
    let scheme = match script.suite {
        Suite::EcdsaAes128 | Suite::EcdsaAes256 => [4, 3],
        Suite::RsaAes128 | Suite::RsaAes256 => [4, 1],
    };
    let exchange = [&[3, 0, 23, 65][..], point.as_bytes(), &scheme, &[1, 0], &[0x5A; 256]].concat();
    let mut messages = vec![message(2, &hello), message(11, &certificate), message(12, &exchange)];
    if script.asks_certificate {
        messages.push(message(13, &[2, 1, 64, 0, 2, 4, 1, 0, 0]));
    }
    messages.push(message(14, &[]));
    (secret, server_random, Flight { messages, framing: script.framing })
}

/// Sends the flight framed, or `cut` bytes; false if cut.
fn send_flight(stream: &mut UnixStream, before: &[Vec<u8>], flight: &Flight, cut: Option<usize>) -> io::Result<bool> {
    let joined = flight.messages.concat();
    let records: Vec<Vec<u8>> = match flight.framing {
        Framing::Alone => flight.messages.iter().map(|message| plain_record(Kind::Handshake, message)).collect(),
        Framing::Joined => vec![plain_record(Kind::Handshake, &joined)],
        Framing::Every(n) => joined.chunks(n).map(|part| plain_record(Kind::Handshake, part)).collect(),
    };
    let bytes = [before.concat(), records.concat()].concat();
    stream.write_all(&bytes[..cut.unwrap_or(bytes.len()).min(bytes.len())])?;
    Ok(cut.is_none())
}

/// The client's key exchange point and the bytes it hashed.
fn client_flight(stream: &mut UnixStream) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let (_, handshake) = read_record(stream)?;
    let exchange = handshake.windows(5).position(|head| head == [16, 0, 0, 66, 65]).unwrap_or(0);
    let point = handshake.get(exchange + 5..exchange + 70).unwrap_or_default().to_vec();
    let (kind, change) = read_record(stream)?;
    if (kind, change.as_slice()) != (Kind::ChangeCipherSpec.byte(), &[1][..]) {
        return Err(io::Error::other("no ChangeCipherSpec"));
    }
    Ok((point, handshake))
}

/// What the server read: the request, then the client's alerts.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Served {
    pub request: Vec<u8>,
    pub alerts: Vec<Vec<u8>>,
}

/// Plays `script` to its end; what the server read.
pub fn serve(script: &Script, mut stream: UnixStream) -> io::Result<Served> {
    let failed = |text: &str| io::Error::other(text.to_string());
    let (suite, hash) = (script.suite, script.suite.hash());
    let mut transcript = Transcript::default();
    let (_, hello) = read_record(&mut stream)?;
    transcript.update(&hello);
    let client_random = hello.get(6..38).ok_or_else(|| failed("short hello"))?.to_vec();
    let (secret, server_random, mut flight) = first_flight(script, &mut Counted(7));
    (script.edit)(&mut flight);
    flight.messages.iter().for_each(|message| transcript.update(message));
    if !send_flight(&mut stream, &script.before, &flight, script.cut)? {
        return Ok(Served::default());
    }
    let (point, sent) = client_flight(&mut stream)?;
    transcript.update(&sent);
    let client_key = PublicKey::from_sec1_bytes(&point).map_err(|_| failed("client point"))?;
    let shared = diffie_hellman(secret, client_key.as_affine());
    let pre_master = shared.raw_secret_bytes();
    let session_hash = transcript.hash(hash).ok_or_else(|| failed("hash"))?;
    let master = if script.is_extended {
        keys::extended_master_secret(hash, pre_master, session_hash.as_ref())
    } else {
        keys::master_secret(hash, pre_master, &client_random, &server_random)
    };
    let master = master.map_err(|_| failed("master"))?;
    let keys = Keys::expand(suite, &master, &client_random, &server_random).map_err(|_| failed("keys"))?;
    let mut reading = Protection::new(keys.client_key(), keys.client_salt()).map_err(|_| failed("keys"))?;
    let mut writing = Protection::new(keys.server_key(), keys.server_salt()).map_err(|_| failed("keys"))?;
    let (_, mut finished) = read_record(&mut stream)?;
    let opened = reading.open(Kind::Handshake, &mut finished).map_err(|_| failed("client Finished sealed"))?;
    let hashed = transcript.hash(hash).ok_or_else(|| failed("hash"))?;
    let wanted = keys::verify_data(hash, &master, Side::Client, hashed.as_ref());
    if finished[opened.clone()] != [&[20, 0, 0, 12][..], &wanted.unwrap_or_default()].concat() {
        return Err(failed("client Finished wrong"));
    }
    transcript.update(&finished[opened]);
    let hashed = transcript.hash(hash).ok_or_else(|| failed("hash"))?;
    let verify = keys::verify_data(hash, &master, Side::Server, hashed.as_ref());
    let mut server_finished = [&[20, 0, 0, 12][..], &verify.unwrap_or_default()].concat();
    (script.finished)(&mut server_finished);
    let mut out = plain_record(Kind::ChangeCipherSpec, &[1]);
    out.extend(sealed(&mut writing, Kind::Handshake, &server_finished));
    script.after.iter().for_each(|(kind, plain)| out.extend(sealed(&mut writing, *kind, plain)));
    (script.second)(&mut out);
    stream.write_all(&out)?;
    reply(script, &mut stream, &mut reading, &mut writing)
}

/// Reads the request, replies, closes as scripted, then reads alerts.
fn reply(
    script: &Script,
    stream: &mut UnixStream,
    reading: &mut Protection,
    writing: &mut Protection,
) -> io::Result<Served> {
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
        let (kind, mut body) = read_record(stream)?;
        let opened = reading.open(Kind::Data, &mut body).map_err(|_| io::Error::other("request sealed"))?;
        if kind != Kind::Data.byte() {
            return Err(io::Error::other("request kind"));
        }
        request.extend_from_slice(&body[opened]);
    }
    let mut out: Vec<u8> =
        script.reply.chunks(script.reply_record_bytes).flat_map(|part| sealed(writing, Kind::Data, part)).collect();
    match script.close {
        Close::Notify => out.extend(sealed(writing, Kind::Alert, &[1, 0])),
        Close::Quietly => {}
        Close::Cut => out.extend(&sealed(writing, Kind::Data, b"more")[..HEADER_BYTES + 3]),
    }
    stream.write_all(&out)?;
    // A client that read all may have hung up.
    stream.shutdown(Shutdown::Write).ok();
    let mut alerts = Vec::new();
    while let Ok((kind, mut body)) = read_record(stream) {
        if let Ok(opened) = reading.open(Kind::Alert, &mut body).map(|opened| body[opened].to_vec()) {
            alerts.extend((kind == Kind::Alert.byte()).then_some(opened));
        }
    }
    Ok(Served { request, alerts })
}

/// How the client's side ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// The reply read to its end, and the suite.
    Read(Suite, Vec<u8>),
    /// The handshake's step and cause; none for the stream's.
    Refused(Step, Option<Cause>),
    /// Data failed after the handshake, as a fetch reads it.
    Broke(FetchError),
}

/// Runs the client against `script`: both ends, and the time.
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
pub fn exchange(script: &Script) -> (Ended, io::Result<Served>, Duration) {
    let (client, server) = UnixStream::pair().unwrap();
    for end in [&client, &server] {
        end.set_read_timeout(Some(PATIENCE)).unwrap();
        end.set_write_timeout(Some(PATIENCE)).unwrap();
    }
    let script_copy = script.clone();
    let serving = thread::spawn(move || serve(&script_copy, server));
    let started = Instant::now();
    let ended = match Tls12::connect(client, &mut Counted(1), HOST) {
        Ok(mut tls) => {
            let mut body = Vec::new();
            let talked = tls.write_all(REQUEST).and_then(|()| tls.read_to_end(&mut body));
            match talked {
                Ok(_) => Ended::Read(tls.suite(), body),
                Err(error) => Ended::Broke(FetchError::of_io(&error)),
            }
        }
        Err(error) => match error.broken {
            Broken::Protocol(cause) => Ended::Refused(error.step, Some(cause)),
            Broken::Stream(_) => Ended::Refused(error.step, None),
        },
    };
    let elapsed = started.elapsed();
    let served = serving.join().unwrap_or_else(|_| Err(io::Error::other("server panicked")));
    (ended, served, elapsed)
}
