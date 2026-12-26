//! Every change in the installs wakes all who wait.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

#[expect(dead_code, reason = "the rule tests use the rest")]
mod source;

use source::{Source, sources};

/// Its waiters share a variable: one wake may reach another.
const INSTALLS: &str = "server/src/install/";

#[test]
fn no_install_wakes_only_one_waiter() {
    let installs: Vec<Source> = sources().into_iter().filter(|source| source.path.starts_with(INSTALLS)).collect();
    let naming = |call: &str| -> Vec<&str> {
        installs.iter().filter(|source| source.text.contains(call)).map(|source| source.path.as_str()).collect()
    };
    assert!(!naming("notify_all").is_empty(), "{INSTALLS} is not read, or wakes nobody");
    assert_eq!(naming("notify_one"), [""; 0], "it may wake a converted install, and not the queue's thread");
}
