//! The message table's generator, run on rows made here.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

#[path = "../messages.rs"]
#[expect(dead_code, reason = "the tests read rows and write no code")]
mod messages;
#[path = "../../lang/table.rs"]
#[expect(dead_code, reason = "the generator reads only the gaps of its texts")]
mod table;
#[path = "../../tools/tsv.rs"]
#[expect(dead_code, clippy::panic, clippy::print_stdout, reason = "build table helper")]
mod tsv;
