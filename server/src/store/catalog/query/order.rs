//! Zero-allocation catalog filtering, rank lookup and unstable sorting helpers.

use std::cmp::Ordering;

use lang::search::{Terms, plain};

use super::super::super::extras::ranks::{RankEntry, RanksTable};
use super::{CatalogEntry, Query, ShelfKind, StoreSort};

const MAX_RANK_KEY_LEN: usize = 64;

#[inline(never)]
pub(super) fn lookup_rank(table: &RanksTable, key: &str) -> Option<RankEntry> {
    if let Some(found) = table.lookup(key) {
        return Some(found);
    }
    if key.len() > MAX_RANK_KEY_LEN || !key.is_ascii() {
        return None;
    }
    let mut buf = [0u8; MAX_RANK_KEY_LEN];
    if key.bytes().any(|byte| byte.is_ascii_lowercase()) {
        for (slot, byte) in buf.iter_mut().zip(key.bytes()) {
            *slot = byte.to_ascii_uppercase();
        }
        if let Ok(upper) = std::str::from_utf8(&buf[..key.len()])
            && let Some(found) = table.lookup(upper)
        {
            return Some(found);
        }
    }
    if key.bytes().any(|byte| byte.is_ascii_uppercase()) {
        for (slot, byte) in buf.iter_mut().zip(key.bytes()) {
            *slot = byte.to_ascii_lowercase();
        }
        if let Ok(lower) = std::str::from_utf8(&buf[..key.len()]) {
            return table.lookup(lower);
        }
    }
    None
}

pub(super) fn matches_shelf(entry: &CatalogEntry, shelf: ShelfKind<'_>) -> bool {
    match shelf {
        ShelfKind::All => true,
        ShelfKind::MostPopular => entry.pop_rank.is_some(),
        ShelfKind::TopRated => entry.rating_tenths.is_some(),
        ShelfKind::Achievements => entry.has_achievements(),
        ShelfKind::Collection(_) => false,
    }
}

pub(super) fn matches_common(entry: &CatalogEntry, query: &Query<'_>, terms: &Terms) -> bool {
    if !query.include_hacks && entry.is_hack {
        return false;
    }
    if let Some(wanted) = query.region
        && !wanted.is_empty()
        && !matches_region(&entry.region, wanted)
    {
        return false;
    }
    if terms.is_empty() {
        return true;
    }
    let mut yr_buf = [0u8; 5];
    let yr_str = entry.year.map_or("", |yr| format_u16_buf(yr, &mut yr_buf));
    terms.matches(&[&entry.name, &entry.region, yr_str, &entry.key])
}

fn matches_region(entry_region: &str, wanted: &str) -> bool {
    if entry_region.eq_ignore_ascii_case(wanted) {
        return true;
    }
    entry_region.split([',', '|', '/', ' ']).any(|part| !part.is_empty() && part.eq_ignore_ascii_case(wanted))
}

fn format_u16_buf(mut val: u16, buf: &mut [u8; 5]) -> &str {
    let mut pos = buf.len();
    loop {
        pos -= 1;
        buf[pos] = b'0' + (val % 10) as u8;
        val /= 10;
        if val == 0 {
            break;
        }
    }
    std::str::from_utf8(&buf[pos..]).unwrap_or("")
}

#[inline(never)]
pub(super) fn sort_indices(entries: &[CatalogEntry], indices: &mut [usize], sort: StoreSort) {
    indices.sort_unstable_by(|lhs, rhs| cmp_entries(&entries[*lhs], &entries[*rhs], sort));
}

fn cmp_entries(lhs: &CatalogEntry, rhs: &CatalogEntry, sort: StoreSort) -> Ordering {
    match sort {
        StoreSort::Popular => cmp_opt_asc(lhs.pop_rank, rhs.pop_rank).then_with(|| cmp_name(lhs, rhs)),
        StoreSort::Rating => cmp_opt_desc(lhs.rating_tenths, rhs.rating_tenths)
            .then_with(|| cmp_opt_asc(lhs.pop_rank, rhs.pop_rank))
            .then_with(|| cmp_name(lhs, rhs)),
        StoreSort::Achievements => (!lhs.has_achievements())
            .cmp(&(!rhs.has_achievements()))
            .then_with(|| rhs.ra_users.unwrap_or(0).cmp(&lhs.ra_users.unwrap_or(0)))
            .then_with(|| rhs.ra_pts.cmp(&lhs.ra_pts))
            .then_with(|| rhs.ra_achievements.cmp(&lhs.ra_achievements))
            .then_with(|| cmp_name(lhs, rhs)),
        StoreSort::Name => cmp_name(lhs, rhs),
        StoreSort::YearNewest => cmp_opt_desc(lhs.year, rhs.year).then_with(|| cmp_name(lhs, rhs)),
        StoreSort::YearOldest => cmp_opt_asc(lhs.year, rhs.year).then_with(|| cmp_name(lhs, rhs)),
    }
}

fn cmp_opt_asc<T: Copy + Ord>(lhs: Option<T>, rhs: Option<T>) -> Ordering {
    lhs.is_none().cmp(&rhs.is_none()).then_with(|| lhs.cmp(&rhs))
}

fn cmp_opt_desc<T: Copy + Ord>(lhs: Option<T>, rhs: Option<T>) -> Ordering {
    lhs.is_none().cmp(&rhs.is_none()).then_with(|| rhs.cmp(&lhs))
}

pub(super) fn cmp_name(lhs: &CatalogEntry, rhs: &CatalogEntry) -> Ordering {
    cmp_folded(&lhs.name, &rhs.name).then_with(|| lhs.key.cmp(&rhs.key))
}

fn cmp_folded(lhs: &str, rhs: &str) -> Ordering {
    if lhs.is_ascii() && rhs.is_ascii() { cmp_ascii_lower(lhs, rhs) } else { plain(lhs).cmp(plain(rhs)) }
}

pub(super) fn cmp_ascii_lower(lhs: &str, rhs: &str) -> Ordering {
    lhs.bytes().map(|byte| byte.to_ascii_lowercase()).cmp(rhs.bytes().map(|byte| byte.to_ascii_lowercase()))
}
