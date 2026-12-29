//! Compact single-arena retro platform game table.

mod parse;
mod row;

use std::cmp::Ordering;
use std::mem::size_of;
use std::sync::Arc;

use self::parse::{has_duplicate_keys, parse_tsv_into};
use self::row::{PackedRetroRow, RowScalars};
pub use self::row::{RetroRow, RetroRowRef, ThumbKinds};
use super::super::extras::index::decompress_gzip_utf8;
use super::super::extras::{ExtrasError, heapsort_by};

/// Maximum compressed bytes allowed for one retro platform table.
pub const MAX_RETRO_PACKED_BYTES: usize = 524_288;
/// Maximum inflated bytes allowed for one retro platform table.
pub const MAX_RETRO_RAW_BYTES: usize = 2_097_152;
/// Maximum game rows allowed in one retro platform table.
pub const MAX_RETRO_ROWS: usize = 32_768;

pub(super) const FIELD_COUNT: usize = 14;
pub(super) const F_KEY: usize = 0;
pub(super) const F_NAME: usize = 1;
pub(super) const F_REGION: usize = 2;
pub(super) const F_PUBLISHER: usize = 3;
pub(super) const F_PRODUCT: usize = 4;
pub(super) const F_BOX_URL: usize = 5;
pub(super) const F_SNAP_URL: usize = 6;
pub(super) const F_CODE: usize = 7;
pub(super) const F_DISC: usize = 8;
pub(super) const F_REV: usize = 9;
pub(super) const F_TAGS: usize = 10;
pub(super) const F_GENRES: usize = 11;
pub(super) const F_HACK_KIND: usize = 12;
pub(super) const F_HACK_SRC: usize = 13;

#[derive(Debug, Default, PartialEq, Eq)]
struct RetroTableInner {
    platform: Box<str>,
    arena: Box<str>,
    rows: Box<[PackedRetroRow]>,
    sources: Box<[(Box<str>, usize)]>,
}

/// Compact lazily loaded per-platform retro catalog table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RetroTable {
    inner: Arc<RetroTableInner>,
}

impl RetroTable {
    /// Builds a compact table directly from owned rows.
    pub fn from_rows(platform: impl Into<String>, rows: &[RetroRow]) -> RetroTable {
        let mut arena = String::new();
        let mut packed = Vec::with_capacity(rows.len());
        for row in rows {
            let fields = [
                row.key.as_str(),
                row.name.as_str(),
                row.region.as_str(),
                row.publisher.as_str(),
                row.product.as_deref().unwrap_or(""),
                row.box_url.as_deref().unwrap_or(""),
                row.snap_url.as_deref().unwrap_or(""),
                row.code.as_deref().unwrap_or(""),
                row.disc.as_deref().unwrap_or(""),
                row.rev.as_str(),
                row.tags.as_str(),
                row.genres.as_str(),
                row.hack_kind.as_str(),
                row.hack_src.as_str(),
            ];
            let scalars = RowScalars {
                year: row.year,
                size: row.size,
                players: row.players,
                thumb_kinds: row.thumb_kinds,
                is_hack: row.is_hack,
            };
            if PackedRetroRow::push_into(&mut arena, &mut packed, &fields, &scalars).is_err() {
                break;
            }
        }
        RetroTable {
            inner: Arc::new(RetroTableInner {
                platform: platform.into().into_boxed_str(),
                arena: arena.into_boxed_str(),
                rows: packed.into_boxed_slice(),
                sources: Box::default(),
            }),
        }
    }

    /// Parses an unpacked retro platform or hacks TSV table.
    #[optimize(size)]
    #[inline(never)]
    pub fn parse_tsv(platform: &str, text: &str) -> Result<RetroTable, ExtrasError> {
        let (arena, rows) = parse_tsv_into(platform, text)?;
        if has_duplicate_keys(&arena, &rows) {
            return Err(ExtrasError::DuplicateKey);
        }
        Ok(RetroTable {
            inner: Arc::new(RetroTableInner {
                platform: platform.into(),
                arena: arena.into_boxed_str(),
                rows: rows.into_boxed_slice(),
                sources: Box::default(),
            }),
        })
    }

    /// Decompresses, optionally verifies SHA-256, and parses a retro table.
    #[optimize(size)]
    #[inline(never)]
    pub fn parse_gz(
        platform: &str,
        packed: &[u8],
        expected_raw_sha256: Option<&[u8; 32]>,
    ) -> Result<RetroTable, ExtrasError> {
        let text = decompress_gzip_utf8(packed, MAX_RETRO_PACKED_BYTES, MAX_RETRO_RAW_BYTES, expected_raw_sha256)?;
        RetroTable::parse_tsv(platform, &text)
    }

    /// Merges a separate hacks table into this base table.
    pub fn with_hacks(&self, hacks: &RetroTable) -> RetroTable {
        if hacks.is_empty() {
            return self.clone();
        }
        merge_into(&self.inner.platform, self, std::slice::from_ref(hacks), true)
    }

    /// Merges multiple retro platform tables, deduplicating by key.
    #[optimize(size)]
    pub fn merged(platform: &str, tables: &[RetroTable]) -> RetroTable {
        match tables {
            [] => RetroTable {
                inner: Arc::new(RetroTableInner {
                    platform: platform.into(),
                    arena: Box::default(),
                    rows: Box::default(),
                    sources: Box::default(),
                }),
            },
            [one] => one.clone(),
            [first, rest @ ..] => merge_into(platform, first, rest, false),
        }
    }

    /// Platform key this table belongs to.
    pub fn platform(&self) -> &str {
        &self.inner.platform
    }

    /// Source table key that contributed row `index`.
    pub fn source_table(&self, index: usize) -> &str {
        if self.inner.sources.is_empty() {
            return &self.inner.platform;
        }
        let slot = self.inner.sources.partition_point(|&(_, end)| end <= index);
        self.inner.sources.get(slot).map_or(&self.inner.platform, |(src, _)| src)
    }

    /// Number of rows stored in this table.
    pub fn len(&self) -> usize {
        self.inner.rows.len()
    }

    /// Whether this table holds no rows.
    pub fn is_empty(&self) -> bool {
        self.inner.rows.is_empty()
    }

    /// Returns one zero-copy row view by index.
    pub fn row(&self, index: usize) -> Option<RetroRowRef<'_>> {
        self.inner.rows.get(index).map(|packed| RetroRowRef { arena: &self.inner.arena, packed })
    }

    /// Iterates zero-copy row views in table order.
    pub fn iter(&self) -> impl Iterator<Item = RetroRowRef<'_>> {
        let arena = &self.inner.arena;
        self.inner.rows.iter().map(move |packed| RetroRowRef { arena, packed })
    }

    /// Finds one row by key, falling back to ASCII case-insensitivity.
    pub fn lookup(&self, key: &str) -> Option<RetroRowRef<'_>> {
        self.iter().find(|row| row.key() == key).or_else(|| self.iter().find(|row| row.key().eq_ignore_ascii_case(key)))
    }

    /// Approximate heap bytes occupied by this compact table.
    pub fn ram_bytes(&self) -> usize {
        let sources_bytes: usize =
            self.inner.sources.iter().map(|(src, _)| size_of::<(Box<str>, usize)>() + src.len()).sum();
        self.inner.platform.len()
            + self.inner.arena.len()
            + self.inner.rows.len() * size_of::<PackedRetroRow>()
            + sources_bytes
    }
}

pub(crate) fn cmp_ascii_lower(lhs: &str, rhs: &str) -> Ordering {
    lhs.bytes().map(|byte| byte.to_ascii_lowercase()).cmp(rhs.bytes().map(|byte| byte.to_ascii_lowercase()))
}

#[optimize(size)]
#[inline(never)]
fn merge_into(platform: &str, base: &RetroTable, extra: &[RetroTable], mark_hack: bool) -> RetroTable {
    let mut arena = String::from(&*base.inner.arena);
    let mut rows = base.inner.rows.to_vec();
    let mut sources: Vec<(Box<str>, usize)> = Vec::new();
    if !base.inner.sources.is_empty() {
        sources.extend(base.inner.sources.iter().cloned());
    } else if !base.is_empty() {
        sources.push((base.inner.platform.clone(), base.len()));
    }
    let mut seen: Vec<usize> = (0..rows.len()).collect();
    heapsort_by(&mut seen, |lhs, rhs| {
        cmp_ascii_lower(rows[*lhs].field(&arena, F_KEY), rows[*rhs].field(&arena, F_KEY))
    });

    for (table_pos, table) in extra.iter().enumerate() {
        let start_len = rows.len();
        for (row_idx, row) in table.iter().enumerate() {
            if rows.len() >= MAX_RETRO_ROWS {
                break;
            }
            let key = row.key();
            if seen.binary_search_by(|idx| cmp_ascii_lower(rows[*idx].field(&arena, F_KEY), key)).is_ok() {
                continue;
            }
            let fields = [
                key,
                row.name(),
                row.region(),
                row.publisher(),
                row.product().unwrap_or(""),
                row.box_url().unwrap_or(""),
                row.snap_url().unwrap_or(""),
                row.code().unwrap_or(""),
                row.disc().unwrap_or(""),
                row.rev(),
                row.tags(),
                row.genres(),
                row.hack_kind(),
                row.hack_src(),
            ];
            let scalars = RowScalars {
                year: row.year(),
                size: row.size(),
                players: row.players(),
                thumb_kinds: row.thumb_kinds(),
                is_hack: mark_hack || row.is_hack(),
            };
            if PackedRetroRow::push_into(&mut arena, &mut rows, &fields, &scalars).is_err() {
                break;
            }
            let src = table.source_table(row_idx);
            let end = rows.len();
            if let Some((last_src, last_end)) = sources.last_mut()
                && &**last_src == src
            {
                *last_end = end;
            } else {
                sources.push((src.into(), end));
            }
        }
        // Only rebuild the sorted index if more tables follow.
        if table_pos + 1 < extra.len() && rows.len() > start_len {
            seen.extend(start_len..rows.len());
            heapsort_by(&mut seen, |lhs, rhs| {
                cmp_ascii_lower(rows[*lhs].field(&arena, F_KEY), rows[*rhs].field(&arena, F_KEY))
            });
        }
    }
    if sources.len() == 1 && &*sources[0].0 == platform {
        sources.clear();
    }
    RetroTable {
        inner: Arc::new(RetroTableInner {
            platform: platform.into(),
            arena: arena.into_boxed_str(),
            rows: rows.into_boxed_slice(),
            sources: sources.into_boxed_slice(),
        }),
    }
}
