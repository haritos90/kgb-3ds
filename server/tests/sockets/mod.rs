//! The server's socket calls, and the locks around them.

use std::fs;

use crate::hits;
use crate::scan::{find_function_body, locked_parts, strip_comments_and_strings};
use crate::source::{Source, root, sources};

/// The server's socket calls, and what makes them.
const SOCKET_PATTERNS: &[&str] = &[
    ".accept(",
    ".peek(",
    ".read(",
    ".readable(",
    ".set_nonblocking(",
    ".shutdown(",
    ".tune(",
    ".writable(",
    ".write(",
    ".write_all(",
    "closing.",
    "drop(listener)",
    "end_connections(",
    "turn_away(",
];

/// Holds its lock over socket calls; its threads may wait.
const CLOSING: &str = "server/src/net/closing.rs";

/// Socket calls that `code` makes under a lock.
fn sockets_under_locks(code: &str) -> Vec<String> {
    let found = locked_parts(code).into_iter().flat_map(|part| hits(&part, SOCKET_PATTERNS));
    found.map(|(_, call)| call).collect()
}

#[test]
fn a_socket_call_under_a_lock_is_found() {
    let sample = r"
        fn look(pool: &Pool) -> bool {
            let mut queue = pool.queue.locked();
            if queue.is_full() {
                drop(queue);
                first.shutdown(how);
                return false;
            }
            second.shutdown(how);
            drop(queue);
            third.shutdown(how);
            for stream in pool.open.locked().values() {
                fourth.shutdown(how);
            }
            if pool.open.locked().is_empty() {
                fifth.shutdown(how);
            }
            pool.open.locked().retain(|stream| {
                sixth.shutdown(how)
            });
            seventh.shutdown(how);
            pool.queue.locked().is_empty()
        }
        fn next() { eighth.shutdown(how); }
    ";
    let found = sockets_under_locks(sample).join(" ");
    let named = |name: &&str| found.contains(&format!("({name}."));
    let names = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth"];
    assert_eq!(names.into_iter().filter(named).collect::<Vec<_>>(), ["second", "fourth", "sixth"], "{found}");
}

#[test]
fn no_socket_is_called_under_a_lock_of_the_server() {
    let is_net = |path: &str| path == "server/src/net.rs" || path.starts_with("server/src/net/");
    let net = |source: &&Source| is_net(&source.path) && source.path != CLOSING && !source.is_test();
    for source in sources().iter().filter(net) {
        let found = sockets_under_locks(&strip_comments_and_strings(source.shipped()));
        assert!(found.is_empty(), "{}: {found:#?}", source.path);
    }
}

#[test]
fn halting_the_server_takes_no_lock_and_calls_no_socket() {
    for file in ["server/src/net.rs", "server/src/mdns/mod.rs"] {
        let code = strip_comments_and_strings(&fs::read_to_string(root().join(file)).unwrap());
        let (open, end) = find_function_body(&code, "halt").expect(file);
        let found: Vec<_> = [SOCKET_PATTERNS, &[".locked()", "release(", "wait("]]
            .iter()
            .flat_map(|patterns| hits(&code[open..end], patterns))
            .collect();
        assert!(found.is_empty(), "{file}: {found:#?}");
    }
}
