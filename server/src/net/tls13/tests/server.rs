//! A scripted TLS 1.3 server, run on the client's thread.

use std::cell::RefCell;
use std::rc::Rc;

use aes_gcm::aead::AeadInPlace;
use aes_gcm::{Aes128Gcm, KeyInit, Nonce, Tag};
use embedded_io::{ErrorKind, ErrorType, Read, Write};
use hmac::{Hmac, Mac};
use p256::ecdh::diffie_hellman;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use sha2::{Digest, Sha256};

use crate::x509::Hash;
use crate::x509::tests::build::TestKey;
use crate::x509::tests::content;

const HANDSHAKE: u8 = 0x16;
pub const APPLICATION_DATA: u8 = 0x17;
pub const ALERT: u8 = 0x15;
const HEADER_BYTES: usize = 5;
const TAG_BYTES: usize = 16;
/// Handshake message types.
const SERVER_HELLO: u8 = 2;
const ENCRYPTED_EXTENSIONS: u8 = 8;
const CERTIFICATE: u8 = 11;
pub const CERTIFICATE_REQUEST: u8 = 13;
const CERTIFICATE_VERIFY: u8 = 15;
pub const FINISHED: u8 = 20;
pub const KEY_UPDATE: u8 = 24;
/// Extensions and their values.
const SERVER_NAME: u16 = 0x0000;
const KEY_SHARE: u16 = 0x0033;
const SUPPORTED_VERSIONS: u16 = 0x002B;
const SECP256R1: u16 = 0x0017;
const TLS13: u16 = 0x0304;
const AES_128_GCM_SHA256: u16 = 0x1301;
const ECDSA_P256_SHA256: u16 = 0x0403;
/// The alert that ends a connection in order.
const GOODBYE: [u8; 2] = [1, 0];
/// HTTP's answer once the handshake is done.
pub const OK_REPLY: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello";

/// One step of the server's encrypted flight, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Extensions,
    /// The chain, with this request context.
    Certificate(&'static [u8]),
    /// CertificateVerify over the transcript so far.
    Verify,
    /// CertificateVerify over the transcript before the last message.
    VerifyStale,
    Finished,
    /// Finished with its first byte changed.
    FinishedWrong,
    /// Ends a record; the next step starts another.
    Cut,
    /// A record that opens to nothing, not even its type.
    Empty,
}

/// What a well-behaved server sends.
pub const PROOF: [Step; 4] = [Step::Extensions, Step::Certificate(&[]), Step::Verify, Step::Finished];

/// What the scripted server sends.
pub struct Script {
    /// The chain, leaf first.
    pub chain: Vec<Vec<u8>>,
    /// Signs CertificateVerify, as ECDSA P-256 with SHA-256.
    pub signer: TestKey,
    pub steps: Vec<Step>,
    /// What records after the flight open to, before the reply.
    pub after: Vec<Vec<u8>>,
    /// Application data sent after the flight.
    pub reply: Vec<u8>,
    /// Says goodbye after the reply; else the stream just ends.
    pub is_polite: bool,
    /// An alert's description sent in place of the server's hello.
    pub refuses: Option<u8>,
}

impl Script {
    pub fn new(chain: Vec<Vec<u8>>, signer: TestKey) -> Script {
        let (steps, after, reply) = (PROOF.to_vec(), Vec::new(), OK_REPLY.to_vec());
        Script { chain, signer, steps, after, reply, is_polite: false, refuses: None }
    }

    /// Sends a handshake message of `kind` after the handshake.
    pub fn after(mut self, kind: u8, body: &[u8]) -> Script {
        self.after.push([&message(kind, body)[..], &[HANDSHAKE]].concat());
        self
    }

    /// Sends a record that opens to nothing after the handshake.
    pub fn empty_after(mut self) -> Script {
        self.after.push(Vec::new());
        self
    }

    pub fn reply(mut self, reply: &[u8]) -> Script {
        self.reply = reply.to_vec();
        self
    }

    pub fn steps(mut self, steps: &[Step]) -> Script {
        self.steps = steps.to_vec();
        self
    }
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).unwrap();
    parts.iter().for_each(|part| mac.update(part));
    mac.finalize().into_bytes().to_vec()
}

/// HKDF-Expand-Label, RFC 8446 section 7.1, for outputs of one block.
fn expand(secret: &[u8], label: &str, context: &[u8], length: usize) -> Vec<u8> {
    let label = format!("tls13 {label}");
    let mut info = (length as u16).to_be_bytes().to_vec();
    info.push(label.len() as u8);
    info.extend_from_slice(label.as_bytes());
    info.push(context.len() as u8);
    info.extend_from_slice(context);
    hmac(secret, &[&info, &[1]])[..length].to_vec()
}

/// A traffic key and IV, counting the records sealed.
#[derive(Clone)]
struct Keys {
    cipher: Aes128Gcm,
    iv: Vec<u8>,
    sequence: u64,
}

impl Keys {
    fn of(secret: &[u8]) -> Keys {
        let cipher = Aes128Gcm::new_from_slice(&expand(secret, "key", &[], 16)).unwrap();
        Keys { cipher, iv: expand(secret, "iv", &[], 12), sequence: 0 }
    }

    fn nonce(&mut self) -> Vec<u8> {
        let mut nonce = self.iv.clone();
        nonce[4..].iter_mut().zip(self.sequence.to_be_bytes()).for_each(|(byte, count)| *byte ^= count);
        self.sequence += 1;
        nonce
    }

    fn seal(&mut self, kind: u8, content: &[u8]) -> Vec<u8> {
        self.seal_inner([content, &[kind]].concat())
    }

    /// Seals `inner` as it is, its type included.
    fn seal_inner(&mut self, mut inner: Vec<u8>) -> Vec<u8> {
        let header = record_header(APPLICATION_DATA, inner.len() + TAG_BYTES);
        let nonce = self.nonce();
        let tag = self.cipher.encrypt_in_place_detached(Nonce::from_slice(&nonce), &header, &mut inner).unwrap();
        [&header[..], &inner, &tag].concat()
    }

    /// A record's inner type and content; none if it fails.
    fn open(&mut self, record: &[u8]) -> Option<(u8, Vec<u8>)> {
        let (header, body) = record.split_at(HEADER_BYTES);
        let (sealed, tag) = body.split_at(body.len().checked_sub(TAG_BYTES)?);
        let mut inner = sealed.to_vec();
        let nonce = self.nonce();
        let tag = Tag::from_slice(tag);
        self.cipher.decrypt_in_place_detached(Nonce::from_slice(&nonce), header, &mut inner, tag).ok()?;
        let kind = inner.pop()?;
        Some((kind, inner))
    }
}

fn record_header(kind: u8, length: usize) -> [u8; HEADER_BYTES] {
    let [high, low] = (length as u16).to_be_bytes();
    [kind, 0x03, 0x03, high, low]
}

fn message(kind: u8, body: &[u8]) -> Vec<u8> {
    let length = (body.len() as u32).to_be_bytes();
    [&[kind][..], &length[1..], body].concat()
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

/// What the server reads in the client's hello.
struct Hello {
    message: Vec<u8>,
    session: Vec<u8>,
    share: Vec<u8>,
    host: Option<String>,
}

impl Hello {
    fn read(said: &[u8]) -> Hello {
        let message = said[HEADER_BYTES..][..usize::from(u16_at(said, 3))].to_vec();
        let body = &message[4..];
        let session_at = 2 + 32;
        let session = body[session_at + 1..][..usize::from(body[session_at])].to_vec();
        let mut at = session_at + 1 + session.len();
        at += 2 + usize::from(u16_at(body, at));
        at += 1 + usize::from(body[at]);
        let end = at + 2 + usize::from(u16_at(body, at));
        at += 2;
        let (mut share, mut host) = (Vec::new(), None);
        while at < end {
            let (kind, length) = (u16_at(body, at), usize::from(u16_at(body, at + 2)));
            let value = &body[at + 4..at + 4 + length];
            match kind {
                KEY_SHARE => share = shares(value),
                SERVER_NAME => host = Some(String::from_utf8(value[5..].to_vec()).unwrap()),
                _ => {}
            }
            at += 4 + length;
        }
        Hello { message, session, share, host }
    }
}

/// The client's P-256 share in a key_share list.
fn shares(value: &[u8]) -> Vec<u8> {
    let mut at = 2;
    while at < value.len() {
        let length = usize::from(u16_at(value, at + 2));
        if u16_at(value, at) == SECP256R1 {
            return value[at + 4..at + 4 + length].to_vec();
        }
        at += 4 + length;
    }
    panic!("no P-256 share")
}

/// The server's half of one connection, once the hello came.
struct Answered {
    heard: Vec<u8>,
    client_handshake: Keys,
    client_traffic: Keys,
    host: Option<String>,
}

fn answer(script: &Script, hello: &Hello) -> Answered {
    if let Some(description) = script.refuses {
        let heard = [&record_header(ALERT, 2)[..], &[2, description]].concat();
        let keys = Keys::of(&[0; 32]);
        return Answered { heard, client_handshake: keys.clone(), client_traffic: keys, host: hello.host.clone() };
    }
    let secret = SecretKey::from_slice(&[0x42; 32]).unwrap();
    let client = PublicKey::from_sec1_bytes(&hello.share).unwrap();
    let shared = diffie_hellman(secret.to_nonzero_scalar(), client.as_affine());
    let mut extensions = Vec::new();
    extensions.extend_from_slice(&SUPPORTED_VERSIONS.to_be_bytes());
    extensions.extend_from_slice(&2_u16.to_be_bytes());
    extensions.extend_from_slice(&TLS13.to_be_bytes());
    let point = secret.public_key().to_encoded_point(false);
    extensions.extend_from_slice(&KEY_SHARE.to_be_bytes());
    extensions.extend_from_slice(&((4 + point.len()) as u16).to_be_bytes());
    extensions.extend_from_slice(&SECP256R1.to_be_bytes());
    extensions.extend_from_slice(&(point.len() as u16).to_be_bytes());
    extensions.extend_from_slice(point.as_bytes());
    let mut body = vec![0x03, 0x03];
    body.extend_from_slice(&[0x24; 32]);
    body.push(hello.session.len() as u8);
    body.extend_from_slice(&hello.session);
    body.extend_from_slice(&AES_128_GCM_SHA256.to_be_bytes());
    body.push(0);
    body.extend_from_slice(&(extensions.len() as u16).to_be_bytes());
    body.extend_from_slice(&extensions);
    let server_hello = message(SERVER_HELLO, &body);
    let mut heard = [&record_header(HANDSHAKE, server_hello.len())[..], &server_hello].concat();
    let mut transcript = [hello.message.as_slice(), &server_hello].concat();

    let empty = Sha256::digest(b"");
    let early = hmac(&[0; 32], &[&[0; 32]]);
    let handshake = hmac(&expand(&early, "derived", &empty, 32), &[shared.raw_secret_bytes().as_slice()]);
    let hashed = Sha256::digest(&transcript);
    let server_secret = expand(&handshake, "s hs traffic", &hashed, 32);
    let client_secret = expand(&handshake, "c hs traffic", &hashed, 32);
    let mut server_keys = Keys::of(&server_secret);
    let mut record = Vec::new();
    let (mut last, mut through_finished) = (0, None);
    for step in &script.steps {
        let sent = match step {
            Step::Extensions => message(ENCRYPTED_EXTENSIONS, &[0, 0]),
            Step::Certificate(context) => certificate(context, &script.chain),
            Step::Verify => verify(&script.signer, &transcript),
            Step::VerifyStale => verify(&script.signer, &transcript[..last]),
            Step::Finished | Step::FinishedWrong => {
                let key = expand(&server_secret, "finished", &[], 32);
                let mut mac = hmac(&key, &[Sha256::digest(&transcript).as_slice()]);
                mac[0] ^= u8::from(*step == Step::FinishedWrong);
                message(FINISHED, &mac)
            }
            Step::Cut => {
                heard.extend(server_keys.seal(HANDSHAKE, &record));
                record.clear();
                continue;
            }
            Step::Empty => {
                heard.extend(server_keys.seal_inner(Vec::new()));
                continue;
            }
        };
        last = transcript.len();
        transcript.extend_from_slice(&sent);
        record.extend(sent);
        if *step == Step::Finished {
            through_finished.get_or_insert(transcript.len());
        }
    }
    if !record.is_empty() {
        heard.extend(server_keys.seal(HANDSHAKE, &record));
    }
    let master = hmac(&expand(&handshake, "derived", &empty, 32), &[&[0; 32]]);
    // Traffic keys follow the transcript through Finished, not past it.
    let hashed = Sha256::digest(&transcript[..through_finished.unwrap_or(transcript.len())]);
    let mut server_traffic = Keys::of(&expand(&master, "s ap traffic", &hashed, 32));
    let client_traffic = Keys::of(&expand(&master, "c ap traffic", &hashed, 32));
    for inner in &script.after {
        heard.extend(server_traffic.seal_inner(inner.clone()));
    }
    heard.extend(server_traffic.seal(APPLICATION_DATA, &script.reply));
    if script.is_polite {
        heard.extend(server_traffic.seal(ALERT, &GOODBYE));
    }
    Answered { heard, client_handshake: Keys::of(&client_secret), client_traffic, host: hello.host.clone() }
}

fn certificate(context: &[u8], chain: &[Vec<u8>]) -> Vec<u8> {
    let mut entries = Vec::new();
    for certificate in chain {
        entries.extend_from_slice(&(certificate.len() as u32).to_be_bytes()[1..]);
        entries.extend_from_slice(certificate);
        entries.extend_from_slice(&[0, 0]);
    }
    let mut body = vec![context.len() as u8];
    body.extend_from_slice(context);
    body.extend_from_slice(&(entries.len() as u32).to_be_bytes()[1..]);
    body.extend(entries);
    message(CERTIFICATE, &body)
}

fn verify(signer: &TestKey, transcript: &[u8]) -> Vec<u8> {
    let signature = signer.sign(&content(&Sha256::digest(transcript)), Hash::Sha256);
    let mut body = ECDSA_P256_SHA256.to_be_bytes().to_vec();
    body.extend_from_slice(&(signature.len() as u16).to_be_bytes());
    body.extend(signature);
    message(CERTIFICATE_VERIFY, &body)
}

/// The client's socket: said bytes kept, the script answering.
pub struct Wire {
    script: Script,
    pub said: Vec<u8>,
    answered: Option<Answered>,
    read: usize,
    /// Where each hello's name is kept, past the wire's life.
    names: Rc<RefCell<Vec<String>>>,
}

impl Wire {
    pub fn new(script: Script) -> Wire {
        Wire::noting(script, Rc::default())
    }

    pub fn noting(script: Script, names: Rc<RefCell<Vec<String>>>) -> Wire {
        Wire { script, said: Vec::new(), answered: None, read: 0, names }
    }

    /// The name the client's hello asked for.
    pub fn host(&self) -> Option<&str> {
        self.answered.as_ref().and_then(|answered| answered.host.as_deref())
    }

    /// The client's records after its hello, opened: type, content.
    pub fn client_records(&self) -> Vec<(u8, Vec<u8>)> {
        let Some(answered) = self.answered.as_ref() else { return Vec::new() };
        let (mut handshake, mut traffic) = (answered.client_handshake.clone(), answered.client_traffic.clone());
        let mut records = Vec::new();
        let mut is_finished = false;
        let mut at = HEADER_BYTES + usize::from(u16_at(&self.said, 3));
        while at + HEADER_BYTES <= self.said.len() {
            let end = at + HEADER_BYTES + usize::from(u16_at(&self.said, at + 3));
            let record = &self.said[at..end];
            at = end;
            if record[0] != APPLICATION_DATA {
                records.push((record[0], record[HEADER_BYTES..].to_vec()));
                continue;
            }
            let keys = if is_finished { &mut traffic } else { &mut handshake };
            let opened = keys.open(record).expect("a client record that opens");
            is_finished |= opened.0 == HANDSHAKE && opened.1.first() == Some(&FINISHED);
            records.push(opened);
        }
        records
    }
}

impl ErrorType for Wire {
    type Error = ErrorKind;
}

impl Read for Wire {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, ErrorKind> {
        if self.answered.is_none() {
            let hello = Hello::read(&self.said);
            self.names.borrow_mut().push(hello.host.clone().unwrap_or_default());
            self.answered = Some(answer(&self.script, &hello));
        }
        let heard = self.answered.as_ref().map_or(&[][..], |answered| &answered.heard[self.read..]);
        let length = buffer.len().min(heard.len());
        buffer[..length].copy_from_slice(&heard[..length]);
        self.read += length;
        Ok(length)
    }
}

impl Write for Wire {
    fn write(&mut self, buffer: &[u8]) -> Result<usize, ErrorKind> {
        self.said.extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> Result<(), ErrorKind> {
        Ok(())
    }
}
