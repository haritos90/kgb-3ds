//! Owned and zero-copy borrowed joined catalog entries.

use super::super::{RetroRowRef, ThumbKinds};
use super::CatalogView;

/// One materialized catalog entry with rank and collection badges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
    pub row_index: usize,
    pub key: String,
    pub name: String,
    pub region: String,
    pub year: Option<u16>,
    pub publisher: String,
    pub is_hack: bool,
    pub product: Option<String>,
    pub pop_rank: Option<u32>,
    pub rating_tenths: Option<u16>,
    pub ra_pts: u32,
    pub ra_users: Option<u32>,
    pub ra_achievements: u16,
    pub badges_mask: u32,
    pub collection_tags: Vec<String>,
}

impl CatalogEntry {
    /// Whether this game exposes any RetroAchievements signal.
    pub fn has_achievements(&self) -> bool {
        self.ra_pts > 0 || self.ra_achievements > 0 || self.ra_users.is_some_and(|users| users > 0)
    }
}

/// Zero-copy borrowed view of one joined catalog entry.
#[derive(Clone, Copy, Debug)]
pub struct CatalogEntryRef<'a> {
    view: &'a CatalogView,
    index: usize,
    row: RetroRowRef<'a>,
}

impl<'a> CatalogEntryRef<'a> {
    pub(super) fn new(view: &'a CatalogView, index: usize, row: RetroRowRef<'a>) -> CatalogEntryRef<'a> {
        CatalogEntryRef { view, index, row }
    }

    pub fn row_index(self) -> usize {
        self.index
    }

    pub fn row(self) -> RetroRowRef<'a> {
        self.row
    }

    pub fn key(self) -> &'a str {
        self.row.key()
    }

    pub fn name(self) -> &'a str {
        self.row.name()
    }

    pub fn region(self) -> &'a str {
        self.row.region()
    }

    pub fn year(self) -> Option<u16> {
        self.row.year()
    }

    pub fn publisher(self) -> &'a str {
        self.row.publisher()
    }

    pub fn is_hack(self) -> bool {
        self.row.is_hack()
    }

    pub fn product(self) -> Option<&'a str> {
        self.row.product()
    }

    pub fn code(self) -> Option<&'a str> {
        self.row.code()
    }

    pub fn thumb_kinds(self) -> ThumbKinds {
        self.row.thumb_kinds()
    }

    pub fn source_table(self) -> &'a str {
        self.view.table().source_table(self.index)
    }

    pub fn pop_rank(self) -> Option<u32> {
        self.view.rank(self.index).pop_rank()
    }

    pub fn rating_tenths(self) -> Option<u16> {
        self.view.rank(self.index).rating_tenths()
    }

    pub fn ra_pts(self) -> u32 {
        self.view.rank(self.index).ra_pts
    }

    pub fn ra_users(self) -> Option<u32> {
        self.view.rank(self.index).ra_users()
    }

    pub fn ra_achievements(self) -> u16 {
        self.view.rank(self.index).ra_achievements
    }

    pub fn badges_mask(self) -> u32 {
        self.view.rank(self.index).badges_mask
    }

    pub fn has_achievements(self) -> bool {
        self.view.rank(self.index).has_achievements()
    }

    /// Whether a collection key (`key`, `crc:size`, `code`) matches here.
    #[optimize(size)]
    pub fn matches_member_key(self, wanted: &str) -> bool {
        if wanted.is_empty() {
            return false;
        }
        if self.row.key().eq_ignore_ascii_case(wanted) {
            return true;
        }
        if let Some((crc, size_str)) = wanted.split_once(':')
            && !crc.is_empty()
            && self.row.key().eq_ignore_ascii_case(crc)
            && size_str.bytes().all(|byte| byte.is_ascii_digit())
            && size_str.parse::<u64>().is_ok_and(|size| self.row.size() == Some(size))
        {
            return true;
        }
        self.row.code().is_some_and(|code| code.eq_ignore_ascii_case(wanted))
    }

    /// Iterates collection identifiers attached to this entry.
    pub fn collection_tags(self) -> impl Iterator<Item = &'a str> {
        let view = self.view;
        view.tag_slice(self.index).iter().map(move |&(_, col_idx)| view.collection_id(col_idx))
    }

    /// Materializes an owned `CatalogEntry` copy of this view.
    pub fn to_owned(self) -> CatalogEntry {
        let rank = self.view.rank(self.index);
        CatalogEntry {
            row_index: self.index,
            key: self.row.key().into(),
            name: self.row.name().into(),
            region: self.row.region().into(),
            year: self.row.year(),
            publisher: self.row.publisher().into(),
            is_hack: self.row.is_hack(),
            product: self.row.product().map(Into::into),
            pop_rank: rank.pop_rank(),
            rating_tenths: rank.rating_tenths(),
            ra_pts: rank.ra_pts,
            ra_users: rank.ra_users(),
            ra_achievements: rank.ra_achievements,
            badges_mask: rank.badges_mask,
            collection_tags: self.collection_tags().map(Into::into).collect(),
        }
    }
}
