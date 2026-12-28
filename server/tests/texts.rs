//! Texts a person reads come from the tables, not code.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

#[expect(dead_code, reason = "the text rules read only literals")]
mod lexer;
#[expect(dead_code, reason = "the rule tests use the rest")]
mod source;
#[path = "../../lang/table.rs"]
#[expect(dead_code, reason = "the build scripts use the rest")]
mod table;
#[path = "../../tools/tsv.rs"]
#[expect(dead_code, clippy::panic, clippy::print_stdout, reason = "build table helper")]
mod tsv;

use std::collections::HashSet;

use lexer::lexed;
use source::{Source, arguments, calls, second, sources};
use table::without_gaps;

/// The one file that keeps a system's own words.
const FREE_TEXT_HOME: &str = "server/src/failure.rs";
/// Bindings that hold an error.
const ERROR_BINDINGS: [&str; 7] = ["e", "err", "error", "failure", "fault", "why", "inner"];

/// Handler errors that took free text.
const FREE_TEXT_CALLS: &[&str] =
    &["Error::bad_request(", "Error::forbidden(", "Error::not_found(", "Error::conflict(", "Error::unsupported("];

/// Words in code that are wire text: file, start, why.
const WIRE_WORDS: &[(&str, &str, &str)] = &[
    ("server/src/http/reply.rs", "", "HTTP reason phrases"),
    ("server/src/dav/props.rs", "<", "WebDAV XML"),
    ("server/src/time.rs", "", "dates as HTTP and the settings file write them"),
    ("server/src/web.rs", "default-src", "the pages' content security policy"),
    ("server/src/web.rs", "Vary", "a header name"),
    ("server/src/dav/get.rs", "sandbox;", "the file view's content security policy"),
    ("server/src/dav/mod.rs", "Allow", "a header name"),
    ("server/src/router.rs", "Allow", "a header name"),
    ("server/src/auth.rs", "Basic realm", "the sign-in challenge header"),
    ("server/src/auth.rs", "Location", "a header name"),
    ("server/src/net.rs", "HTTP/1.1 503", "the busy reply, written before any handler runs"),
    ("server/src/smdh.rs", "PEGI PRT", "a rating board's own name"),
    ("server/src/wrap/kct.rs", "Zlib", "a license tag in KCT1 metadata"),
    ("server/src/homebrew/known.rs", "TWiLight Menu++", "an app's own name, as the table writes it"),
    ("server/src/titles/launcher.rs", "Homebrew Menu", "a launcher's own name, as its file states it"),
    ("server/src/titles/launcher.rs", "The Pirate Launcher", "an app's own name, as the table writes it"),
    ("server/src/storage/game_card.rs", "Save data", "a folder name in the card's file system"),
    ("server/src/emu/detect.rs", "/retroarch/cores/savefiles/", "RetroArch core save folder names"),
    ("server/src/install/slot.rs", "only a direct install", "a debug assertion"),
    ("server/src/host/system.rs", "Host", "the computer stand-in's model"),
    ("server/src/x509/handshake.rs", "TLS 1.3", "the context a TLS 1.3 server signs"),
    ("server/src/net/tls12/keys.rs", "", "the labels TLS 1.2 key derivation hashes"),
    ("server/src/music/vorbis.rs", "ALBUM ARTIST", "a Vorbis comment field name"),
    ("server/src/store/prose.rs", "Full Changelog", "GitHub's own line in release notes"),
    ("server/src/store/prose.rs", "made their", "GitHub's own line in release notes"),
    ("server/src/store/prose.rs", "New Contributors", "GitHub's own line in release notes"),
    ("app/src/plat/pxi.rs", ".", "assembler directives"),
    ("app/src/plat/pxi.rs", "bx", "an ARM instruction"),
];

/// Whether a literal reads as words: `Cancel`, `game card`, `Wait…`.
fn reads_as_words(literal: &str) -> bool {
    let bare = without_gaps(literal);
    let mut letters = bare.chars();
    let is_capital_word = letters.next().is_some_and(|first| first.is_ascii_uppercase())
        && bare.len() > 1
        && letters.all(|letter| letter.is_ascii_lowercase());
    let before = |at: usize| bare[..at].chars().rev().take_while(char::is_ascii_alphabetic).count();
    let after = |at: usize| bare[at + 1..].chars().take_while(char::is_ascii_alphabetic).count();
    let is_phrase = bare.match_indices(' ').any(|(at, _)| before(at) >= 2 && after(at) >= 2);
    let is_trailing =
        bare.strip_suffix('…').is_some_and(|text| text.ends_with(|letter: char| letter.is_ascii_alphabetic()));
    is_capital_word || is_phrase || is_trailing
}

fn is_wire(path: &str, literal: &str) -> bool {
    WIRE_WORDS.iter().any(|(file, start, _)| *file == path && literal.starts_with(start))
}

/// Shipped code: what each crate's `src` holds, tests aside.
fn is_shipped(source: &Source) -> bool {
    source.path.contains("/src/") && !source.is_test()
}

#[test]
fn words_read_as_words_and_codes_do_not() {
    let words = ["Cancel", "game card", "Wi-Fi status", "Wait…", "copy {} files to", "No Content"];
    let codes = ["gzip", "ptm:sysm", "{} {}", "HH:MM", "3DS", "New 3DS", "DS", "a b", "x-requested-with", "…", "{}…"];
    assert!(words.iter().all(|word| reads_as_words(word)), "{words:?}");
    assert!(codes.iter().all(|code| !reads_as_words(code)), "{codes:?}");
}

#[test]
fn words_come_from_the_tables() {
    let spelled = |source: &Source| -> Vec<String> {
        let literals = lexed(source.shipped()).literals.into_iter().filter(|literal| !literal.in_attribute);
        let words = literals.filter(|literal| reads_as_words(literal.text) && !is_wire(&source.path, literal.text));
        words.map(|literal| format!("{}:{}: {:?}", source.path, literal.line, literal.text)).collect()
    };
    let faults: Vec<String> = sources().iter().filter(|source| is_shipped(source)).flat_map(spelled).collect();
    assert!(faults.is_empty(), "words in code; give them rows in lang/translations.tsv: {faults:#?}");
}

#[test]
fn every_wire_place_still_holds_its_words() {
    let sources = sources();
    let holds = |(file, start, _): &&(&str, &str, &str)| {
        let source = sources.iter().find(|source| source.path == *file);
        let literals = source.map(|source| {
            lexed(source.shipped()).literals.into_iter().map(|literal| literal.text.to_string()).collect::<Vec<_>>()
        });
        literals.unwrap_or_default().iter().any(|literal| reads_as_words(literal) && literal.starts_with(start))
    };
    let stale: Vec<String> = WIRE_WORDS
        .iter()
        .filter(|place| !holds(place))
        .map(|(file, start, why)| format!("{file}: `{start}` ({why})"))
        .collect();
    assert!(stale.is_empty(), "wire places that no longer need it: {stale:#?}");
}

/// The type a `Result<...>` fails with, from its parameters.
fn failing_type(rest: &str) -> Option<&str> {
    let (mut depth, mut comma, mut before) = (0usize, None, ' ');
    for (at, character) in rest.char_indices() {
        match character {
            '<' | '(' => depth += 1,
            '>' if before == '-' => {}
            '>' | ')' if depth == 0 => return comma.map(|from| rest[from..at].trim()),
            '>' | ')' => depth -= 1,
            ',' if depth == 0 => comma = Some(at + 1),
            _ => {}
        }
        before = character;
    }
    None
}

/// Each `Result<...>` in `text`, from its parameters.
fn results(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices("Result<").map(|(at, _)| &text[at + "Result<".len()..])
}

/// Whether a value is a literal or `format!` with words.
fn has_words(value: &str) -> bool {
    let value = value.trim_start();
    let value = value.strip_prefix("format!(").map_or(value, str::trim_start);
    let Some(literal) = value.strip_prefix('"').and_then(|rest| rest.split('"').next()) else { return false };
    let mut depth = 0usize;
    literal.chars().any(|character| {
        match character {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0 && character.is_ascii_alphabetic()
    })
}

/// Whether a message is a literal, `format!` or error text.
fn is_message(value: &str) -> bool {
    value.starts_with('"') || value.starts_with("format!(") || value.contains(".to_string()")
}

/// Error types: what a `Result` fails with, or implements `Error`.
fn error_types(sources: &[Source]) -> HashSet<String> {
    let mut names = HashSet::new();
    for text in sources.iter().filter(|source| !source.is_test()).map(Source::shipped) {
        names.extend(results(text).filter_map(failing_type).map(str::to_string));
        let implementing = text.split("Error for ").skip(1);
        names.extend(implementing.filter_map(|rest| rest.split([' ', '<']).next()).map(str::to_string));
    }
    let is_type = |name: &String| name.starts_with(|character: char| character.is_ascii_uppercase());
    names.retain(|name| is_type(name) && name.chars().all(|character| character.is_ascii_alphanumeric()));
    names
}

/// The errors in `text` that carry free text.
fn free_text_errors(text: &str, error_types: &HashSet<String>) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let quoted = |arguments: &str| arguments.lines().next().unwrap_or_default().to_string();
    found.extend(calls(text, "io::Error::new(").filter(|arguments| is_message(second(arguments))).map(quoted));
    found.extend(calls(text, "io::Error::other(").filter(|arguments| is_message(arguments.trim_start())).map(quoted));
    found.extend(calls(text, "io_with(").filter(|arguments| has_words(second(arguments))).map(quoted));
    found.extend(calls(text, "detail: Some(").filter(|arguments| has_words(arguments)).map(quoted));
    for name in error_types.iter().filter(|name| name.as_str() != "String") {
        let path = format!("{name}::");
        let variants = text.match_indices(&path).map(|(at, _)| &text[at + path.len()..]);
        let built = variants.filter(|rest| rest.starts_with(|character: char| character.is_ascii_uppercase()));
        let literal = built.filter_map(|rest| rest.split_once('(')).filter(|(variant, _)| !variant.contains(' '));
        found.extend(
            literal.filter(|(_, rest)| has_words(arguments(rest))).map(|(variant, _)| format!("{name}::{variant}")),
        );
    }
    let after_name =
        |at: usize| !text[..at].ends_with(|character: char| character.is_ascii_alphanumeric() || character == '_');
    for binding in ERROR_BINDINGS {
        let named = format!("{binding}.to_string()");
        found.extend(text.match_indices(&named).filter(|(at, _)| after_name(*at)).map(|_| named.clone()));
    }
    found.extend(results(text).filter(|rest| failing_type(rest) == Some("String")).map(|_| "Result<_, String>".into()));
    let takes_text =
        |signature: &&str| [": &str", ": &'static str", ": String"].iter().any(|typed| signature.contains(typed));
    let signatures = text.split("fn ").skip(1).filter_map(|rest| rest.split('{').next());
    found.extend(signatures.filter(|signature| signature.contains("-> io::Error")).filter(takes_text).map(quoted));
    found
}

#[test]
fn failures_come_from_the_table() {
    let sources = sources();
    let shipped = || sources.iter().filter(|source| !source.is_test());
    let calls: Vec<String> = shipped()
        .flat_map(|source| {
            FREE_TEXT_CALLS
                .iter()
                .filter(|call| source.shipped().contains(**call))
                .map(|call| format!("{}: {call}", source.path))
        })
        .collect();
    assert!(calls.is_empty(), "free text in a handler error, add a row to server/failures.tsv: {calls:#?}");
    let numbered: Vec<&str> = shipped()
        .filter(|source| {
            source
                .shipped()
                .split("Error::new(")
                .skip(1)
                .any(|rest| rest.starts_with(|character: char| character.is_ascii_digit()))
        })
        .map(|source| source.path.as_str())
        .collect();
    assert!(numbered.is_empty(), "a status with free text, use a Failure: {numbered:?}");
    let types = error_types(&sources);
    let carried = |source: &Source| -> Vec<String> {
        free_text_errors(source.shipped(), &types)
            .into_iter()
            .map(|error| format!("{}: {error}", source.path))
            .collect()
    };
    let faults: Vec<String> = shipped().filter(|source| source.path != FREE_TEXT_HOME).flat_map(carried).collect();
    assert!(faults.is_empty(), "errors with free text; give them a row in server/failures.tsv: {faults:#?}");
}

#[test]
fn free_text_is_found_in_every_carrier() {
    let types = HashSet::from(["FetchError".to_string()]);
    let count = |text: &str| free_text_errors(text, &types).len();
    assert_eq!(count(r#"io::Error::new(kind, "lost") io::Error::new(kind, Failure::X)"#), 1);
    assert_eq!(count(r#"io::Error::other(format!("{e}")) io::Error::other(e.to_string()) io::Error::other(x)"#), 3);
    assert_eq!(count(r#"X.io_with(kind, format!("at {at}")) X.io_with(kind, format!("{at:#x}"))"#), 1);
    assert_eq!(count(r#"Fault { detail: Some("gone".into()) } FetchError::Tls("bad".into()) FetchError::Tls(n)"#), 2);
    assert_eq!(count("let why = e.to_string(); let n = size.to_string();"), 1);
    assert_eq!(count("fn f() -> Result<(), String> {} fn g(why: &'static str) -> io::Error {}"), 2);
}
