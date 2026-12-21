//! Whether an answer continues a kept part.

use super::address::Hop;
use crate::platform::{Rest, STATUS_OK, STATUS_PARTIAL, STATUS_PAST_END, Said};
use crate::time;

/// The longest validator kept; a longer one proves nothing.
pub const MOST_VALIDATOR_BYTES: usize = 128;
/// A date's own second may still hold changes.
const DATE_SETTLED_SECONDS: u64 = 1;

/// What names one version of a file, as sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Validator {
    /// A strong `ETag`, quotes included.
    Tag(String),
    /// A `Last-Modified` older than its answer's `Date`.
    Modified(String),
}

impl Validator {
    pub fn as_str(&self) -> &str {
        match self {
            Validator::Tag(text) | Validator::Modified(text) => text,
        }
    }

    /// Whether `text` may stand in a request and a record.
    pub fn is_plain(text: &str) -> bool {
        (1..=MOST_VALIDATOR_BYTES).contains(&text.len())
            && text.bytes().all(|byte| byte.is_ascii_graphic() || byte == b' ')
    }

    /// Whether this is a well-formed validator of its kind.
    pub fn is_valid(&self) -> bool {
        match self {
            Validator::Tag(tag) => Validator::is_plain(tag) && is_strong(tag),
            Validator::Modified(date) => Validator::is_plain(date) && time::parse_http_date(date).is_some(),
        }
    }
}

/// A quoted tag without the weak mark.
fn is_strong(tag: &str) -> bool {
    tag.len() >= 2 && tag.starts_with('"') && tag.ends_with('"') && !tag[1..tag.len() - 1].contains('"')
}

/// The validator a whole answer proves, if any.
pub fn validator_of(said: &Said) -> Option<Validator> {
    if said.is_doubled {
        return None;
    }
    // Any tag, even weak, rules a date out.
    if let Some(tag) = &said.tag {
        return Some(Validator::Tag(tag.clone())).filter(Validator::is_valid);
    }
    let (modified, date) = (said.modified.as_deref()?, said.date.as_deref()?);
    let is_settled =
        time::parse_http_date(modified)?.saturating_add(DATE_SETTLED_SECONDS) <= time::parse_http_date(date)?;
    is_settled.then(|| Validator::Modified(modified.to_string())).filter(Validator::is_valid)
}

/// What a kept part asks of its source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    /// The bytes kept, so the first one asked.
    pub from: u64,
    /// The whole file's.
    pub length: u64,
    pub validator: Validator,
    /// Where the kept bytes came from.
    pub hop: Hop,
}

impl Proof {
    /// The request it makes; none when nothing is left.
    pub fn rest(&self) -> Option<Rest> {
        let is_open = self.from > 0 && self.from < self.length && self.validator.is_valid();
        is_open.then(|| Rest { from: self.from, validator: self.validator.as_str().to_string() })
    }
}

/// What an answer allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// A whole file: written from its first byte.
    Start,
    /// The kept file's rest: written after the part.
    Continue,
    /// Not proven the same file: asked again from zero.
    Again,
    /// Not what was asked: no byte is used.
    Refuse,
}

/// `bytes first-last/length`, each a plain number.
fn content_range(text: &str) -> Option<(u64, u64, u64)> {
    let (unit, rest) = text.split_once(' ')?;
    let (span, length) = rest.split_once('/')?;
    let (first, last) = span.split_once('-')?;
    let number = |digits: &str| digits.bytes().all(|byte| byte.is_ascii_digit()).then(|| digits.parse().ok())?;
    unit.eq_ignore_ascii_case("bytes").then_some(())?;
    Some((number(first)?, number(last)?, number(length)?))
}

/// Whether a 206 is exactly the rest `proof` asked for.
fn is_rest_of(proof: &Proof, said: &Said, length: Option<u64>, hop: &Hop) -> bool {
    let is_plain_coding = said.encoding.as_deref().is_none_or(|coding| coding.eq_ignore_ascii_case("identity"));
    let is_exact = content_range(said.range.as_deref().unwrap_or_default()).is_some_and(|(first, last, whole)| {
        first == proof.from && whole == proof.length && last.checked_add(1) == Some(whole)
    });
    let is_sized = length.is_none_or(|length| Some(length) == proof.length.checked_sub(proof.from));
    let repeats = match &proof.validator {
        Validator::Tag(tag) => said.tag.as_ref() == Some(tag),
        Validator::Modified(date) => said.modified.as_ref() == Some(date),
    };
    let is_same_place = proof.hop == *hop;
    is_plain_coding && !said.is_doubled && is_exact && is_sized && repeats && is_same_place && proof.rest().is_some()
}

/// What `hop`'s answer to `asked` or GET allows.
pub fn decide(asked: Option<&Proof>, said: &Said, length: Option<u64>, hop: &Hop) -> Decision {
    match (asked, said.status) {
        (_, STATUS_OK) => Decision::Start,
        (Some(proof), STATUS_PARTIAL) if is_rest_of(proof, said, length, hop) => Decision::Continue,
        (Some(_), STATUS_PARTIAL | STATUS_PAST_END) => Decision::Again,
        (Some(_) | None, _) => Decision::Refuse,
    }
}

#[cfg(test)]
mod tests;
