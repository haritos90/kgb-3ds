//! Zero-allocation catalog filtering, rank lookup and unstable sorting helpers.

use std::cmp::Ordering;

use lang::search::{Terms, plain};

use super::super::super::extras::ranks::{RankEntry, RanksTable};
use super::super::retro::cmp_ascii_lower;
use super::super::{RetroRowRef, RetroTable};
use super::{Query, ShelfKind, StoreSort};

const MAX_RANK_KEY_LEN: usize = 64;
const JOIN_HAS_POP: u8 = 1 << 0;
const JOIN_HAS_RATING: u8 = 1 << 1;
const JOIN_HAS_RA_USERS: u8 = 1 << 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PackedJoinRank {
    pop_rank: u32,
    pub(super) ra_pts: u32,
    ra_users: u32,
    pub(super) badges_mask: u32,
    rating_tenths: u16,
    pub(super) ra_achievements: u16,
    present: u8,
}

impl PackedJoinRank {
    pub(super) fn from_entry(entry: &RankEntry) -> PackedJoinRank {
        let mut present = 0u8;
        if entry.pop_rank.is_some() {
            present |= JOIN_HAS_POP;
        }
        if entry.critic_score.is_some() {
            present |= JOIN_HAS_RATING;
        }
        if entry.ra_players.is_some() {
            present |= JOIN_HAS_RA_USERS;
        }
        PackedJoinRank {
            pop_rank: entry.pop_rank.unwrap_or(0),
            ra_pts: entry.ra_points,
            ra_users: entry.ra_players.unwrap_or(0),
            badges_mask: entry.badges_mask,
            rating_tenths: entry.critic_score.unwrap_or(0),
            ra_achievements: entry.ra_achievements,
            present,
        }
    }

    pub(super) const fn pop_rank(self) -> Option<u32> {
        if (self.present & JOIN_HAS_POP) != 0 { Some(self.pop_rank) } else { None }
    }

    pub(super) const fn rating_tenths(self) -> Option<u16> {
        if (self.present & JOIN_HAS_RATING) != 0 { Some(self.rating_tenths) } else { None }
    }

    pub(super) const fn ra_users(self) -> Option<u32> {
        if (self.present & JOIN_HAS_RA_USERS) != 0 { Some(self.ra_users) } else { None }
    }

    pub(super) const fn has_achievements(self) -> bool {
        self.ra_pts > 0 || self.ra_achievements > 0 || ((self.present & JOIN_HAS_RA_USERS) != 0 && self.ra_users > 0)
    }

    pub(super) fn or_fallback(mut self, other: PackedJoinRank) -> PackedJoinRank {
        if self.pop_rank().is_none() && other.pop_rank().is_some() {
            self.pop_rank = other.pop_rank;
            self.present |= JOIN_HAS_POP;
        }
        if self.rating_tenths().is_none() && other.rating_tenths().is_some() {
            self.rating_tenths = other.rating_tenths;
            self.present |= JOIN_HAS_RATING;
        }
        if !self.has_achievements() && other.has_achievements() {
            self.ra_pts = other.ra_pts;
            self.ra_achievements = other.ra_achievements;
            self.ra_users = other.ra_users;
            self.present = (self.present & !JOIN_HAS_RA_USERS) | (other.present & JOIN_HAS_RA_USERS);
        }
        if self.badges_mask == 0 {
            self.badges_mask = other.badges_mask;
        }
        self
    }
}

#[optimize(size)]
#[inline(never)]
pub(super) fn lookup_rank_for_row(table: &RanksTable, row: RetroRowRef<'_>) -> Option<RankEntry> {
    if let Some(found) = lookup_rank_key(table, row.key()) {
        return Some(found);
    }
    if let Some(size) = row.size() {
        let mut buf = [0u8; MAX_RANK_KEY_LEN];
        if let Some(combined) = format_crc_size(row.key(), size, &mut buf)
            && let Some(found) = lookup_rank_key(table, combined)
        {
            return Some(found);
        }
    }
    row.code().and_then(|code| lookup_rank_key(table, code))
}

#[optimize(size)]
#[inline(never)]
fn lookup_rank_key(table: &RanksTable, key: &str) -> Option<RankEntry> {
    if let Some(found) = table.lookup(key) {
        return Some(found);
    }
    if key.len() > MAX_RANK_KEY_LEN || !key.is_ascii() {
        return None;
    }
    let mut buf = [0u8; MAX_RANK_KEY_LEN];
    let len = key.len();
    for (slot, byte) in buf[..len].iter_mut().zip(key.bytes()) {
        *slot = byte.to_ascii_uppercase();
    }
    if key.bytes().any(|byte| byte.is_ascii_lowercase())
        && let Ok(upper) = std::str::from_utf8(&buf[..len])
        && let Some(found) = table.lookup(upper)
    {
        return Some(found);
    }
    if let Some(dash) = buf[..len].iter().rposition(|&byte| byte == b'-')
        && dash + 2 < len
        && buf[dash + 1] == b'D'
        && buf[dash + 2..len].iter().all(u8::is_ascii_digit)
    {
        buf[dash + 1] = b'd';
        if let Ok(disc_key) = std::str::from_utf8(&buf[..len])
            && let Some(found) = table.lookup(disc_key)
        {
            return Some(found);
        }
    }
    if key.bytes().any(|byte| byte.is_ascii_uppercase()) {
        for (slot, byte) in buf[..len].iter_mut().zip(key.bytes()) {
            *slot = byte.to_ascii_lowercase();
        }
        if let Ok(lower) = std::str::from_utf8(&buf[..len]) {
            return table.lookup(lower);
        }
    }
    None
}

fn format_crc_size<'a>(key: &str, size: u64, buf: &'a mut [u8; MAX_RANK_KEY_LEN]) -> Option<&'a str> {
    let mut num_buf = [0u8; 20];
    let size_str = format_u64_buf(size, &mut num_buf);
    let total = key.len().checked_add(1)?.checked_add(size_str.len())?;
    if total > buf.len() || !key.is_ascii() {
        return None;
    }
    buf[..key.len()].copy_from_slice(key.as_bytes());
    buf[key.len()] = b':';
    buf[key.len() + 1..total].copy_from_slice(size_str.as_bytes());
    std::str::from_utf8(&buf[..total]).ok()
}

pub(super) fn matches_shelf(rank: PackedJoinRank, shelf: ShelfKind<'_>) -> bool {
    match shelf {
        ShelfKind::All => true,
        ShelfKind::MostPopular => rank.pop_rank().is_some(),
        ShelfKind::TopRated => rank.rating_tenths().is_some(),
        ShelfKind::Achievements => rank.has_achievements(),
        ShelfKind::Collection(_) => false,
    }
}

pub(super) fn matches_common(row: RetroRowRef<'_>, query: &Query<'_>, terms: &Terms) -> bool {
    if !query.include_hacks && row.is_hack() {
        return false;
    }
    if let Some(wanted) = query.region {
        let wanted = wanted.trim();
        if !wanted.is_empty() && !matches_region(row.region(), wanted) {
            return false;
        }
    }
    if terms.is_empty() {
        return true;
    }
    let mut yr_buf = [0u8; 5];
    let yr_str = row.year().map_or("", |yr| format_u16_buf(yr, &mut yr_buf));
    terms.matches(&[
        row.name(),
        row.region(),
        yr_str,
        row.key(),
        row.publisher(),
        row.product().unwrap_or(""),
        row.code().unwrap_or(""),
    ])
}

fn matches_region(entry_region: &str, wanted: &str) -> bool {
    if entry_region.trim().eq_ignore_ascii_case(wanted) {
        return true;
    }
    entry_region
        .split([',', ';', '|', '/'])
        .map(str::trim)
        .any(|part| !part.is_empty() && part.eq_ignore_ascii_case(wanted))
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

fn format_u64_buf(mut val: u64, buf: &mut [u8; 20]) -> &str {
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
pub(super) fn sort_indices(table: &RetroTable, ranks: &[PackedJoinRank], indices: &mut [usize], sort: StoreSort) {
    indices.sort_unstable_by(|&lhs, &rhs| cmp_rows(table, ranks, lhs, rhs, sort));
}

#[inline(never)]
fn cmp_rows(table: &RetroTable, ranks: &[PackedJoinRank], lhs: usize, rhs: usize, sort: StoreSort) -> Ordering {
    let (Some(lr), Some(rr)) = (table.row(lhs), table.row(rhs)) else {
        return lhs.cmp(&rhs);
    };
    let lrk = ranks.get(lhs).copied().unwrap_or_default();
    let rrk = ranks.get(rhs).copied().unwrap_or_default();
    match sort {
        StoreSort::Popular => cmp_opt_asc(lrk.pop_rank(), rrk.pop_rank())
            .then_with(|| cmp_achievements(lrk, rrk))
            .then_with(|| cmp_name(lr, rr)),
        StoreSort::Rating => cmp_opt_desc(lrk.rating_tenths(), rrk.rating_tenths())
            .then_with(|| cmp_opt_asc(lrk.pop_rank(), rrk.pop_rank()))
            .then_with(|| cmp_name(lr, rr)),
        StoreSort::Achievements => cmp_achievements(lrk, rrk).then_with(|| cmp_name(lr, rr)),
        StoreSort::Name => cmp_name(lr, rr),
        StoreSort::YearNewest => cmp_opt_desc(lr.year(), rr.year()).then_with(|| cmp_name(lr, rr)),
        StoreSort::YearOldest => cmp_opt_asc(lr.year(), rr.year()).then_with(|| cmp_name(lr, rr)),
    }
}

fn cmp_achievements(lhs: PackedJoinRank, rhs: PackedJoinRank) -> Ordering {
    (!lhs.has_achievements())
        .cmp(&(!rhs.has_achievements()))
        .then_with(|| rhs.ra_users().unwrap_or(0).cmp(&lhs.ra_users().unwrap_or(0)))
        .then_with(|| rhs.ra_pts.cmp(&lhs.ra_pts))
        .then_with(|| rhs.ra_achievements.cmp(&lhs.ra_achievements))
}

fn cmp_opt_asc<T: Copy + Ord>(lhs: Option<T>, rhs: Option<T>) -> Ordering {
    lhs.is_none().cmp(&rhs.is_none()).then_with(|| lhs.cmp(&rhs))
}

fn cmp_opt_desc<T: Copy + Ord>(lhs: Option<T>, rhs: Option<T>) -> Ordering {
    lhs.is_none().cmp(&rhs.is_none()).then_with(|| rhs.cmp(&lhs))
}

fn cmp_name(lhs: RetroRowRef<'_>, rhs: RetroRowRef<'_>) -> Ordering {
    cmp_folded(lhs.name(), rhs.name()).then_with(|| lhs.key().cmp(rhs.key()))
}

fn cmp_folded(lhs: &str, rhs: &str) -> Ordering {
    if lhs.is_ascii() && rhs.is_ascii() { cmp_ascii_lower(lhs, rhs) } else { plain(lhs).cmp(plain(rhs)) }
}
