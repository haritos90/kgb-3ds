//! TSV header, row and scalar parsers for compact retro tables.

use super::super::super::extras::{ExtrasError, heapsort_by, is_slug_ascii, parse_canon_u32, parse_canon_u64};
use super::super::super::words::{MOST_NAME_BYTES, is_hidden};
use super::super::url::is_safe_https_url;
use super::{
    F_BOX_URL, F_CODE, F_DISC, F_GENRES, F_HACK_KIND, F_HACK_SRC, F_KEY, F_NAME, F_PRODUCT, F_PUBLISHER, F_REGION,
    F_REV, F_SNAP_URL, F_TAGS, FIELD_COUNT, MAX_RETRO_RAW_BYTES, MAX_RETRO_ROWS, PackedRetroRow, RowScalars,
    ThumbKinds, cmp_ascii_lower,
};

const MAX_PLATFORM_LEN: usize = 24;
const MAX_KEY_LEN: usize = 64;
const MAX_REGION_LEN: usize = 128;
const MAX_TAG_LEN: usize = 128;
const MAX_CODE_LEN: usize = 32;
const MAX_YEAR_LEN: usize = 16;
const MIN_YEAR: u32 = 1950;
const MAX_YEAR: u32 = 2100;
const BYTE_ORDER_MARK: char = '\u{FEFF}';
const NO_COL: u8 = u8::MAX;

#[derive(Clone, Copy)]
struct Columns {
    count: usize,
    key: u8,
    name: u8,
    region: u8,
    year: u8,
    publisher: u8,
    developer: u8,
    is_hack: u8,
    product: u8,
    box_url: u8,
    snap_url: u8,
    code: u8,
    size: u8,
    disc: u8,
    rev: u8,
    tags: u8,
    genres: u8,
    players: u8,
    kinds: u8,
    hack_kind: u8,
    hack_src: u8,
    is_hacks_table: bool,
}

impl Columns {
    #[optimize(size)]
    #[inline(never)]
    fn parse(header: &str, platform: &str) -> Result<Columns, ExtrasError> {
        let trimmed = header.trim_start_matches(BYTE_ORDER_MARK).trim_end_matches('\r');
        let mut cols = Columns {
            count: 0,
            key: NO_COL,
            name: NO_COL,
            region: NO_COL,
            year: NO_COL,
            publisher: NO_COL,
            developer: NO_COL,
            is_hack: NO_COL,
            product: NO_COL,
            box_url: NO_COL,
            snap_url: NO_COL,
            code: NO_COL,
            size: NO_COL,
            disc: NO_COL,
            rev: NO_COL,
            tags: NO_COL,
            genres: NO_COL,
            players: NO_COL,
            kinds: NO_COL,
            hack_kind: NO_COL,
            hack_src: NO_COL,
            is_hacks_table: false,
        };
        let mut has_md5_key = false;

        for (idx, col) in trimmed.split('\t').enumerate() {
            if idx >= usize::from(NO_COL) {
                return Err(ExtrasError::BadHeader);
            }
            let pos = idx as u8;
            cols.count = idx + 1;
            let slot = match col {
                "key" | "id" | "crc" | "serial" | "romset" => Some(&mut cols.key),
                "md5" => {
                    has_md5_key = true;
                    Some(&mut cols.key)
                }
                "name" | "title" => Some(&mut cols.name),
                "region" => Some(&mut cols.region),
                "year" => Some(&mut cols.year),
                "publisher" => Some(&mut cols.publisher),
                "developer" => Some(&mut cols.developer),
                "is_hack" | "hack" => Some(&mut cols.is_hack),
                "product" => Some(&mut cols.product),
                "box_url" | "box" => Some(&mut cols.box_url),
                "snap_url" | "snap" => Some(&mut cols.snap_url),
                "code" => Some(&mut cols.code),
                "size" => Some(&mut cols.size),
                "disc" => Some(&mut cols.disc),
                "rev" => Some(&mut cols.rev),
                "tags" => Some(&mut cols.tags),
                "genres" => Some(&mut cols.genres),
                "players" => Some(&mut cols.players),
                "kinds" => Some(&mut cols.kinds),
                "kind" => Some(&mut cols.hack_kind),
                "src" => Some(&mut cols.hack_src),
                _ => None,
            };
            if let Some(target) = slot {
                if *target != NO_COL {
                    return Err(ExtrasError::BadHeader);
                }
                *target = pos;
            }
        }

        if cols.key == NO_COL || cols.name == NO_COL {
            return Err(ExtrasError::BadHeader);
        }
        cols.is_hacks_table = platform.ends_with("-hacks") || (has_md5_key && cols.hack_kind != NO_COL);
        Ok(cols)
    }
}

#[optimize(size)]
#[inline(never)]
pub(super) fn parse_tsv_into(platform: &str, text: &str) -> Result<(String, Vec<PackedRetroRow>), ExtrasError> {
    if text.len() > MAX_RETRO_RAW_BYTES {
        return Err(ExtrasError::TooLarge);
    }
    if !is_slug_ascii(platform, MAX_PLATFORM_LEN) {
        return Err(ExtrasError::MalformedRow);
    }
    let mut lines = text.lines();
    let header = lines.next().ok_or(ExtrasError::BadHeader)?;
    let columns = Columns::parse(header, platform)?;

    let mut arena = String::new();
    let mut rows = Vec::new();
    for line in lines {
        if rows.len() >= MAX_RETRO_ROWS {
            return Err(ExtrasError::LimitExceeded);
        }
        parse_row(line, &columns, &mut arena, &mut rows)?;
    }
    Ok((arena, rows))
}

#[optimize(size)]
#[inline(never)]
pub(super) fn has_duplicate_keys(arena: &str, rows: &[PackedRetroRow]) -> bool {
    if rows.len() < 2 {
        return false;
    }
    let mut order: Vec<usize> = (0..rows.len()).collect();
    heapsort_by(&mut order, |lhs, rhs| cmp_ascii_lower(rows[*lhs].field(arena, F_KEY), rows[*rhs].field(arena, F_KEY)));
    order
        .windows(2)
        .any(|pair| rows[pair[0]].field(arena, F_KEY).eq_ignore_ascii_case(rows[pair[1]].field(arena, F_KEY)))
}

#[optimize(size)]
#[inline(never)]
fn parse_row(
    line: &str,
    columns: &Columns,
    arena: &mut String,
    out: &mut Vec<PackedRetroRow>,
) -> Result<(), ExtrasError> {
    let trimmed = line.trim_end_matches('\r');
    let mut fields = [""; FIELD_COUNT];
    let mut scalars = RowScalars { is_hack: columns.is_hacks_table, ..RowScalars::default() };
    let mut dev_col = "";
    let mut count = 0usize;

    for (idx, cell) in trimmed.split('\t').enumerate() {
        count = idx + 1;
        if idx >= usize::from(NO_COL) {
            continue;
        }
        let pos = idx as u8;
        if pos == columns.key {
            fields[F_KEY] = cell;
        } else if pos == columns.name {
            fields[F_NAME] = cell;
        } else if pos == columns.region {
            fields[F_REGION] = cell;
        } else if pos == columns.publisher {
            fields[F_PUBLISHER] = cell;
        } else if pos == columns.developer {
            dev_col = cell;
        } else if pos == columns.product {
            fields[F_PRODUCT] = cell;
        } else if pos == columns.box_url {
            fields[F_BOX_URL] = cell;
        } else if pos == columns.snap_url {
            fields[F_SNAP_URL] = cell;
        } else if pos == columns.code {
            fields[F_CODE] = cell;
        } else if pos == columns.disc {
            fields[F_DISC] = cell;
        } else if pos == columns.rev {
            fields[F_REV] = cell;
        } else if pos == columns.tags {
            fields[F_TAGS] = cell;
        } else if pos == columns.genres {
            fields[F_GENRES] = cell;
        } else if pos == columns.hack_kind {
            fields[F_HACK_KIND] = cell;
        } else if pos == columns.hack_src {
            fields[F_HACK_SRC] = cell;
        } else if pos == columns.year {
            scalars.year = parse_opt_year(cell)?;
        } else if pos == columns.is_hack {
            scalars.is_hack = columns.is_hacks_table || parse_opt_flag(cell)?;
        } else if pos == columns.size {
            scalars.size = parse_opt_u64(cell)?;
        } else if pos == columns.players {
            scalars.players = parse_opt_u8(cell)?;
        } else if pos == columns.kinds {
            scalars.thumb_kinds = ThumbKinds::parse(cell)?;
        }
    }
    if count != columns.count {
        return Err(ExtrasError::MalformedRow);
    }
    if fields[F_PUBLISHER].is_empty() && !dev_col.is_empty() {
        fields[F_PUBLISHER] = dev_col;
    }

    validate_row_fields(&fields)?;
    PackedRetroRow::push_into(arena, out, &fields, &scalars)
}

#[optimize(size)]
#[inline(never)]
fn validate_row_fields(fields: &[&str; FIELD_COUNT]) -> Result<(), ExtrasError> {
    validate_row_key(fields[F_KEY])?;
    validate_clean_text(fields[F_NAME], true, MOST_NAME_BYTES)?;
    validate_clean_text(fields[F_REGION], false, MAX_REGION_LEN)?;
    validate_clean_text(fields[F_PUBLISHER], false, MOST_NAME_BYTES)?;
    validate_clean_text(fields[F_PRODUCT], false, MAX_CODE_LEN)?;
    validate_clean_text(fields[F_CODE], false, MAX_CODE_LEN)?;
    validate_clean_text(fields[F_DISC], false, MAX_CODE_LEN)?;
    validate_clean_text(fields[F_REV], false, MAX_CODE_LEN)?;
    validate_clean_text(fields[F_TAGS], false, MAX_TAG_LEN)?;
    validate_clean_text(fields[F_GENRES], false, MAX_TAG_LEN)?;
    validate_clean_text(fields[F_HACK_KIND], false, MAX_CODE_LEN)?;
    validate_clean_text(fields[F_HACK_SRC], false, MAX_CODE_LEN)?;
    for url in [fields[F_BOX_URL], fields[F_SNAP_URL]] {
        if !url.is_empty() && !is_safe_https_url(url) {
            return Err(ExtrasError::InvalidUrl);
        }
    }
    Ok(())
}

fn validate_row_key(key: &str) -> Result<(), ExtrasError> {
    let valid = !key.is_empty()
        && key.len() <= MAX_KEY_LEN
        && key.bytes().all(|byte| byte.is_ascii_graphic() && byte != b'<' && byte != b'>');
    if valid { Ok(()) } else { Err(ExtrasError::MalformedRow) }
}

fn validate_clean_text(text: &str, required: bool, max_bytes: usize) -> Result<(), ExtrasError> {
    if text.chars().any(|ch| is_hidden(ch) || matches!(ch, '\u{2028}' | '\u{2029}')) {
        return Err(ExtrasError::InvalidText);
    }
    if required && text.trim().is_empty() {
        return Err(ExtrasError::InvalidText);
    }
    if text.len() > max_bytes {
        return Err(ExtrasError::LimitExceeded);
    }
    Ok(())
}

#[optimize(size)]
#[inline(never)]
fn parse_opt_year(text: &str) -> Result<Option<u16>, ExtrasError> {
    if text.is_empty() {
        return Ok(None);
    }
    let bytes = text.as_bytes();
    if bytes.len() > MAX_YEAR_LEN || !bytes.iter().all(|byte| byte.is_ascii_digit() || matches!(byte, b'?' | b'-')) {
        return Err(ExtrasError::MalformedRow);
    }
    if bytes.len() >= 4 && bytes[..4].iter().all(u8::is_ascii_digit) {
        if bytes.len() > 4 && !matches!(bytes[4], b'?' | b'-') {
            return Err(ExtrasError::MalformedRow);
        }
        let val = parse_canon_u32(&text[..4]).ok_or(ExtrasError::MalformedRow)?;
        if !(MIN_YEAR..=MAX_YEAR).contains(&val) {
            return Err(ExtrasError::OutOfBounds);
        }
        return Ok(Some(val as u16));
    }
    if bytes.contains(&b'?') {
        return Ok(None);
    }
    Err(ExtrasError::MalformedRow)
}

fn parse_opt_u64(text: &str) -> Result<Option<u64>, ExtrasError> {
    if text.is_empty() { Ok(None) } else { parse_canon_u64(text).map(Some).ok_or(ExtrasError::MalformedRow) }
}

fn parse_opt_u8(text: &str) -> Result<Option<u8>, ExtrasError> {
    if text.is_empty() {
        return Ok(None);
    }
    let val = parse_canon_u32(text).ok_or(ExtrasError::MalformedRow)?;
    u8::try_from(val).map(Some).map_err(|_| ExtrasError::OutOfBounds)
}

fn parse_opt_flag(text: &str) -> Result<bool, ExtrasError> {
    match text {
        "" | "0" | "false" => Ok(false),
        "1" | "true" => Ok(true),
        _ => Err(ExtrasError::MalformedRow),
    }
}
