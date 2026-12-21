//! The hellos and the server's key exchange, as bytes.

use std::net::IpAddr;

use super::Cause;
use super::keys::Suite;
use super::messages::CLIENT_HELLO;
use super::record::VERSION;

/// Extension types: RFC 6066, 8422, 5246, 7627, 8446 and 5746.
const SERVER_NAME: u16 = 0;
const SUPPORTED_GROUPS: u16 = 10;
const POINT_FORMATS: u16 = 11;
const SIGNATURE_ALGORITHMS: u16 = 13;
const EXTENDED_MASTER_SECRET: u16 = 23;
const SUPPORTED_VERSIONS: u16 = 43;
const RENEGOTIATION_INFO: u16 = 0xFF01;
/// Extensions a server may answer, in the order of `seen`.
const ANSWERED: [u16; 4] = [SERVER_NAME, POINT_FORMATS, EXTENDED_MASTER_SECRET, RENEGOTIATION_INFO];
/// The one group offered, and how its points are written.
pub const SECP256R1: u16 = 23;
pub const NAMED_CURVE: u8 = 3;
const UNCOMPRESSED_FORMAT: u8 = 0;
const NULL_COMPRESSION: u8 = 0;
const HOST_NAME: u8 = 0;
/// An uncompressed P-256 point: its tag, then both coordinates.
pub const UNCOMPRESSED_TAG: u8 = 4;
pub const POINT_BYTES: usize = 65;
pub const RANDOM_BYTES: usize = 32;
const SESSION_ID_MOST_BYTES: usize = 32;
/// RFC 6066 3: a name's most bytes.
const HOST_NAME_MOST_BYTES: usize = 255;
/// RFC 8446 4.1.3: a downgrading TLS 1.3 server's random ends.
const DOWNGRADE_MARKS: [&[u8; 8]; 2] = [b"DOWNGRD\x01", b"DOWNGRD\x00"];
/// Signature schemes offered, RFC 8446 4.2.3: ECDSA, then RSA.
const ECDSA_SCHEMES: [u16; 3] = [0x0403, 0x0503, 0x0603];
const RSA_SCHEMES: [u16; 6] = [0x0804, 0x0805, 0x0806, 0x0401, 0x0501, 0x0601];

/// Writes a `width`-byte length, then what `put` adds.
fn with_length(out: &mut Vec<u8>, width: usize, put: impl FnOnce(&mut Vec<u8>)) {
    let at = out.len();
    out.resize(at + width, 0);
    put(out);
    let length = (out.len() - at - width) as u32;
    out[at..at + width].copy_from_slice(&length.to_be_bytes()[4 - width..]);
}

fn extension(out: &mut Vec<u8>, kind: u16, put: impl FnOnce(&mut Vec<u8>)) {
    out.extend_from_slice(&kind.to_be_bytes());
    with_length(out, 2, put);
}

/// The name a hello may carry: never an address.
pub fn server_name(host: &str) -> Option<&str> {
    let name = host.strip_suffix('.').unwrap_or(host);
    let bare = name.strip_prefix('[').and_then(|inner| inner.strip_suffix(']')).unwrap_or(name);
    let is_name =
        !name.is_empty() && name.len() <= HOST_NAME_MOST_BYTES && name.is_ascii() && bare.parse::<IpAddr>().is_err();
    is_name.then_some(name)
}

/// The whole ClientHello message for `random` and `host`.
#[optimize(size)]
pub fn client_hello(random: &[u8; RANDOM_BYTES], host: &str) -> Vec<u8> {
    let mut message = vec![CLIENT_HELLO];
    with_length(&mut message, 3, |body| {
        body.extend_from_slice(&VERSION);
        body.extend_from_slice(random);
        // No session to resume, and only the null compression.
        body.push(0);
        with_length(body, 2, |list| Suite::OFFERED.iter().for_each(|suite| list.extend(suite.code().to_be_bytes())));
        body.extend_from_slice(&[1, NULL_COMPRESSION]);
        with_length(body, 2, |extensions| {
            if let Some(name) = server_name(host) {
                extension(extensions, SERVER_NAME, |data| {
                    with_length(data, 2, |list| {
                        list.push(HOST_NAME);
                        with_length(list, 2, |bytes| bytes.extend_from_slice(name.as_bytes()));
                    });
                });
            }
            extension(extensions, SUPPORTED_GROUPS, |data| {
                with_length(data, 2, |list| list.extend(SECP256R1.to_be_bytes()));
            });
            extension(extensions, POINT_FORMATS, |data| with_length(data, 1, |list| list.push(UNCOMPRESSED_FORMAT)));
            extension(extensions, SIGNATURE_ALGORITHMS, |data| {
                with_length(data, 2, |list| {
                    ECDSA_SCHEMES.iter().chain(&RSA_SCHEMES).for_each(|scheme| list.extend(scheme.to_be_bytes()));
                });
            });
            extension(extensions, EXTENDED_MASTER_SECRET, |_| {});
            // RFC 5746: an empty renegotiated_connection.
            extension(extensions, RENEGOTIATION_INFO, |data| data.push(0));
        });
    });
    message
}

/// Reads a message's fields in order; any shortfall is malformed.
pub struct Fields<'a> {
    bytes: &'a [u8],
}

impl<'a> Fields<'a> {
    pub fn new(bytes: &'a [u8]) -> Fields<'a> {
        Fields { bytes }
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8], Cause> {
        let (taken, rest) = self.bytes.split_at_checked(n).ok_or(Cause::Malformed)?;
        self.bytes = rest;
        Ok(taken)
    }

    pub fn u8(&mut self) -> Result<u8, Cause> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16, Cause> {
        let bytes = self.take(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    /// A vector with a one-byte length.
    pub fn short(&mut self) -> Result<&'a [u8], Cause> {
        let length = self.u8()?;
        self.take(usize::from(length))
    }

    /// A vector with a two-byte length.
    pub fn long(&mut self) -> Result<&'a [u8], Cause> {
        let length = self.u16()?;
        self.take(usize::from(length))
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Nothing may follow the last field.
    pub fn end(&self) -> Result<(), Cause> {
        if self.bytes.is_empty() { Ok(()) } else { Err(Cause::Malformed) }
    }
}

/// What the client keeps of the server's hello.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerHello {
    pub random: [u8; RANDOM_BYTES],
    pub suite: Suite,
    /// Whether the server agreed to RFC 7627's master secret.
    pub is_extended: bool,
}

/// Reads a ServerHello's body.
#[optimize(size)]
pub fn server_hello(body: &[u8]) -> Result<ServerHello, Cause> {
    let mut fields = Fields::new(body);
    if fields.take(VERSION.len())? != VERSION {
        return Err(Cause::Version);
    }
    let random: [u8; RANDOM_BYTES] = fields.take(RANDOM_BYTES)?.try_into().map_err(|_| Cause::Malformed)?;
    // A TLS 1.3 server: its refusal had another cause.
    if DOWNGRADE_MARKS.iter().any(|mark| random.ends_with(*mark)) {
        return Err(Cause::Downgrade);
    }
    if fields.short()?.len() > SESSION_ID_MOST_BYTES {
        return Err(Cause::Malformed);
    }
    let suite = Suite::of(fields.u16()?).ok_or(Cause::Suite)?;
    if fields.u8()? != NULL_COMPRESSION {
        return Err(Cause::Compression);
    }
    let mut is_extended = false;
    if !fields.is_empty() {
        let mut extensions = Fields::new(fields.long()?);
        fields.end()?;
        let mut seen = [false; ANSWERED.len()];
        while !extensions.is_empty() {
            let (kind, data) = (extensions.u16()?, extensions.long()?);
            if let Some(at) = ANSWERED.iter().position(|answered| *answered == kind) {
                if seen[at] {
                    return Err(Cause::Extension);
                }
                seen[at] = true;
            }
            is_extended |= answered(kind, data)?;
        }
    }
    Ok(ServerHello { random, suite, is_extended })
}

/// Checks one extension of the hello; true for RFC 7627's.
#[optimize(size)]
fn answered(kind: u16, data: &[u8]) -> Result<bool, Cause> {
    match kind {
        SERVER_NAME | EXTENDED_MASTER_SECRET if !data.is_empty() => Err(Cause::Malformed),
        EXTENDED_MASTER_SECRET => Ok(true),
        RENEGOTIATION_INFO if data != [0] => Err(Cause::Extension),
        POINT_FORMATS => {
            let mut fields = Fields::new(data);
            let formats = fields.short()?;
            fields.end()?;
            if formats.contains(&UNCOMPRESSED_FORMAT) { Ok(false) } else { Err(Cause::PointFormat) }
        }
        SUPPORTED_VERSIONS => Err(Cause::Version),
        // Others unasked for are passed over, as mbed TLS does.
        _ => Ok(false),
    }
}

/// Reads a ServerKeyExchange's body for ECDHE; returns its point.
#[optimize(size)]
pub fn key_exchange(body: &[u8], suite: Suite) -> Result<&[u8], Cause> {
    let mut fields = Fields::new(body);
    if fields.u8()? != NAMED_CURVE || fields.u16()? != SECP256R1 {
        return Err(Cause::Curve);
    }
    let point = fields.short()?;
    if point.len() != POINT_BYTES || point[0] != UNCOMPRESSED_TAG {
        return Err(Cause::Point);
    }
    let scheme = fields.u16()?;
    let allowed: &[u16] = match suite {
        Suite::EcdsaAes128 | Suite::EcdsaAes256 => &ECDSA_SCHEMES,
        Suite::RsaAes128 | Suite::RsaAes256 => &RSA_SCHEMES,
    };
    if !allowed.contains(&scheme) {
        return Err(Cause::Scheme);
    }
    if fields.long()?.is_empty() {
        return Err(Cause::Malformed);
    }
    fields.end()?;
    Ok(point)
}
