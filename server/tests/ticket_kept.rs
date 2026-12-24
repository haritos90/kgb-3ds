//! Neither an uninstall nor an install's start deletes a ticket.

#![expect(clippy::expect_used, reason = "a failure here fails the test")]

use std::fs;

const CONSOLE: &str = "../app/src/plat/am.rs";

/// The function that starts at `head`, to its closing brace.
fn function<'a>(source: &'a str, head: &str) -> &'a str {
    let from = source.find(head).expect(head);
    source[from..].split("\n}\n").next().expect("its end")
}

#[test]
fn an_uninstall_and_the_start_of_an_install_leave_every_ticket() {
    let source = fs::read_to_string(CONSOLE).expect(CONSOLE);
    let uninstall = function(&source, "pub fn delete(");
    assert!(uninstall.contains("AM_DeleteTitle("), "the uninstall removes the title");
    assert!(!uninstall.contains("DeleteTicket"), "the uninstall must keep the ticket");
    let install = function(&source, "pub fn begin(");
    assert!(install.contains("AM_StartCiaInstall("), "the install starts here");
    assert!(!install.contains("DeleteTicket"), "an install that fails must leave the tickets");
}
