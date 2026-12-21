//! Uninstall keeps the ticket; install clears the old one.

#![expect(clippy::expect_used, reason = "a failure here fails the test")]

use std::fs;

const CONSOLE: &str = "../app/src/plat/am.rs";

/// The function that starts at `head`, to its closing brace.
fn function<'a>(source: &'a str, head: &str) -> &'a str {
    let from = source.find(head).expect(head);
    source[from..].split("\n}\n").next().expect("its end")
}

#[test]
fn an_uninstall_leaves_the_ticket_and_an_install_still_clears_the_old_one() {
    let source = fs::read_to_string(CONSOLE).expect(CONSOLE);
    let uninstall = function(&source, "pub fn delete(");
    assert!(uninstall.contains("AM_DeleteTitle("), "the uninstall removes the title");
    assert!(!uninstall.contains("DeleteTicket"), "the uninstall must keep the ticket");
    let install = function(&source, "pub fn begin(");
    assert!(install.contains("AM_DeleteTicket("), "an install clears the old ticket first");
}
