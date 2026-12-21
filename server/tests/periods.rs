//! Periods: each one is named once, in a period home.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

#[expect(dead_code, reason = "the rule tests use the rest")]
mod source;

use source::{Source, sources};

/// The two homes of periods, one per crate.
const HOMES: [&str; 2] = ["app/src/period.rs", "server/src/period.rs"];
/// Measured on the console; they stay beside their code.
const MEASURED: [&str; 5] = [
    "server/src/net/waits.rs",
    "server/src/platform/pacing.rs",
    "server/src/http/socket.rs",
    "server/src/pump/",
    "app/src/plat/poll.rs",
];
/// The host stand-in paces itself.
const STAND_IN: &str = "server/src/host/";

fn is_home(path: &str) -> bool {
    HOMES.iter().chain(&MEASURED).chain([&STAND_IN]).any(|home| path.starts_with(home))
}

/// Periods written as numbers or declared as constants.
fn periods(text: &str) -> Vec<String> {
    let literal = text.match_indices("Duration::from_").filter_map(|(at, call)| {
        let rest = &text[at + call.len()..];
        let argument = rest.trim_start_matches(|character: char| character.is_ascii_lowercase()).strip_prefix('(')?;
        argument
            .starts_with(|character: char| character.is_ascii_digit())
            .then(|| rest.split(')').next().unwrap().to_string())
    });
    let is_constant = |name: &str| {
        name.chars().all(|character| character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_')
    };
    let declared = text.lines().filter(move |line| {
        let declaration = line.split_once("const ").and_then(|(_, rest)| rest.split_once(':'));
        declaration.is_some_and(|(name, kind)| {
            let kind = kind.trim_start().trim_start_matches('[').trim_start_matches("std::time::");
            is_constant(name) && kind.starts_with("Duration")
        })
    });
    literal.chain(declared.map(str::to_string)).collect()
}

#[test]
fn periods_are_named_in_their_homes() {
    let stray = |source: &Source| {
        let found = periods(source.shipped());
        (!found.is_empty()).then(|| format!("{}: {found:?}", source.path))
    };
    let faults: Vec<String> =
        sources().iter().filter(|source| !source.is_test() && !is_home(&source.path)).filter_map(stray).collect();
    assert!(faults.is_empty(), "periods outside their homes: {faults:#?}");
}

#[test]
fn every_period_says_why() {
    let sources = sources();
    let homes = sources.iter().filter(|source| HOMES.contains(&source.path.as_str()));
    let unsaid = homes.flat_map(|source| {
        let lines: Vec<&str> = source.text.lines().collect();
        let is_said = |above: &str| above.starts_with("///") || above.starts_with("pub const ");
        let bare = lines.windows(2).filter(|pair| pair[1].starts_with("pub const ") && !is_said(pair[0]));
        bare.map(|pair| format!("{}: {}", source.path, pair[1])).collect::<Vec<_>>()
    });
    let faults: Vec<String> = unsaid.collect();
    assert!(faults.is_empty(), "periods without a reason: {faults:#?}");
    // One home per crate, both present.
    let mut crates: Vec<&str> =
        sources.iter().filter(|source| HOMES.contains(&source.path.as_str())).map(Source::crate_name).collect();
    crates.dedup();
    assert_eq!(crates, ["app", "server"]);
}

#[test]
fn periods_are_found_as_numbers_and_as_constants() {
    let text = "const PAUSE: Duration = Duration::from_millis(5);\nlet x = Duration::from_secs(n);\n";
    assert_eq!(periods(text).len(), 2);
    assert!(periods("let wait = Duration::from_millis(u64::from(pause_ms));").is_empty());
    assert!(periods("pub const fn new(first: Duration) -> Backoff {").is_empty());
}
