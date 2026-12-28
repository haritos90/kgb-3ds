//! Collection join index supporting key, crc:size and code lookups.

use std::cmp::Ordering;

use super::super::super::extras::collections::{Collection, SlotRank};
use super::super::super::extras::heapsort_by;
use super::super::retro::cmp_ascii_lower;
use super::super::{RetroRowRef, RetroTable, StorePlatform};

#[derive(Clone, Debug)]
pub(super) struct JoinedCollection {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) category: String,
    pub(super) slots: Box<[u32]>,
}

#[optimize(size)]
#[inline(never)]
pub(super) fn join_collections(
    platform: StorePlatform,
    table: &RetroTable,
    collections: &[Collection],
) -> (Vec<JoinedCollection>, Box<[(u32, u16)]>) {
    if collections.is_empty() || table.is_empty() {
        return (Vec::new(), Box::default());
    }
    let has_matching =
        collections.iter().any(|col| !col.entries.is_empty() && platform.matches_platform_key(&col.platform));
    if !has_matching {
        return (Vec::new(), Box::default());
    }

    let mut by_key: Vec<usize> = (0..table.len()).collect();
    heapsort_by(&mut by_key, |&lhs, &rhs| cmp_key_indices(table, lhs, rhs));

    let mut by_code: Vec<usize> =
        (0..table.len()).filter(|&idx| table.row(idx).and_then(RetroRowRef::code).is_some()).collect();
    heapsort_by(&mut by_code, |&lhs, &rhs| cmp_code_indices(table, lhs, rhs));

    let mut seen = vec![0u64; table.len().div_ceil(64)];
    let mut joined: Vec<JoinedCollection> = Vec::new();
    let mut tag_pairs: Vec<(u32, u16)> = Vec::new();

    for col in collections {
        if col.entries.is_empty() || !platform.matches_platform_key(&col.platform) {
            continue;
        }
        if joined.iter().any(|existing| existing.id == col.id) {
            continue;
        }
        let Ok(col_idx) = u16::try_from(joined.len()) else {
            break;
        };
        let mut raw_slots: Vec<(SlotRank, usize, u32)> = Vec::new();
        for (order, member) in col.entries.iter().enumerate() {
            if let Some(entry_idx) = find_member(table, &by_key, &by_code, &member.key)
                && let Ok(idx_u32) = u32::try_from(entry_idx)
            {
                raw_slots.push((member.rank, order, idx_u32));
            }
        }
        heapsort_by(&mut raw_slots, Ord::cmp);

        let mut slots = Vec::with_capacity(raw_slots.len());
        for &(_, _, idx) in &raw_slots {
            let word = (idx as usize) >> 6;
            let bit = 1u64 << (idx & 63);
            if (seen[word] & bit) == 0 {
                seen[word] |= bit;
                slots.push(idx);
                tag_pairs.push((idx, col_idx));
            }
        }
        for &idx in &slots {
            seen[(idx as usize) >> 6] = 0;
        }
        joined.push(JoinedCollection {
            id: col.id.clone(),
            title: col.title.clone(),
            category: col.category.clone(),
            slots: slots.into_boxed_slice(),
        });
    }

    heapsort_by(&mut tag_pairs, |lhs, rhs| {
        lhs.0.cmp(&rhs.0).then_with(|| joined[lhs.1 as usize].id.cmp(&joined[rhs.1 as usize].id))
    });
    tag_pairs.dedup();
    (joined, tag_pairs.into_boxed_slice())
}

#[optimize(size)]
fn cmp_key_indices(table: &RetroTable, lhs: usize, rhs: usize) -> Ordering {
    let lk = table.row(lhs).map_or("", RetroRowRef::key);
    let rk = table.row(rhs).map_or("", RetroRowRef::key);
    cmp_ascii_lower(lk, rk).then_with(|| lk.cmp(rk)).then_with(|| lhs.cmp(&rhs))
}

#[optimize(size)]
fn cmp_code_indices(table: &RetroTable, lhs: usize, rhs: usize) -> Ordering {
    let lc = table.row(lhs).and_then(RetroRowRef::code).unwrap_or("");
    let rc = table.row(rhs).and_then(RetroRowRef::code).unwrap_or("");
    cmp_ascii_lower(lc, rc).then_with(|| lc.cmp(rc)).then_with(|| lhs.cmp(&rhs))
}

#[optimize(size)]
fn find_member(table: &RetroTable, by_key: &[usize], by_code: &[usize], wanted: &str) -> Option<usize> {
    if wanted.is_empty() {
        return None;
    }
    if let Some(idx) = find_matching(table, by_key, wanted, false, None) {
        return Some(idx);
    }
    if let Some((crc, size_str)) = wanted.split_once(':')
        && !crc.is_empty()
        && let Some(size) = parse_u64_digits(size_str)
        && let Some(idx) = find_matching(table, by_key, crc, false, Some(size))
    {
        return Some(idx);
    }
    if !by_code.is_empty() {
        return find_matching(table, by_code, wanted, true, None);
    }
    None
}

#[optimize(size)]
fn row_field(row: RetroRowRef<'_>, by_code: bool) -> Option<&str> {
    if by_code { row.code() } else { Some(row.key()) }
}

#[optimize(size)]
#[inline(never)]
fn find_matching(
    table: &RetroTable,
    sorted: &[usize],
    wanted: &str,
    by_code: bool,
    size_filter: Option<u64>,
) -> Option<usize> {
    let start = sorted.partition_point(|&i| {
        table.row(i).and_then(|row| row_field(row, by_code)).is_some_and(|val| cmp_ascii_lower(val, wanted).is_lt())
    });
    let mut fallback = None;
    for &idx in &sorted[start..] {
        let Some(row) = table.row(idx) else {
            break;
        };
        let Some(val) = row_field(row, by_code) else {
            break;
        };
        if !val.eq_ignore_ascii_case(wanted) {
            break;
        }
        if size_filter.is_some_and(|size| row.size() != Some(size)) {
            continue;
        }
        if val == wanted {
            return Some(idx);
        }
        if fallback.is_none() {
            fallback = Some(idx);
        }
    }
    fallback
}

fn parse_u64_digits(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}
