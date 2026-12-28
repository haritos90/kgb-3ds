//! Unified compact platform ranks and RetroAchievements discovery signals.

use std::cmp::Ordering;
use std::mem::size_of;

use super::index::decompress_gzip_bounded;
use super::{ExtrasError, check_optional_sha256, parse_canon_u32};

/// Maximum compressed bytes allowed for a ranks table.
pub const MAX_RANKS_PACKED_BYTES: usize = 262_144;
/// Maximum inflated bytes allowed for a ranks table.
pub const MAX_RANKS_RAW_BYTES: usize = 1_048_576;
/// Maximum rows allowed in one platform ranks table.
pub const MAX_RANKS_ROWS: usize = 32_768;

const RETRO_RANKS_HEADER: &str = "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players";
const EXTRAS_RANKS_HEADER: &str =
    "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask";
const MAX_KEY_LEN: usize = 64;

const HAS_POP_RANK: u8 = 1 << 0;
const HAS_CRITIC_SCORE: u8 = 1 << 1;
const HAS_RA_GAME_ID: u8 = 1 << 2;
const HAS_RA_PLAYERS: u8 = 1 << 3;
const HAS_RA_HARDCORE: u8 = 1 << 4;
const HAS_RA_RATIO: u8 = 1 << 5;

/// Which upstream ranks table schema was parsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RanksFormat {
    RetroGamesInfo,
    StoreExtras,
}

/// Unified ranking and RetroAchievements signals for one game key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RankEntry {
    pub game_key: String,
    pub pop_rank: Option<u32>,
    pub critic_score: Option<u16>,
    pub ra_game_id: Option<u32>,
    pub ra_players: Option<u32>,
    pub ra_hardcore_players: Option<u32>,
    pub ra_achievements: u16,
    pub ra_points: u32,
    pub ra_ratio_x100: Option<u32>,
    pub badges_mask: u32,
}

impl RankEntry {
    /// Whether `bit` is set in `badges_mask`.
    pub fn has_badge(&self, bit: u32) -> bool {
        (self.badges_mask & bit) != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PackedRank {
    key_start: u32,
    key_len: u16,
    ra_achievements: u16,
    critic_score: u16,
    present: u8,
    pop_rank: u32,
    ra_game_id: u32,
    ra_players: u32,
    ra_hardcore_players: u32,
    ra_points: u32,
    ra_ratio_x100: u32,
    badges_mask: u32,
}

impl PackedRank {
    fn key<'a>(&self, arena: &'a str) -> &'a str {
        let start = self.key_start as usize;
        let end = start + usize::from(self.key_len);
        &arena[start..end]
    }

    fn unpack(&self, arena: &str) -> RankEntry {
        let has = |flag: u8| (self.present & flag) != 0;
        RankEntry {
            game_key: self.key(arena).into(),
            pop_rank: has(HAS_POP_RANK).then_some(self.pop_rank),
            critic_score: has(HAS_CRITIC_SCORE).then_some(self.critic_score),
            ra_game_id: has(HAS_RA_GAME_ID).then_some(self.ra_game_id),
            ra_players: has(HAS_RA_PLAYERS).then_some(self.ra_players),
            ra_hardcore_players: has(HAS_RA_HARDCORE).then_some(self.ra_hardcore_players),
            ra_achievements: self.ra_achievements,
            ra_points: self.ra_points,
            ra_ratio_x100: has(HAS_RA_RATIO).then_some(self.ra_ratio_x100),
            badges_mask: self.badges_mask,
        }
    }
}

/// Compact sorted arena table supporting O(log N) lookup by `game_key`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RanksTable {
    format: RanksFormat,
    keys: Box<str>,
    rows: Box<[PackedRank]>,
}

impl RanksTable {
    /// Auto-detects schema header and parses an unpacked ranks TSV.
    pub fn parse_tsv(text: &str) -> Result<RanksTable, ExtrasError> {
        if text.len() > MAX_RANKS_RAW_BYTES {
            return Err(ExtrasError::TooLarge);
        }
        let mut lines = text.lines();
        let format = match lines.next() {
            Some(RETRO_RANKS_HEADER) => RanksFormat::RetroGamesInfo,
            Some(EXTRAS_RANKS_HEADER) => RanksFormat::StoreExtras,
            _ => return Err(ExtrasError::BadHeader),
        };

        let mut keys = String::new();
        let mut rows: Vec<PackedRank> = Vec::new();
        for line in lines {
            if rows.len() >= MAX_RANKS_ROWS {
                return Err(ExtrasError::LimitExceeded);
            }
            let (key, mut packed) = match format {
                RanksFormat::RetroGamesInfo => parse_retro_rank_row(line)?,
                RanksFormat::StoreExtras => parse_extras_rank_row(line)?,
            };
            validate_rank_key(key)?;
            if let Some(prev) = rows.last() {
                match key.cmp(prev.key(&keys)) {
                    Ordering::Equal => return Err(ExtrasError::DuplicateKey),
                    Ordering::Less => return Err(ExtrasError::UnsortedKeys),
                    Ordering::Greater => {}
                }
            }
            let start = u32::try_from(keys.len()).map_err(|_| ExtrasError::TooLarge)?;
            let len = u16::try_from(key.len()).map_err(|_| ExtrasError::MalformedRow)?;
            keys.push_str(key);
            packed.key_start = start;
            packed.key_len = len;
            rows.push(packed);
        }

        Ok(RanksTable { format, keys: keys.into_boxed_str(), rows: rows.into_boxed_slice() })
    }

    /// Decompresses, optionally verifies SHA-256, and parses a `.ranks.tsv.gz`.
    pub fn parse_gz(packed: &[u8], expected_raw_sha256: Option<&[u8; 32]>) -> Result<RanksTable, ExtrasError> {
        let raw = decompress_gzip_bounded(packed, MAX_RANKS_PACKED_BYTES, MAX_RANKS_RAW_BYTES)?;
        check_optional_sha256(&raw, expected_raw_sha256)?;
        let text = std::str::from_utf8(&raw).map_err(|_| ExtrasError::InvalidUtf8)?;
        RanksTable::parse_tsv(text)
    }

    /// Binary-searches for `game_key` and returns its unified metrics.
    pub fn lookup(&self, game_key: &str) -> Option<RankEntry> {
        let pos = self.rows.binary_search_by(|row| row.key(&self.keys).cmp(game_key)).ok()?;
        self.rows.get(pos).map(|row| row.unpack(&self.keys))
    }

    /// Upstream schema detected when parsing this table.
    pub fn format(&self) -> RanksFormat {
        self.format
    }

    /// Number of indexed rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the table holds no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Approximate heap bytes occupied by the compact arena.
    pub fn ram_bytes(&self) -> usize {
        self.keys.len() + self.rows.len() * size_of::<PackedRank>()
    }
}

fn parse_retro_rank_row(line: &str) -> Result<(&str, PackedRank), ExtrasError> {
    let mut cols = line.split('\t');
    let key = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let game_id_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let players_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let ach_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let points_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let ratio_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let hc_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    if cols.next().is_some() {
        return Err(ExtrasError::MalformedRow);
    }

    let ra_game_id = parse_canon_u32(game_id_col).ok_or(ExtrasError::MalformedRow)?;
    if ra_game_id == 0 {
        return Err(ExtrasError::OutOfBounds);
    }
    let ra_players = parse_opt_u32(players_col)?;
    let ra_achievements = parse_u16(ach_col)?;
    let ra_points = parse_canon_u32(points_col).ok_or(ExtrasError::MalformedRow)?;
    let ra_ratio_x100 = parse_opt_decimal_x100(ratio_col)?;
    let ra_hardcore_players = parse_opt_u32(hc_col)?;

    let mut present = HAS_RA_GAME_ID;
    if ra_players.is_some() {
        present |= HAS_RA_PLAYERS;
    }
    if ra_hardcore_players.is_some() {
        present |= HAS_RA_HARDCORE;
    }
    if ra_ratio_x100.is_some() {
        present |= HAS_RA_RATIO;
    }

    Ok((
        key,
        PackedRank {
            key_start: 0,
            key_len: 0,
            ra_achievements,
            critic_score: 0,
            present,
            pop_rank: 0,
            ra_game_id,
            ra_players: ra_players.unwrap_or(0),
            ra_hardcore_players: ra_hardcore_players.unwrap_or(0),
            ra_points,
            ra_ratio_x100: ra_ratio_x100.unwrap_or(0),
            badges_mask: 0,
        },
    ))
}

fn parse_extras_rank_row(line: &str) -> Result<(&str, PackedRank), ExtrasError> {
    let mut cols = line.split('\t');
    let key = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let pop_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let critic_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let players_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let ach_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let points_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let ratio_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let badges_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    if cols.next().is_some() {
        return Err(ExtrasError::MalformedRow);
    }

    let pop_rank = parse_opt_u32(pop_col)?;
    if pop_rank == Some(0) {
        return Err(ExtrasError::OutOfBounds);
    }
    let critic_score = parse_opt_u16(critic_col)?;
    let ra_players = parse_opt_u32(players_col)?;
    let ra_achievements = parse_opt_u16(ach_col)?.unwrap_or(0);
    let ra_points = parse_opt_u32(points_col)?.unwrap_or(0);
    let ra_ratio_x100 = parse_opt_u32(ratio_col)?;
    let badges_mask = parse_badges_mask(badges_col)?;

    let mut present = 0u8;
    if pop_rank.is_some() {
        present |= HAS_POP_RANK;
    }
    if critic_score.is_some() {
        present |= HAS_CRITIC_SCORE;
    }
    if ra_players.is_some() {
        present |= HAS_RA_PLAYERS;
    }
    if ra_ratio_x100.is_some() {
        present |= HAS_RA_RATIO;
    }

    Ok((
        key,
        PackedRank {
            key_start: 0,
            key_len: 0,
            ra_achievements,
            critic_score: critic_score.unwrap_or(0),
            present,
            pop_rank: pop_rank.unwrap_or(0),
            ra_game_id: 0,
            ra_players: ra_players.unwrap_or(0),
            ra_hardcore_players: 0,
            ra_points,
            ra_ratio_x100: ra_ratio_x100.unwrap_or(0),
            badges_mask,
        },
    ))
}

fn validate_rank_key(key: &str) -> Result<(), ExtrasError> {
    let valid = !key.is_empty() && key.len() <= MAX_KEY_LEN && key.bytes().all(|byte| byte.is_ascii_graphic());
    if valid { Ok(()) } else { Err(ExtrasError::MalformedRow) }
}

fn parse_opt_u32(text: &str) -> Result<Option<u32>, ExtrasError> {
    if text.is_empty() { Ok(None) } else { parse_canon_u32(text).map(Some).ok_or(ExtrasError::MalformedRow) }
}

fn parse_u16(text: &str) -> Result<u16, ExtrasError> {
    let val = parse_canon_u32(text).ok_or(ExtrasError::MalformedRow)?;
    u16::try_from(val).map_err(|_| ExtrasError::OutOfBounds)
}

fn parse_opt_u16(text: &str) -> Result<Option<u16>, ExtrasError> {
    if text.is_empty() { Ok(None) } else { parse_u16(text).map(Some) }
}

fn parse_opt_decimal_x100(text: &str) -> Result<Option<u32>, ExtrasError> {
    if text.is_empty() {
        return Ok(None);
    }
    let (whole_str, frac) = match text.split_once('.') {
        Some((whole_part, frac_part)) => {
            if !frac_part.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(ExtrasError::MalformedRow);
            }
            let frac_val = match frac_part.len() {
                1 => frac_part.parse::<u32>().map_err(|_| ExtrasError::MalformedRow)? * 10,
                2 => frac_part.parse::<u32>().map_err(|_| ExtrasError::MalformedRow)?,
                _ => return Err(ExtrasError::MalformedRow),
            };
            (whole_part, frac_val)
        }
        None => (text, 0u32),
    };
    let whole = parse_canon_u32(whole_str).ok_or(ExtrasError::MalformedRow)?;
    let scaled = whole.checked_mul(100).and_then(|val| val.checked_add(frac)).ok_or(ExtrasError::OutOfBounds)?;
    Ok(Some(scaled))
}

fn parse_badges_mask(text: &str) -> Result<u32, ExtrasError> {
    if text.is_empty() {
        return Ok(0);
    }
    if let Some(hex_str) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        if hex_str.is_empty() || hex_str.len() > 8 || !hex_str.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(ExtrasError::MalformedRow);
        }
        return u32::from_str_radix(hex_str, 16).map_err(|_| ExtrasError::MalformedRow);
    }
    parse_canon_u32(text).ok_or(ExtrasError::MalformedRow)
}
