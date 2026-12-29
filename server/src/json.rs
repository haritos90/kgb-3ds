//! JSON text, built piece by piece; `read` takes it apart.

pub mod read;

use std::fmt::Write;

/// Bytes an object starts with room for.
const OBJECT_BYTES: usize = 64;
const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// Appends `text` as a JSON string, quotes included.
#[inline(never)]
#[optimize(speed)]
fn push_quoted(out: &mut String, text: &str) {
    out.push('"');
    let mut plain = 0;
    for (at, byte) in text.bytes().enumerate() {
        if byte >= b' ' && byte != b'"' && byte != b'\\' {
            continue;
        }
        out.push_str(&text[plain..at]);
        plain = at + 1;
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            _ => {
                out.push_str("\\u00");
                out.push(char::from(HEX_DIGITS[usize::from(byte >> 4)]));
                out.push(char::from(HEX_DIGITS[usize::from(byte & 0xF)]));
            }
        }
    }
    out.push_str(&text[plain..]);
    out.push('"');
}

pub struct Object(String);

impl Default for Object {
    fn default() -> Self {
        Object::new()
    }
}

impl Object {
    #[inline(never)]
    #[optimize(size)]
    pub fn new() -> Object {
        Object::reusing(String::with_capacity(OBJECT_BYTES))
    }

    /// Starts over in `text`, keeping its room.
    #[inline(never)]
    #[optimize(size)]
    pub fn reusing(mut text: String) -> Object {
        text.clear();
        text.push('{');
        Object(text)
    }

    /// Starts a field: its separator, name and colon.
    #[inline(never)]
    #[optimize(size)]
    fn key(&mut self, key: &str) {
        if self.0.len() > 1 {
            self.0.push(',');
        }
        push_quoted(&mut self.0, key);
        self.0.push(':');
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn string(mut self, key: &str, value: &str) -> Object {
        self.key(key);
        push_quoted(&mut self.0, value);
        self
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn number(mut self, key: &str, value: u64) -> Object {
        self.key(key);
        write!(self.0, "{value}").unwrap_or_default();
        self
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn bool(mut self, key: &str, value: bool) -> Object {
        self.key(key);
        self.0.push_str(if value { "true" } else { "false" });
        self
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn object(mut self, key: &str, object: Object) -> Object {
        self.key(key);
        self.0.push_str(&object.end());
        self
    }

    /// An array of objects.
    #[optimize(size)]
    pub fn objects(mut self, key: &str, items: impl IntoIterator<Item = Object>) -> Object {
        self.key(key);
        self.0.push('[');
        for (n, item) in items.into_iter().enumerate() {
            if n > 0 {
                self.0.push(',');
            }
            self.0.push_str(&item.end());
        }
        self.0.push(']');
        self
    }

    #[inline(never)]
    #[optimize(size)]
    fn null(mut self, key: &str) -> Object {
        self.key(key);
        self.0.push_str("null");
        self
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn optional_number(self, key: &str, value: Option<u64>) -> Object {
        match value {
            Some(value) => self.number(key, value),
            None => self.null(key),
        }
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn optional_string(self, key: &str, value: Option<&str>) -> Object {
        match value {
            Some(value) => self.string(key, value),
            None => self.null(key),
        }
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn optional_object(self, key: &str, value: Option<Object>) -> Object {
        match value {
            Some(object) => self.object(key, object),
            None => self.null(key),
        }
    }

    /// A field of strings.
    #[optimize(size)]
    pub fn strings<T: AsRef<str>>(mut self, key: &str, items: &[T]) -> Object {
        self.key(key);
        self.0.push('[');
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                self.0.push(',');
            }
            push_quoted(&mut self.0, item.as_ref());
        }
        self.0.push(']');
        self
    }

    /// Ends on an array field whose items are streamed.
    #[inline(never)]
    #[optimize(size)]
    pub fn array_field(mut self, key: &str) -> Frame {
        self.key(key);
        self.0.push('[');
        Frame { open: self.0, close: "]}" }
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn end(mut self) -> String {
        self.0.push('}');
        self.0
    }
}

/// The text around a streamed array.
pub struct Frame {
    pub open: String,
    pub close: &'static str,
}

impl Frame {
    /// An array that stands alone.
    pub fn array() -> Frame {
        Frame { open: "[".into(), close: "]" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quoted(text: &str) -> String {
        let mut out = String::new();
        push_quoted(&mut out, text);
        out
    }

    #[test]
    fn builds() {
        let json = Object::new().string("a", "x\"y\n").number("b", 3).bool("c", true).optional_number("d", None).end();
        assert_eq!(json, r#"{"a":"x\"y\n","b":3,"c":true,"d":null}"#);
        assert_eq!(quoted("\u{1}\u{1f}é"), "\"\\u0001\\u001fé\"");
        assert_eq!(quoted("tab\there \\ \r"), r#""tab\there \\ \r""#);
        let numbers = [0, 7, 10, 1_234_567, u64::MAX].map(|n| Object::new().number("n", n).end());
        assert_eq!(numbers, [0, 7, 10, 1_234_567, u64::MAX].map(|n| format!("{{\"n\":{n}}}")));
    }

    #[test]
    fn nests_and_leaves_out() {
        let inner = || Object::new().number("free", 1);
        let json = Object::new()
            .object("sd", inner())
            .optional_object("nand", None)
            .optional_object("twl", Some(inner()))
            .end();
        assert_eq!(json, r#"{"sd":{"free":1},"nand":null,"twl":{"free":1}}"#);
        let json = Object::new()
            .optional_string("host", Some("a\"b"))
            .optional_string("media", None)
            .objects("lines", [inner(), inner()])
            .end();
        assert_eq!(json, r#"{"host":"a\"b","media":null,"lines":[{"free":1},{"free":1}]}"#);
        assert_eq!(Object::new().objects("lines", []).end(), r#"{"lines":[]}"#);
    }

    #[test]
    fn frames_a_streamed_array() {
        let frame = Object::new().string("path", "/").array_field("entries");
        assert_eq!((frame.open.as_str(), frame.close), (r#"{"path":"/","entries":["#, "]}"));
        let bare = Frame::array();
        assert_eq!((bare.open.as_str(), bare.close), ("[", "]"));
    }
}
