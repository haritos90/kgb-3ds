//! Owned and borrowed retro row views with thumbnail flags.

use super::super::super::extras::ExtrasError;
use super::{
    F_BOX_URL, F_CODE, F_DISC, F_GENRES, F_HACK_KIND, F_HACK_SRC, F_KEY, F_NAME, F_PRODUCT, F_PUBLISHER, F_REGION,
    F_REV, F_SNAP_URL, F_TAGS, FIELD_COUNT,
};

const FLAG_IS_HACK: u8 = 1 << 3;
const FLAG_HAS_YEAR: u8 = 1 << 4;
const FLAG_HAS_SIZE: u8 = 1 << 5;
const FLAG_HAS_PLAYERS: u8 = 1 << 6;

/// Libretro thumbnail availability flags (`b`, `t`, `s`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThumbKinds(u8);

impl ThumbKinds {
    pub const EMPTY: ThumbKinds = ThumbKinds(0);
    pub const BOX: u8 = 1 << 0;
    pub const TITLE: u8 = 1 << 1;
    pub const SNAP: u8 = 1 << 2;

    /// Parses a `kinds` cell containing `b`, `t`, or `s`.
    pub fn parse(text: &str) -> Result<ThumbKinds, ExtrasError> {
        let mut bits = 0u8;
        for byte in text.bytes() {
            bits |= match byte {
                b'b' => ThumbKinds::BOX,
                b't' => ThumbKinds::TITLE,
                b's' => ThumbKinds::SNAP,
                _ => return Err(ExtrasError::MalformedRow),
            };
        }
        Ok(ThumbKinds(bits))
    }

    pub const fn has_box(self) -> bool {
        (self.0 & ThumbKinds::BOX) != 0
    }

    pub const fn has_title(self) -> bool {
        (self.0 & ThumbKinds::TITLE) != 0
    }

    pub const fn has_snap(self) -> bool {
        (self.0 & ThumbKinds::SNAP) != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn bits(self) -> u8 {
        self.0
    }
}

/// Owned game entry used for construction or materialization.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RetroRow {
    pub key: String,
    pub name: String,
    pub region: String,
    pub year: Option<u16>,
    pub publisher: String,
    pub is_hack: bool,
    pub product: Option<String>,
    pub box_url: Option<String>,
    pub snap_url: Option<String>,
    pub code: Option<String>,
    pub size: Option<u64>,
    pub disc: Option<String>,
    pub rev: String,
    pub tags: String,
    pub genres: String,
    pub players: Option<u8>,
    pub thumb_kinds: ThumbKinds,
    pub hack_kind: String,
    pub hack_src: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PackedRetroRow {
    base: u32,
    lens: [u16; FIELD_COUNT],
    size: u64,
    year: u16,
    players: u8,
    flags: u8,
}

#[derive(Clone, Copy, Default)]
pub(super) struct RowScalars {
    pub(super) year: Option<u16>,
    pub(super) size: Option<u64>,
    pub(super) players: Option<u8>,
    pub(super) thumb_kinds: ThumbKinds,
    pub(super) is_hack: bool,
}

impl PackedRetroRow {
    pub(super) fn field<'a>(&self, arena: &'a str, idx: usize) -> &'a str {
        let mut start = self.base as usize;
        for len in &self.lens[..idx] {
            start += usize::from(*len);
        }
        &arena[start..start + usize::from(self.lens[idx])]
    }

    fn opt_field<'a>(&self, arena: &'a str, idx: usize) -> Option<&'a str> {
        let val = self.field(arena, idx);
        (!val.is_empty()).then_some(val)
    }

    #[inline(never)]
    pub(super) fn push_into(
        arena: &mut String,
        out: &mut Vec<PackedRetroRow>,
        fields: &[&str; FIELD_COUNT],
        scalars: &RowScalars,
    ) -> Result<(), ExtrasError> {
        let base = u32::try_from(arena.len()).map_err(|_| ExtrasError::TooLarge)?;
        let mut lens = [0u16; FIELD_COUNT];
        for (slot, text) in lens.iter_mut().zip(fields.iter()) {
            *slot = u16::try_from(text.len()).map_err(|_| ExtrasError::LimitExceeded)?;
            arena.push_str(text);
        }
        let mut flags = scalars.thumb_kinds.bits();
        if scalars.is_hack {
            flags |= FLAG_IS_HACK;
        }
        if scalars.year.is_some() {
            flags |= FLAG_HAS_YEAR;
        }
        if scalars.size.is_some() {
            flags |= FLAG_HAS_SIZE;
        }
        if scalars.players.is_some() {
            flags |= FLAG_HAS_PLAYERS;
        }
        out.push(PackedRetroRow {
            base,
            lens,
            size: scalars.size.unwrap_or(0),
            year: scalars.year.unwrap_or(0),
            players: scalars.players.unwrap_or(0),
            flags,
        });
        Ok(())
    }
}

/// Zero-copy borrowed view of one row inside a `RetroTable`.
#[derive(Clone, Copy, Debug)]
pub struct RetroRowRef<'a> {
    pub(super) arena: &'a str,
    pub(super) packed: &'a PackedRetroRow,
}

impl<'a> RetroRowRef<'a> {
    pub fn key(self) -> &'a str {
        self.packed.field(self.arena, F_KEY)
    }

    pub fn name(self) -> &'a str {
        self.packed.field(self.arena, F_NAME)
    }

    pub fn region(self) -> &'a str {
        self.packed.field(self.arena, F_REGION)
    }

    pub fn year(self) -> Option<u16> {
        ((self.packed.flags & FLAG_HAS_YEAR) != 0).then_some(self.packed.year)
    }

    pub fn publisher(self) -> &'a str {
        self.packed.field(self.arena, F_PUBLISHER)
    }

    pub fn is_hack(self) -> bool {
        (self.packed.flags & FLAG_IS_HACK) != 0
    }

    pub fn product(self) -> Option<&'a str> {
        self.packed.opt_field(self.arena, F_PRODUCT)
    }

    pub fn box_url(self) -> Option<&'a str> {
        self.packed.opt_field(self.arena, F_BOX_URL)
    }

    pub fn snap_url(self) -> Option<&'a str> {
        self.packed.opt_field(self.arena, F_SNAP_URL)
    }

    pub fn code(self) -> Option<&'a str> {
        self.packed.opt_field(self.arena, F_CODE)
    }

    pub fn size(self) -> Option<u64> {
        ((self.packed.flags & FLAG_HAS_SIZE) != 0).then_some(self.packed.size)
    }

    pub fn disc(self) -> Option<&'a str> {
        self.packed.opt_field(self.arena, F_DISC)
    }

    pub fn rev(self) -> &'a str {
        self.packed.field(self.arena, F_REV)
    }

    pub fn tags(self) -> &'a str {
        self.packed.field(self.arena, F_TAGS)
    }

    pub fn genres(self) -> &'a str {
        self.packed.field(self.arena, F_GENRES)
    }

    pub fn players(self) -> Option<u8> {
        ((self.packed.flags & FLAG_HAS_PLAYERS) != 0).then_some(self.packed.players)
    }

    pub fn thumb_kinds(self) -> ThumbKinds {
        ThumbKinds(self.packed.flags & 0x07)
    }

    pub fn hack_kind(self) -> &'a str {
        self.packed.field(self.arena, F_HACK_KIND)
    }

    pub fn hack_src(self) -> &'a str {
        self.packed.field(self.arena, F_HACK_SRC)
    }

    /// Materializes an owned `RetroRow` copy of this view.
    pub fn to_owned(self) -> RetroRow {
        RetroRow {
            key: self.key().into(),
            name: self.name().into(),
            region: self.region().into(),
            year: self.year(),
            publisher: self.publisher().into(),
            is_hack: self.is_hack(),
            product: self.product().map(Into::into),
            box_url: self.box_url().map(Into::into),
            snap_url: self.snap_url().map(Into::into),
            code: self.code().map(Into::into),
            size: self.size(),
            disc: self.disc().map(Into::into),
            rev: self.rev().into(),
            tags: self.tags().into(),
            genres: self.genres().into(),
            players: self.players(),
            thumb_kinds: self.thumb_kinds(),
            hack_kind: self.hack_kind().into(),
            hack_src: self.hack_src().into(),
        }
    }
}
