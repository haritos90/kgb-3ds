//! Only a link hop may fall back to TLS 1.2.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

#[expect(dead_code, reason = "the rule tests use the rest")]
mod source;

use source::{Source, sources};

/// The client whose link hop alone may call `hop`.
const CLIENT: &str = "app/src/plat/http.rs";
const LINK: &str = "\n    pub fn link(";
/// The one place a TLS 1.2 handshake starts.
const HOP: &str = "server/src/net/tls12/hop.rs";

/// Where `call` starts as a whole word in shipped text.
fn calls<'a>(file: &'a Source, call: &'a str) -> impl Iterator<Item = usize> + 'a {
    let shipped = file.shipped();
    let is_word_start =
        move |at: usize| !shipped[..at].ends_with(|character: char| character.is_alphanumeric() || character == '_');
    shipped.match_indices(call).map(|(at, _)| at).filter(move |at| is_word_start(*at))
}

/// A method's body: up to its brace at four spaces.
fn body(text: &str, start: usize) -> std::ops::Range<usize> {
    start..start + text[start..].find("\n    }\n").unwrap()
}

#[test]
fn only_a_links_hop_reaches_tls12() {
    let files: Vec<Source> = sources().into_iter().filter(|file| !file.is_test()).collect();
    let mut hops = Vec::new();
    let mut handshakes = Vec::new();
    for file in &files {
        hops.extend(calls(file, "hop(").map(|at| (file.path.clone(), at)));
        handshakes.extend(calls(file, "Tls12::connect(").map(|_| file.path.clone()));
    }
    let client = files.iter().find(|file| file.path == CLIENT).unwrap();
    let link = body(client.shipped(), client.shipped().find(LINK).unwrap());
    assert_eq!(hops.len(), 1, "one hop call, in the link client: {hops:?}");
    assert!(hops[0].0 == CLIENT && link.contains(&hops[0].1), "the hop call is outside `link`: {hops:?}");
    assert_eq!(handshakes, [HOP], "TLS 1.2 starts only in the hop");
}

#[test]
fn tls12_internals_stay_crate_private() {
    let module = sources().into_iter().find(|file| file.path == "server/src/net/tls12.rs").unwrap();
    let exposed: Vec<&str> = module.shipped().lines().filter(|line| line.starts_with("pub ")).collect();
    assert_eq!(
        exposed,
        ["pub use self::hop::{Dial, Duplex, Modern, Refusal, Talk, hop};", "pub use self::keys::Suite;"],
        "only the link hop surface is public outside server",
    );
}
