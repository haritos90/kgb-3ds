//! One certificate, read where it lies: what the rules need.

use der::Decode;
use der::asn1::{GeneralizedTime, UtcTime};

use super::cursor::{
    self, BIT_STRING, BOOLEAN, Cursor, EXPLICIT_0, EXPLICIT_3, Element, GENERALIZED_TIME, IMPLICIT_1, IMPLICIT_2,
    INTEGER, OBJECT_ID, OCTET_STRING, SEQUENCE, UTC_TIME,
};
use super::key::{PublicKey, Scheme};
use super::refusal::{MALFORMED, Refusal, TOO_LARGE, Unsupported};
use super::{CERT_BYTES_MAX, EXTENSIONS_MAX, NAMES_MAX};

/// The version field of a v3 certificate: INTEGER 2.
const VERSION_3: &[u8] = &[0x02, 0x01, 0x02];
/// Identifiers of the extensions the rules read.
const BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1D, 0x13];
const KEY_USAGE: &[u8] = &[0x55, 0x1D, 0x0F];
const EXTENDED_KEY_USAGE: &[u8] = &[0x55, 0x1D, 0x25];
const SUBJECT_ALT_NAME: &[u8] = &[0x55, 0x1D, 0x11];
const NAME_CONSTRAINTS: &[u8] = &[0x55, 0x1D, 0x1E];
/// The extended key usage of TLS servers.
const SERVER_AUTH: &[u8] = &[0x2B, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01];
/// Key usage names nine bits, so two bytes at most.
const KEY_USAGE_BYTES: usize = 2;
const BYTE_BITS: u8 = 8;

/// A certificate's fields, borrowed from its DER.
pub(super) struct Certificate<'a> {
    /// The signed part, tag and length included.
    pub signed: &'a [u8],
    pub scheme: Scheme,
    pub signature: &'a [u8],
    /// Names, tag and length included, compared byte for byte.
    pub issuer: &'a [u8],
    pub subject: &'a [u8],
    /// Seconds since 1970 of the last valid moment.
    pub not_after: u64,
    pub key: PublicKey<'a>,
    /// The whole SubjectPublicKeyInfo the key came from.
    pub key_info: &'a [u8],
    pub extensions: Extensions<'a>,
}

/// The extensions the rules read; absent ones stay `None`.
#[derive(Default)]
pub(super) struct Extensions<'a> {
    pub basic_constraints: Option<BasicConstraints>,
    pub key_usage: Option<KeyUsage>,
    /// Whether the extended key usage names TLS servers.
    pub is_for_servers: Option<bool>,
    /// The subject's alternative names: a GeneralNames' contents.
    pub names: Option<&'a [u8]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BasicConstraints {
    pub is_authority: bool,
    pub path_length: Option<u32>,
}

/// Key usage bits, the first named in the top bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct KeyUsage(u16);

/// The key usages the rules ask about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Usage {
    DigitalSignature,
    KeyCertSign,
}

impl KeyUsage {
    #[optimize(size)]
    pub fn allows(self, usage: Usage) -> bool {
        let bit = match usage {
            Usage::DigitalSignature => 0x8000,
            Usage::KeyCertSign => 0x0400,
        };
        self.0 & bit != 0
    }
}

/// One extension's identifier, criticality and value.
#[derive(Clone, Copy)]
struct Extension<'a> {
    id: &'a [u8],
    is_critical: bool,
    value: &'a [u8],
}

impl<'a> Certificate<'a> {
    /// Reads `der`, one whole certificate, refusing any fault.
    #[optimize(size)]
    pub fn read(der: &'a [u8]) -> Result<Certificate<'a>, Refusal> {
        if der.len() > CERT_BYTES_MAX {
            return Err(TOO_LARGE);
        }
        let mut parts = Cursor::new(cursor::only(der, SEQUENCE)?.value)?;
        let signed = parts.read(SEQUENCE)?;
        let algorithm = parts.read(SEQUENCE)?.value;
        let signature = cursor::whole_bytes(parts.read(BIT_STRING)?.value)?;
        parts.finish()?;
        let mut fields = Cursor::new(signed.value)?;
        let is_v3 = fields.read(EXPLICIT_0)?.value == VERSION_3;
        fields.read(INTEGER)?;
        if !is_v3 || fields.read(SEQUENCE)?.value != algorithm {
            return Err(MALFORMED);
        }
        let issuer = fields.read(SEQUENCE)?.whole;
        let not_after = read_validity(fields.read(SEQUENCE)?.value)?;
        let subject = fields.read(SEQUENCE)?.whole;
        let key_info = fields.read(SEQUENCE)?.whole;
        fields.read_if(IMPLICIT_1)?;
        fields.read_if(IMPLICIT_2)?;
        let extensions = fields.read_if(EXPLICIT_3)?.map(|list| read_extensions(list.value)).transpose()?;
        fields.finish()?;
        Ok(Certificate {
            signed: signed.whole,
            scheme: Scheme::named(algorithm),
            signature,
            issuer,
            subject,
            not_after,
            key: PublicKey::read(key_info)?,
            key_info,
            extensions: extensions.unwrap_or_default(),
        })
    }

    /// Whether Basic Constraints names it a certificate authority.
    #[optimize(size)]
    pub fn is_authority(&self) -> bool {
        self.extensions.basic_constraints.is_some_and(|constraints| constraints.is_authority)
    }
}

/// The last valid moment; the first is checked for form.
#[optimize(size)]
fn read_validity(validity: &[u8]) -> Result<u64, Refusal> {
    let mut times = Cursor::new(validity)?;
    read_time(times.element()?)?;
    let not_after = read_time(times.element()?)?;
    times.finish()?;
    Ok(not_after)
}

/// The first valid moment of a certificate already read whole.
#[optimize(size)]
pub(super) fn issued(der: &[u8]) -> Result<u64, Refusal> {
    let signed = Cursor::new(cursor::only(der, SEQUENCE)?.value)?.read(SEQUENCE)?;
    let mut fields = Cursor::new(signed.value)?;
    for before in [EXPLICIT_0, INTEGER, SEQUENCE, SEQUENCE] {
        fields.read(before)?;
    }
    read_time(Cursor::new(fields.read(SEQUENCE)?.value)?.element()?)
}

#[optimize(size)]
fn read_time(element: Element<'_>) -> Result<u64, Refusal> {
    let since_1970 = match element.tag {
        UTC_TIME => UtcTime::from_der(element.whole)?.to_unix_duration(),
        GENERALIZED_TIME => GeneralizedTime::from_der(element.whole)?.to_unix_duration(),
        _ => return Err(MALFORMED),
    };
    Ok(since_1970.as_secs())
}

#[optimize(size)]
fn read_extensions(list: &[u8]) -> Result<Extensions<'_>, Refusal> {
    let mut extensions = Extensions::default();
    let entries = Cursor::new(cursor::only(list, SEQUENCE)?.value)?;
    let mut count = 0;
    for entry in entries {
        count += 1;
        if count > EXTENSIONS_MAX {
            return Err(TOO_LARGE);
        }
        extensions.add(read_extension(entry?)?)?;
    }
    if count == 0 { Err(MALFORMED) } else { Ok(extensions) }
}

#[optimize(size)]
fn read_extension(entry: Element<'_>) -> Result<Extension<'_>, Refusal> {
    if entry.tag != SEQUENCE {
        return Err(MALFORMED);
    }
    let mut fields = Cursor::new(entry.value)?;
    let id = fields.read(OBJECT_ID)?.value;
    let is_critical = read_flag(&mut fields)?;
    let value = fields.read(OCTET_STRING)?.value;
    fields.finish()?;
    Ok(Extension { id, is_critical, value })
}

impl<'a> Extensions<'a> {
    /// Takes in one extension; a repeated one refuses.
    #[optimize(size)]
    fn add(&mut self, extension: Extension<'a>) -> Result<(), Refusal> {
        let Extension { id, is_critical, value } = extension;
        match id {
            BASIC_CONSTRAINTS => fill(&mut self.basic_constraints, read_basic_constraints(value)?),
            KEY_USAGE => fill(&mut self.key_usage, read_key_usage(value)?),
            EXTENDED_KEY_USAGE => fill(&mut self.is_for_servers, read_purposes(value)?),
            SUBJECT_ALT_NAME => fill(&mut self.names, read_names(value)?),
            NAME_CONSTRAINTS => Err(Unsupported::NameConstraints.into()),
            _ if is_critical => Err(Unsupported::CriticalExtension.into()),
            _ => Ok(()),
        }
    }
}

/// Fills `field`, which must still be empty.
#[optimize(size)]
fn fill<T>(field: &mut Option<T>, value: T) -> Result<(), Refusal> {
    if field.replace(value).is_some() { Err(MALFORMED) } else { Ok(()) }
}

/// An optional BOOLEAN, false when absent.
#[optimize(size)]
fn read_flag(fields: &mut Cursor<'_>) -> Result<bool, Refusal> {
    Ok(fields.read_if(BOOLEAN)?.map(|flag| bool::from_der(flag.whole)).transpose()?.unwrap_or(false))
}

#[optimize(size)]
fn read_basic_constraints(value: &[u8]) -> Result<BasicConstraints, Refusal> {
    let mut fields = Cursor::new(cursor::only(value, SEQUENCE)?.value)?;
    let is_authority = read_flag(&mut fields)?;
    let path_length = fields.read_if(INTEGER)?.map(|length| u32::from_der(length.whole)).transpose()?;
    fields.finish()?;
    Ok(BasicConstraints { is_authority, path_length })
}

#[optimize(size)]
fn read_key_usage(value: &[u8]) -> Result<KeyUsage, Refusal> {
    let bits = cursor::only(value, BIT_STRING)?.value;
    let (&unused, bytes) = bits.split_first().ok_or(MALFORMED)?;
    let last = bytes.last().copied().unwrap_or(0);
    let is_padded = unused < BYTE_BITS && u16::from(last) & ((1 << unused) - 1) == 0;
    if !is_padded || bytes.len() > KEY_USAGE_BYTES || (bytes.is_empty() && unused > 0) {
        return Err(MALFORMED);
    }
    let byte = |at: usize| bytes.get(at).copied().unwrap_or(0);
    Ok(KeyUsage(u16::from_be_bytes([byte(0), byte(1)])))
}

/// Whether an extended key usage list names TLS servers.
#[optimize(size)]
fn read_purposes(value: &[u8]) -> Result<bool, Refusal> {
    let purposes = Cursor::new(cursor::only(value, SEQUENCE)?.value)?;
    purposes.into_iter().try_fold(false, |is_for_servers, purpose| {
        let purpose = purpose?;
        if purpose.tag != OBJECT_ID {
            return Err(MALFORMED);
        }
        Ok(is_for_servers || purpose.value == SERVER_AUTH)
    })
}

/// The alternative names, checked for form and count.
#[optimize(size)]
fn read_names(value: &[u8]) -> Result<&[u8], Refusal> {
    let names = cursor::only(value, SEQUENCE)?.value;
    let count = Cursor::new(names)?.try_fold(0, |count, name| match name? {
        name if !name.is_context_specific() => Err(MALFORMED),
        _ if count >= NAMES_MAX => Err(TOO_LARGE),
        _ => Ok(count + 1),
    })?;
    if count == 0 { Err(MALFORMED) } else { Ok(names) }
}
