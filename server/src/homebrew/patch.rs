//! A patch from `tools/homebrew.py`, leading one table to the next.

use std::collections::BTreeSet;

use sha2::{Digest, Sha256};

use super::{HEADER, Releases};
use crate::bytes::hex;

/// Patches on the data branch, named by old hash.
pub const PATCH_DIR: &str = "patches";
/// Ends a patch's name.
pub const PATCH_SUFFIX: &str = ".txt.gz";
/// Most bytes of a patch unpacked, as for a table.
pub const MAX_PATCH_BYTES: usize = 1 << 20;
const FROM: &str = "from ";
const TO: &str = "to ";
const REMOVE: char = '-';
const ADD: char = '+';

/// What `patch` makes of `kept`, if that hashes to `to`.
pub fn apply(kept: &str, patch: &str, from: &str, to: &str) -> Option<String> {
    let mut lines = patch.lines();
    let [from_line, to_line, checked] = [lines.next()?, lines.next()?, lines.next()?];
    let named = from_line.strip_prefix(FROM) == Some(from) && to_line.strip_prefix(TO) == Some(to);
    if !named || Releases::checked_in(checked) == 0 {
        return None;
    }
    let mut kept_lines = kept.lines();
    if Releases::checked_in(kept_lines.next()?) == 0 || kept_lines.next()? != HEADER {
        return None;
    }
    let mut rows: BTreeSet<&str> = kept_lines.collect();
    let edits: Vec<&str> = lines.collect();
    for row in edits.iter().filter_map(|edit| edit.strip_prefix(REMOVE)) {
        rows.remove(row).then_some(())?;
    }
    for row in edits.iter().filter_map(|edit| edit.strip_prefix(ADD)) {
        rows.insert(row).then_some(())?;
    }
    if edits.iter().any(|edit| !edit.starts_with([REMOVE, ADD])) {
        return None;
    }
    let table = [checked, HEADER].into_iter().chain(rows).flat_map(|line| [line, "\n"]).collect::<String>();
    hex(&Sha256::digest(table.as_bytes())).eq_ignore_ascii_case(to).then_some(table)
}

#[cfg(test)]
mod tests;
