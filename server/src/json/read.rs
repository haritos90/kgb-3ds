//! JSON read event by event, in bounded memory.

use std::io::{self, Read};
use std::mem;

/// Bytes asked of the source at a time.
const CHUNK_BYTES: usize = 4096;
/// The longest number taken; an `f64` needs far less.
const NUMBER_BYTES: usize = 64;
const HEX_BASE: u32 = 16;

/// What a document may ask of the reader.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Objects and arrays open at once.
    pub depth: usize,
    /// Decoded bytes of one key or string.
    pub text: usize,
    pub long: LongText,
}

/// What becomes of a string past its limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LongText {
    /// Its start is kept, whole characters only.
    Cut,
    /// Nothing of it is kept.
    Dropped,
}

/// A decoded string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text<'a> {
    pub text: &'a str,
    /// Off when it passed its limit.
    pub is_whole: bool,
}

impl<'a> Text<'a> {
    /// The text, unless it passed its limit.
    pub fn whole(self) -> Option<&'a str> {
        self.is_whole.then_some(self.text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event<'a> {
    ObjectStart,
    ObjectEnd,
    ArrayStart,
    ArrayEnd,
    /// Its value is what comes next.
    Key(Text<'a>),
    Text(Text<'a>),
    /// As the document writes it.
    Number(&'a str),
    Bool(bool),
    Null,
}

/// Why a document cannot be read on.
#[derive(Debug)]
pub enum Error {
    /// The source failed.
    Source(io::Error),
    /// The source ended before the document did.
    Cut,
    /// Not JSON, seen after this many bytes.
    Malformed(u64),
    /// More objects and arrays open than the limit.
    TooDeep,
}

type Result<T> = std::result::Result<T, Error>;

/// `Read::read` alone: the program holds no more of a source.
pub trait Bytes {
    fn more(&mut self, buffer: &mut [u8]) -> io::Result<usize>;
}

impl<R: Read> Bytes for R {
    fn more(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.read(buffer)
    }
}

/// The source's bytes, one chunk in memory.
struct Input<R: ?Sized> {
    chunk: Box<[u8]>,
    at: usize,
    end: usize,
    /// Bytes of earlier chunks.
    before: u64,
    source: R,
}

impl Input<dyn Bytes + '_> {
    /// What is left of the chunk; empty at the end.
    #[optimize(speed)]
    fn rest(&mut self) -> Result<&[u8]> {
        while self.at == self.end {
            self.before += self.end as u64;
            (self.at, self.end) = (0, 0);
            match self.source.more(&mut self.chunk) {
                Ok(0) => break,
                Ok(count) => self.end = count.min(self.chunk.len()),
                // A cancel is interrupted too, and carries its cause.
                Err(error) if error.kind() == io::ErrorKind::Interrupted && error.get_ref().is_none() => {}
                Err(error) => return Err(Error::Source(error)),
            }
        }
        Ok(&self.chunk[self.at..self.end])
    }

    /// Takes the next byte, which must be there.
    #[optimize(speed)]
    fn byte(&mut self) -> Result<u8> {
        let byte = *self.rest()?.first().ok_or(Error::Cut)?;
        self.at += 1;
        Ok(byte)
    }

    /// The next byte that is no space, left in place.
    #[optimize(speed)]
    fn past_space(&mut self) -> Result<Option<u8>> {
        loop {
            let rest = self.rest()?;
            if rest.is_empty() {
                return Ok(None);
            }
            let spaces = rest.iter().take_while(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r')).count();
            let found = rest.get(spaces).copied();
            self.at += spaces;
            if found.is_some() {
                return Ok(found);
            }
        }
    }

    fn malformed(&self) -> Error {
        Error::Malformed(self.before + self.at as u64)
    }

    /// Takes `wanted`, byte for byte.
    fn word(&mut self, wanted: &[u8]) -> Result<()> {
        wanted.iter().try_for_each(|&letter| if self.byte()? == letter { Ok(()) } else { Err(self.malformed()) })
    }

    /// Four hex digits, a UTF-16 unit.
    fn unit(&mut self) -> Result<u32> {
        (0..4).try_fold(0, |unit, _| {
            let digit = char::from(self.byte()?).to_digit(HEX_BASE).ok_or_else(|| self.malformed())?;
            Ok(unit * HEX_BASE + digit)
        })
    }

    /// The character an escape stands for, its backslash taken.
    fn escaped(&mut self) -> Result<char> {
        let code = match self.byte()? {
            byte @ (b'"' | b'\\' | b'/') => u32::from(byte),
            b'b' => 0x8,
            b'f' => 0xC,
            b'n' => 0xA,
            b'r' => 0xD,
            b't' => 0x9,
            b'u' => match self.unit()? {
                high @ 0xD800..0xDC00 => {
                    self.word(b"\\u")?;
                    let low = self.unit()?;
                    let low = low.checked_sub(0xDC00).filter(|low| *low < 0x400).ok_or_else(|| self.malformed())?;
                    0x1_0000 + ((high - 0xD800) << 10) + low
                }
                unit => unit,
            },
            _ => return Err(self.malformed()),
        };
        // A lone low half is no character.
        char::from_u32(code).ok_or_else(|| self.malformed())
    }
}

/// A string being decoded, up to its limit.
struct Kept {
    bytes: Vec<u8>,
    limits: Limits,
    is_whole: bool,
}

impl Kept {
    #[optimize(speed)]
    fn push(&mut self, bytes: &[u8]) {
        if !self.is_whole {
            return;
        }
        // One byte past the limit shows where to cut.
        let room = (self.limits.text + 1).saturating_sub(self.bytes.len());
        self.bytes.extend_from_slice(&bytes[..bytes.len().min(room)]);
        if self.bytes.len() <= self.limits.text {
            return;
        }
        self.is_whole = false;
        let is_inside = |at: usize| self.bytes.get(at).is_some_and(|byte| byte & 0xC0 == 0x80);
        let cut = (0..=self.limits.text).rev().find(|at| !is_inside(*at)).unwrap_or(0);
        self.bytes.truncate(if self.limits.long == LongText::Cut { cut } else { 0 });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Container {
    Object,
    Array,
}

/// What the grammar allows next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expected {
    Value,
    /// A value, or the end of an empty array.
    FirstValue,
    Key,
    /// A key, or the end of an empty object.
    FirstKey,
    /// A comma, or the end of what is open.
    More,
    /// Nothing: the document is whole.
    End,
}

/// An event whose text is still in the reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token {
    Start(Container),
    End(Container),
    Key,
    Text,
    Number,
    Bool(bool),
    Null,
}

/// Reads one document from `R`; done after an error.
pub struct Reader<R: ?Sized> {
    limits: Limits,
    open: Vec<Container>,
    expected: Expected,
    /// The last key, string or number.
    text: String,
    is_whole: bool,
    input: Input<R>,
}

/// `Reader`, its source unnamed: compiled once for all.
type Shared<'a> = Reader<dyn Bytes + 'a>;

impl<R: Read> Reader<R> {
    pub fn new(source: R, limits: Limits) -> Reader<R> {
        let chunk = vec![0; CHUNK_BYTES].into_boxed_slice();
        Reader {
            limits,
            open: Vec::new(),
            expected: Expected::Value,
            text: String::new(),
            is_whole: true,
            input: Input { chunk, at: 0, end: 0, before: 0, source },
        }
    }

    /// The next event; none once the document ended.
    pub fn pull(&mut self) -> Result<Option<Event<'_>>> {
        let shared: &mut Shared<'_> = self;
        shared.event()
    }

    /// Passes the next value and its key, letters unchecked.
    pub fn skip(&mut self) -> Result<()> {
        let shared: &mut Shared<'_> = self;
        shared.pass()
    }

    /// Bytes of the source read by now.
    pub fn offset(&self) -> u64 {
        self.input.before + self.input.at as u64
    }

    /// Objects and arrays open now.
    pub fn depth(&self) -> usize {
        self.open.len()
    }
}

impl Shared<'_> {
    fn event(&mut self) -> Result<Option<Event<'_>>> {
        let Some(token) = self.advance(true)? else { return Ok(None) };
        let text = Text { text: &self.text, is_whole: self.is_whole };
        Ok(Some(match token {
            Token::Start(Container::Object) => Event::ObjectStart,
            Token::Start(Container::Array) => Event::ArrayStart,
            Token::End(Container::Object) => Event::ObjectEnd,
            Token::End(Container::Array) => Event::ArrayEnd,
            Token::Key => Event::Key(text),
            Token::Text => Event::Text(text),
            Token::Number => Event::Number(&self.text),
            Token::Bool(value) => Event::Bool(value),
            Token::Null => Event::Null,
        }))
    }

    fn pass(&mut self) -> Result<()> {
        let outside = self.open.len();
        while let Some(token) = self.advance(false)? {
            if token != Token::Key && self.open.len() <= outside {
                break;
            }
        }
        Ok(())
    }

    /// Reads one token; `keeps` its text, or only checks it.
    #[optimize(speed)]
    fn advance(&mut self, keeps: bool) -> Result<Option<Token>> {
        loop {
            let Some(byte) = self.input.past_space()? else {
                return if self.expected == Expected::End { Ok(None) } else { Err(Error::Cut) };
            };
            let inner = self.open.last().copied();
            match (self.expected, byte, inner) {
                (Expected::More, b',', Some(inner)) => {
                    self.input.byte()?;
                    self.expected = if inner == Container::Object { Expected::Key } else { Expected::Value };
                }
                (Expected::More | Expected::FirstKey, b'}', Some(Container::Object))
                | (Expected::More | Expected::FirstValue, b']', Some(Container::Array)) => {
                    self.input.byte()?;
                    let closed = self.open.pop();
                    self.settle();
                    return Ok(closed.map(Token::End));
                }
                (Expected::Key | Expected::FirstKey, b'"', _) => return self.key(keeps).map(Some),
                (Expected::Value | Expected::FirstValue, _, _) => return self.value(byte, keeps).map(Some),
                _ => return Err(self.input.malformed()),
            }
        }
    }

    /// After a value comes more, or the end.
    fn settle(&mut self) {
        self.expected = if self.open.is_empty() { Expected::End } else { Expected::More };
    }

    fn key(&mut self, keeps: bool) -> Result<Token> {
        self.string(keeps)?;
        if self.input.past_space()? != Some(b':') {
            let is_cut = self.input.rest()?.is_empty();
            return Err(if is_cut { Error::Cut } else { self.input.malformed() });
        }
        self.input.byte()?;
        self.expected = Expected::Value;
        Ok(Token::Key)
    }

    /// The value `first` starts.
    fn value(&mut self, first: u8, keeps: bool) -> Result<Token> {
        let token = match first {
            b'{' => return self.enter(Container::Object, Expected::FirstKey),
            b'[' => return self.enter(Container::Array, Expected::FirstValue),
            b'"' => {
                self.string(keeps)?;
                Token::Text
            }
            b't' => self.input.word(b"true").map(|()| Token::Bool(true))?,
            b'f' => self.input.word(b"false").map(|()| Token::Bool(false))?,
            b'n' => self.input.word(b"null").map(|()| Token::Null)?,
            b'-' | b'0'..=b'9' => self.number()?,
            _ => return Err(self.input.malformed()),
        };
        self.settle();
        Ok(token)
    }

    fn enter(&mut self, container: Container, expected: Expected) -> Result<Token> {
        if self.open.len() >= self.limits.depth {
            return Err(Error::TooDeep);
        }
        self.input.byte()?;
        self.open.push(container);
        self.expected = expected;
        Ok(Token::Start(container))
    }

    /// Decodes a string into `text`, or passes over it.
    #[optimize(speed)]
    fn string(&mut self, keeps: bool) -> Result<()> {
        self.input.byte()?;
        let mut bytes = mem::take(&mut self.text).into_bytes();
        bytes.clear();
        let mut kept = Kept { bytes, limits: self.limits, is_whole: true };
        loop {
            let rest = self.input.rest()?;
            if rest.is_empty() {
                return Err(Error::Cut);
            }
            let plain = rest.iter().take_while(|byte| !matches!(byte, b'"' | b'\\' | 0..0x20)).count();
            let stop = rest.get(plain).copied();
            if keeps {
                kept.push(&rest[..plain]);
            }
            self.input.at += plain;
            match stop {
                None => {}
                Some(b'"') => break,
                Some(b'\\') => {
                    self.input.byte()?;
                    let letter = self.input.escaped()?;
                    if keeps {
                        kept.push(letter.encode_utf8(&mut [0; 4]).as_bytes());
                    }
                }
                Some(_) => return Err(self.input.malformed()),
            }
        }
        self.input.byte()?;
        self.text = String::from_utf8(kept.bytes).map_err(|_| self.input.malformed())?;
        self.is_whole = kept.is_whole;
        Ok(())
    }

    fn number(&mut self) -> Result<Token> {
        self.text.clear();
        while let Some(&byte) = self.input.rest()?.first() {
            if !matches!(byte, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
                break;
            }
            if self.text.len() == NUMBER_BYTES {
                return Err(self.input.malformed());
            }
            self.text.push(char::from(byte));
            self.input.at += 1;
        }
        if is_number(&self.text) {
            return Ok(Token::Number);
        }
        // One more digit may still make it a number.
        self.text.push('0');
        let is_cut = self.input.rest()?.is_empty() && is_number(&self.text);
        Err(if is_cut { Error::Cut } else { self.input.malformed() })
    }
}

/// Whether `text` is a number as JSON writes one.
fn is_number(text: &str) -> bool {
    let is_digits = |digits: &str| !digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_digit());
    let (number, power) = text.split_once(['e', 'E']).map_or((text, None), |(number, power)| (number, Some(power)));
    let (whole, part) = number.split_once('.').map_or((number, None), |(whole, part)| (whole, Some(part)));
    let whole = whole.strip_prefix('-').unwrap_or(whole);
    is_digits(whole)
        && (whole == "0" || !whole.starts_with('0'))
        && part.is_none_or(is_digits)
        && power.is_none_or(|power| is_digits(power.strip_prefix(['+', '-']).unwrap_or(power)))
}

#[cfg(test)]
mod tests;
