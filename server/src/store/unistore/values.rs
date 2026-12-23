//! A store file's values by kind, wrong ones passed over.

use std::io::{self, Read};

use crate::failure::Failure;
use crate::json::read::{Error, Event, Limits, LongText, Reader};

/// A step lies six deep; two more may come.
const MOST_DEPTH: usize = 8;

/// For a file that is no store, and where.
pub(super) fn not_a_store(what: impl Into<String>) -> io::Error {
    Failure::NotAStore.io_with(io::ErrorKind::InvalidData, what.into())
}

/// What a damaged file means; the source's failure stays itself.
fn unread(error: Error) -> io::Error {
    match error {
        Error::Source(error) => error,
        Error::Cut => Failure::InvalidReply.invalid(),
        Error::Malformed(at) => not_a_store(format!("byte {at}")),
        Error::TooDeep => not_a_store(format!("depth {}", MOST_DEPTH + 1)),
    }
}

/// UTF-8 checked as it streams by.
#[derive(Default)]
struct Letters {
    /// The start of a character cut by a chunk's end.
    begun: Vec<u8>,
}

impl Letters {
    /// Follows `bytes`; false once they break the encoding.
    fn follow(&mut self, mut bytes: &[u8]) -> bool {
        while let Some((next, rest)) = bytes.split_first().filter(|_| !self.begun.is_empty()) {
            self.begun.push(*next);
            bytes = rest;
            match std::str::from_utf8(&self.begun) {
                Ok(_) => self.begun.clear(),
                Err(error) if error.error_len().is_some() => return false,
                Err(_) => {}
            }
        }
        match std::str::from_utf8(bytes) {
            Ok(_) => true,
            Err(error) => {
                self.begun.extend(&bytes[error.valid_up_to()..]);
                error.error_len().is_none()
            }
        }
    }
}

/// A source whose bytes must be UTF-8 throughout.
pub(super) struct Checked<'a> {
    source: &'a mut dyn Read,
    letters: Letters,
}

impl Read for Checked<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.source.read(buffer)?;
        if self.letters.follow(&buffer[..count]) { Ok(count) } else { Err(not_a_store("UTF-8")) }
    }
}

/// A value just begun; `Object` and `List` are then open.
pub(super) enum Value {
    Object,
    List,
    Text {
        text: String,
        /// Off when it was cut.
        is_whole: bool,
    },
    /// As the file writes it.
    Number(String),
    Bool(bool),
    Null,
    /// The end of the list or object around it.
    End,
}

/// The document's values, one at a time.
pub(super) struct Values<'a>(Reader<Checked<'a>>);

impl<'a> Values<'a> {
    /// Strings past `text` bytes are cut there.
    pub(super) fn new(source: &'a mut dyn Read, text: usize) -> Values<'a> {
        let limits = Limits { depth: MOST_DEPTH, text, long: LongText::Cut };
        Values(Reader::new(Checked { source, letters: Letters::default() }, limits))
    }

    pub(super) fn next(&mut self) -> io::Result<Option<Event<'_>>> {
        self.0.pull().map_err(unread)
    }

    /// Passes over the next value, with its key if any.
    pub(super) fn skip(&mut self) -> io::Result<()> {
        self.0.skip().map_err(unread)
    }

    pub(super) fn offset(&self) -> u64 {
        self.0.offset()
    }

    pub(super) fn depth(&self) -> usize {
        self.0.depth()
    }

    /// Passes over what is open inside `depth` containers.
    pub(super) fn leave(&mut self, depth: usize) -> io::Result<()> {
        while self.depth() > depth {
            self.skip()?;
        }
        Ok(())
    }

    /// The next key; none at the object's end.
    pub(super) fn key(&mut self) -> io::Result<Option<String>> {
        Ok(match self.next()? {
            Some(Event::Key(key)) => Some(key.text.into()),
            _ => None,
        })
    }

    pub(super) fn value(&mut self) -> io::Result<Value> {
        Ok(match self.next()? {
            Some(Event::ObjectStart) => Value::Object,
            Some(Event::ArrayStart) => Value::List,
            Some(Event::Text(text)) => Value::Text { text: text.text.into(), is_whole: text.is_whole },
            Some(Event::Number(number)) => Value::Number(number.into()),
            Some(Event::Bool(is_set)) => Value::Bool(is_set),
            Some(Event::Null) => Value::Null,
            Some(Event::ObjectEnd | Event::ArrayEnd | Event::Key(_)) | None => Value::End,
        })
    }

    /// Whether the next value is an object, then open.
    pub(super) fn enters_object(&mut self) -> io::Result<bool> {
        let depth = self.depth();
        let is_object = matches!(self.value()?, Value::Object);
        if !is_object {
            self.leave(depth)?;
        }
        Ok(is_object)
    }

    /// What `pick` makes of the next value, read whole.
    fn picked<T>(&mut self, pick: impl FnOnce(Value) -> Option<T>) -> io::Result<Option<T>> {
        let depth = self.depth();
        let picked = pick(self.value()?);
        self.leave(depth)?;
        Ok(picked)
    }

    /// The next value, if text; long ones are cut.
    pub(super) fn text(&mut self) -> io::Result<Option<String>> {
        self.picked(|value| if let Value::Text { text, .. } = value { Some(text) } else { None })
    }

    /// The next value, if it is text of `most` bytes.
    pub(super) fn whole_text(&mut self, most: usize) -> io::Result<Option<String>> {
        self.picked(|value| value.whole_text(most))
    }

    /// The next value, if it is a whole number.
    pub(super) fn number(&mut self) -> io::Result<Option<i64>> {
        self.picked(Value::number)
    }

    /// The first `most` items `pick` takes of the next list.
    pub(super) fn list<T>(&mut self, most: usize, pick: impl Fn(Value) -> Option<T>) -> io::Result<Vec<T>> {
        let depth = self.depth();
        let mut items = Vec::new();
        if matches!(self.value()?, Value::List) {
            loop {
                let value = self.value()?;
                if matches!(value, Value::End) {
                    break;
                }
                items.extend(pick(value).filter(|_| items.len() < most));
                self.leave(depth + 1)?;
            }
        }
        self.leave(depth)?;
        Ok(items)
    }
}

impl Value {
    /// The text, if whole and at most `most` bytes.
    pub(super) fn whole_text(self, most: usize) -> Option<String> {
        match self {
            Value::Text { text, is_whole: true } if text.len() <= most => Some(text),
            _ => None,
        }
    }

    pub(super) fn number(self) -> Option<i64> {
        if let Value::Number(number) = self { number.parse().ok() } else { None }
    }
}
