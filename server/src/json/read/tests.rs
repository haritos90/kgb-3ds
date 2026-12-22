use super::*;
use crate::failure::Failure;

const LIMITS: Limits = Limits { depth: 8, text: 64, long: LongText::Cut };

/// Hands out `step` bytes a read, crossing every border.
struct Dripped<'a> {
    left: &'a [u8],
    step: usize,
}

impl Read for Dripped<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.step.min(self.left.len()).min(buffer.len());
        let (now, later) = self.left.split_at(count);
        buffer[..count].copy_from_slice(now);
        self.left = later;
        Ok(count)
    }
}

/// An event as one short word.
fn shown(event: Event<'_>) -> String {
    let marked = |text: Text<'_>| format!("{}{}", text.text, if text.is_whole { "" } else { "~" });
    match event {
        Event::ObjectStart => "{".into(),
        Event::ObjectEnd => "}".into(),
        Event::ArrayStart => "[".into(),
        Event::ArrayEnd => "]".into(),
        Event::Key(text) => format!("{}:", marked(text)),
        Event::Text(text) => format!("'{}'", marked(text)),
        Event::Number(number) => number.into(),
        Event::Bool(value) => value.to_string(),
        Event::Null => "null".into(),
    }
}

fn all_of(source: impl Read, limits: Limits) -> Result<Vec<String>> {
    let mut reader = Reader::new(source, limits);
    let mut events = Vec::new();
    while let Some(event) = reader.pull()? {
        events.push(shown(event));
    }
    assert_eq!(reader.depth(), 0);
    Ok(events)
}

fn events(document: &str) -> Result<Vec<String>> {
    all_of(document.as_bytes(), LIMITS)
}

fn is_malformed(document: &[u8]) -> bool {
    matches!(all_of(document, LIMITS), Err(Error::Malformed(_)))
}

/// The one string `document` holds.
fn text_of(document: &str, limits: Limits) -> (String, bool) {
    let mut reader = Reader::new(document.as_bytes(), limits);
    match reader.pull().unwrap() {
        Some(Event::Text(text)) => (text.text.into(), text.is_whole),
        other => panic!("{other:?}"),
    }
}

const SMALL: &str = r#" { "a" : [ 1 , -2.5e+3 , "x\ty\u00e9\ud83d\ude00" , { } , [ ] ] ,
    "b" : { "c" : true , "d" : false , "e" : null } } "#;

#[test]
fn every_kind_of_value_comes_as_its_event() {
    let wanted = [
        "{",
        "a:",
        "[",
        "1",
        "-2.5e+3",
        "'x\ty\u{e9}\u{1f600}'",
        "{",
        "}",
        "[",
        "]",
        "]",
        "b:",
        "{",
        "c:",
        "true",
        "d:",
        "false",
        "e:",
        "null",
        "}",
        "}",
    ];
    assert_eq!(events(SMALL).unwrap(), wanted);
    for step in 1..9 {
        assert_eq!(all_of(Dripped { left: SMALL.as_bytes(), step }, LIMITS).unwrap(), wanted, "{step}");
    }
}

#[test]
fn a_document_may_be_one_value() {
    for (document, wanted) in [("7", "7"), (" \"a\" ", "'a'"), ("null", "null"), ("\r\n\ttrue", "true"), ("0", "0")] {
        assert_eq!(events(document).unwrap(), [wanted], "{document}");
    }
}

#[test]
fn a_document_cut_at_any_byte_is_refused() {
    let whole = SMALL.trim();
    for end in 0..whole.len() {
        let cut = all_of(&whole.as_bytes()[..end], LIMITS);
        assert!(matches!(cut, Err(Error::Cut)), "{end}: {cut:?}");
        let mut skipping = Reader::new(&whole.as_bytes()[..end], LIMITS);
        assert!(matches!(skipping.skip(), Err(Error::Cut)), "{end}");
    }
}

#[test]
fn what_is_not_json_is_refused() {
    let refused = [
        "{,}",
        "{\"a\"}",
        "{\"a\":}",
        "{\"a\":1,}",
        "{\"a\" 1}",
        "{\"a\":1 \"b\":2}",
        "{a:1}",
        "{1:1}",
        "[1,]",
        "[,1]",
        "[1 2]",
        "[1}",
        "{\"a\":1]",
        "]",
        "}",
        "1 2",
        "{} []",
        "{} x",
        "nul1",
        "TRUE",
        "tru]",
        "+1",
        "-01",
        ".5",
        "01",
        "- 1",
        "[-]",
        "[1.]",
        "[1.e3]",
        "[1e]",
        "[1e+]",
        "[1-2]",
        "[1.2.3]",
        "[1e2e3]",
        "'a'",
        "\"\\x\"",
        "\"\\u12g4\"",
        "\"\\ud800\"",
        "\"\\ud800x\"",
        "\"\\ud800\\n\"",
        "\"\\ud800\\u0041\"",
        "\"\\udc00\"",
        "\"a\nb\"",
        "\"a\u{0}b\"",
        "\u{feff}{}",
        "/* a */ 1",
    ];
    for document in refused {
        assert!(is_malformed(document.as_bytes()), "{document:?}");
        let mut skipping = Reader::new(document.as_bytes(), LIMITS);
        let ended = skipping.skip().and_then(|()| skipping.pull().map(|event| event.is_none()));
        assert!(!matches!(ended, Ok(true)), "{document:?} passed over");
    }
    for open in ["-", "1.", "2e", "2e+", "-0.5E-"] {
        assert!(matches!(events(open), Err(Error::Cut)), "{open:?}");
    }
    assert!(is_malformed(b"\"\xff\"") && is_malformed(b"\"\xc3\"") && is_malformed(b"\"\xed\xa0\x80\""));
}

#[test]
fn a_malformed_document_names_the_place() {
    let long = format!("[{}!", " ".repeat(CHUNK_BYTES * 2));
    match events(&long) {
        Err(Error::Malformed(at)) => assert_eq!(at, long.len() as u64 - 1),
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_escape_is_decoded() {
    let limits = LIMITS;
    assert_eq!(text_of(r#""\"\\\/\b\f\n\r\t""#, limits).0, "\"\\/\u{8}\u{c}\n\r\t");
    assert_eq!(text_of(r#""\u0000\u0041\u20AC\u20ac\uffff""#, limits).0, "\0A\u{20ac}\u{20ac}\u{ffff}");
    assert_eq!(text_of(r#""\ud800\udc00\uDBFF\uDFFF""#, limits).0, "\u{10000}\u{10ffff}");
    assert_eq!(text_of("\"\u{7f}é漢😀\"", limits).0, "\u{7f}é漢😀");
}

#[test]
fn nesting_ends_at_the_limit() {
    let nested = |depth: usize| "[".repeat(depth) + &"]".repeat(depth);
    assert_eq!(events(&nested(LIMITS.depth)).unwrap().len(), LIMITS.depth * 2);
    assert!(matches!(events(&nested(LIMITS.depth + 1)), Err(Error::TooDeep)));
    let mut skipping = Reader::new("[".repeat(100_000).leak().as_bytes(), LIMITS);
    assert!(matches!(skipping.skip(), Err(Error::TooDeep)));
    // No stack is used, however deep the caller allows.
    let deep = Limits { depth: 100_000, ..LIMITS };
    assert_eq!(all_of(nested(100_000).as_bytes(), deep).unwrap().len(), 200_000);
    // Closing makes room again.
    assert!(events(&format!("[{0},{0}]", nested(LIMITS.depth - 1))).is_ok());
}

#[test]
fn a_string_past_its_limit_is_cut_or_dropped() {
    let limits = |text, long| Limits { text, long, ..LIMITS };
    let at_most = |document: &str, text, long| text_of(document, limits(text, long));
    assert_eq!(at_most("\"abcd\"", 4, LongText::Cut), ("abcd".into(), true));
    assert_eq!(at_most("\"abcde\"", 4, LongText::Cut), ("abcd".into(), false));
    assert_eq!(at_most("\"abcd\"", 4, LongText::Dropped), ("abcd".into(), true));
    assert_eq!(at_most("\"abcde\"", 4, LongText::Dropped), (String::new(), false));
    assert_eq!(at_most("\"\"", 0, LongText::Cut), (String::new(), true));
    assert_eq!(at_most("\"a\"", 0, LongText::Cut), (String::new(), false));
    // No character is cut in two, plain or escaped.
    assert_eq!(at_most("\"ab漢d\"", 4, LongText::Cut), ("ab".into(), false));
    assert_eq!(at_most("\"ab漢d\"", 5, LongText::Cut), ("ab漢".into(), false));
    assert_eq!(at_most(r#""ab\u6f22d""#, 4, LongText::Cut), ("ab".into(), false));
    assert_eq!(at_most(r#""abc\nd""#, 4, LongText::Cut), ("abc\n".into(), false));
}

#[test]
fn a_long_string_takes_no_more_room_than_its_limit() {
    let document = format!("[\"{}\",\"b\"]", "a".repeat(CHUNK_BYTES * 20));
    let mut reader = Reader::new(document.as_bytes(), LIMITS);
    assert_eq!(reader.pull().unwrap(), Some(Event::ArrayStart));
    let kept = "a".repeat(LIMITS.text);
    assert_eq!(reader.pull().unwrap(), Some(Event::Text(Text { text: &kept, is_whole: false })));
    assert!(reader.text.capacity() <= LIMITS.text * 4, "{}", reader.text.capacity());
    assert_eq!(reader.pull().unwrap(), Some(Event::Text(Text { text: "b", is_whole: true })));
    assert_eq!(Text { text: "b", is_whole: true }.whole(), Some("b"));
    assert_eq!(Text { text: "b", is_whole: false }.whole(), None);
}

#[test]
fn a_number_has_a_longest_form() {
    let digits = |count: usize| "1".repeat(count);
    assert!(events(&digits(NUMBER_BYTES)).is_ok());
    assert!(is_malformed(digits(NUMBER_BYTES + 1).as_bytes()));
}

#[test]
fn skipping_passes_exactly_one_value() {
    let document = r#"{"a":{"x":[1,{"y":"]}"}],"z":"\""},"b":[[],[2]],"c":"long","d":4,"e":[1,2]}"#;
    let mut reader = Reader::new(document.as_bytes(), LIMITS);
    assert_eq!(reader.pull().unwrap(), Some(Event::ObjectStart));
    for name in ["a", "b", "c"] {
        assert_eq!(reader.pull().unwrap(), Some(Event::Key(Text { text: name, is_whole: true })));
        reader.skip().unwrap();
        assert_eq!(reader.depth(), 1);
    }
    // Before a key, its value goes with it.
    reader.skip().unwrap();
    assert_eq!(reader.pull().map(|event| event.map(shown)).unwrap().unwrap(), "e:");
    assert_eq!(reader.pull().unwrap(), Some(Event::ArrayStart));
    reader.skip().unwrap();
    assert_eq!(reader.pull().unwrap(), Some(Event::Number("2")));
    // At an end, the end is what comes next.
    reader.skip().unwrap();
    assert_eq!(reader.depth(), 1);
    assert_eq!(reader.pull().unwrap(), Some(Event::ObjectEnd));
    assert_eq!(reader.pull().unwrap(), None);
    let mut whole = Reader::new(document.as_bytes(), LIMITS);
    whole.skip().unwrap();
    assert_eq!(whole.pull().unwrap(), None);
}

#[test]
fn skipping_keeps_no_text() {
    let document = format!("[\"{}\"]", "a".repeat(CHUNK_BYTES * 3));
    let mut reader = Reader::new(document.as_bytes(), Limits { text: CHUNK_BYTES * 4, ..LIMITS });
    reader.skip().unwrap();
    assert_eq!(reader.text.capacity(), 0);
}

#[test]
fn a_failing_source_is_its_own_error() {
    struct Broken(bool);
    impl Read for Broken {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.0 {
                return Err(io::ErrorKind::ConnectionReset.into());
            }
            self.0 = true;
            buffer[0] = b'[';
            Ok(1)
        }
    }
    let failed = all_of(Broken(false), LIMITS);
    assert!(matches!(failed, Err(Error::Source(error)) if error.kind() == io::ErrorKind::ConnectionReset));
}

#[test]
fn an_interrupted_read_is_asked_again() {
    struct Interrupted(u8);
    impl Read for Interrupted {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.0 += 1;
            match self.0 {
                1 => Err(io::ErrorKind::Interrupted.into()),
                2 => {
                    buffer[0] = b'1';
                    Ok(1)
                }
                _ => Ok(0),
            }
        }
    }
    assert_eq!(all_of(Interrupted(0), LIMITS).unwrap(), ["1"]);
}

#[test]
fn a_cancelled_read_ends_with_its_cause() {
    struct Cancelled;
    impl Read for Cancelled {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(Failure::Cancelled.io(io::ErrorKind::Interrupted))
        }
    }
    let failed = all_of(Cancelled, LIMITS);
    assert!(matches!(failed, Err(Error::Source(error)) if Failure::carried(&error) == Some(Failure::Cancelled)));
}

#[test]
fn skipped_text_is_passed_over_unchecked() {
    let bytes = b"{\"a\":\"\xff\xfe\"}";
    assert!(is_malformed(bytes) && Reader::new(&bytes[..], LIMITS).skip().is_ok());
}

#[test]
fn a_values_place_is_known_as_it_is_read() {
    // Longer than a chunk, so places cross one.
    let text = format!("[ {{\"a\": \"{}\"}} ,[2]]", "x".repeat(5000));
    let mut reader = Reader::new(text.as_bytes(), LIMITS);
    let mut places = Vec::new();
    while let Some(event) = reader.pull().unwrap() {
        let is_edge = matches!(event, Event::ObjectStart | Event::ObjectEnd | Event::ArrayStart | Event::ArrayEnd);
        places.extend(is_edge.then(|| reader.offset() as usize - 1));
    }
    let letters: Vec<u8> = places.iter().map(|at| text.as_bytes()[*at]).collect();
    assert_eq!(letters, *b"[{}[]]");
}
