//! TSV header, row and scalar parsers for compact retro tables.

use super::super::super::extras::{ExtrasError, is_slug_ascii, parse_canon_u32, parse_canon_u64};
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

#[derive(Clone, Copy)]
struct Columns {
    count: usize,
    key: usize,
    name: usize,
    region: Option<usize>,
    year: Option<usize>,
    publisher: Option<usize>,
    developer: Option<usize>,
    is_hack: Option<usize>,
    product: Option<usize>,
    box_url: Option<usize>,
    snap_url: Option<usize>,
    code: Option<usize>,
    size: Option<usize>,
    disc: Option<usize>,
    rev: Option<usize>,
    tags: Option<usize>,
    genres: Option<usize>,
    players: Option<usize>,
    kinds: Option<usize>,
    hack_kind: Option<usize>,
    hack_src: Option<usize>,
    is_hacks_table: bool,
}

impl Columns {
    #[inline(never)]
    fn parse(header: &str, platform: &str) -> Result<Columns, ExtrasError> {
        let trimmed = header.trim_start_matches(BYTE_ORDER_MARK).trim_end_matches('\r');
        let mut count = 0usize;
        let (mut key, mut name, mut region, mut year) = (None, None, None, None);
        let (mut publisher, mut developer, mut is_hack, mut product) = (None, None, None, None);
        let (mut box_url, mut snap_url, mut code, mut size) = (None, None, None, None);
        let (mut disc, mut rev, mut tags, mut genres) = (None, None, None, None);
        let (mut players, mut kinds, mut hack_kind, mut hack_src) = (None, None, None, None);
        let mut has_md5_key = false;

        for (idx, col) in trimmed.split('\t').enumerate() {
            count = idx + 1;
            let slot = match col {
                "key" | "id" | "crc" | "serial" | "romset" => Some(&mut key),
                "md5" => {
                    has_md5_key = true;
                    Some(&mut key)
                }
                "name" | "title" => Some(&mut name),
                "region" => Some(&mut region),
                "year" => Some(&mut year),
                "publisher" => Some(&mut publisher),
                "developer" => Some(&mut developer),
                "is_hack" | "hack" => Some(&mut is_hack),
                "product" => Some(&mut product),
                "box_url" | "box" => Some(&mut box_url),
                "snap_url" | "snap" => Some(&mut snap_url),
                "code" => Some(&mut code),
                "size" => Some(&mut size),
                "disc" => Some(&mut disc),
                "rev" => Some(&mut rev),
                "tags" => Some(&mut tags),
                "genres" => Some(&mut genres),
                "players" => Some(&mut players),
                "kinds" => Some(&mut kinds),
                "kind" => Some(&mut hack_kind),
                "src" => Some(&mut hack_src),
                _ => None,
            };
            if let Some(target) = slot {
                if target.is_some() {
                    return Err(ExtrasError::BadHeader);
                }
                *target = Some(idx);
            }
        }

        let key = key.ok_or(ExtrasError::BadHeader)?;
        let name = name.ok_or(ExtrasError::BadHeader)?;
        let is_hacks_table = platform.ends_with("-hacks") || (has_md5_key && hack_kind.is_some());
        Ok(Columns {
            count,
            key,
            name,
            region,
            year,
            publisher,
            developer,
            is_hack,
            product,
            box_url,
            snap_url,
            code,
            size,
            disc,
            rev,
            tags,
            genres,
            players,
            kinds,
            hack_kind,
            hack_src,
            is_hacks_table,
        })
    }
}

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

#[inline(never)]
pub(super) fn has_duplicate_keys(arena: &str, rows: &[PackedRetroRow]) -> bool {
    if rows.len() < 2 {
        return false;
    }
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_unstable_by(|lhs, rhs| cmp_ascii_lower(rows[*lhs].field(arena, F_KEY), rows[*rhs].field(arena, F_KEY)));
    order
        .windows(2)
        .any(|pair| rows[pair[0]].field(arena, F_KEY).eq_ignore_ascii_case(rows[pair[1]].field(arena, F_KEY)))
}

#[inline(never)]
fn parse_row(
    line: &str,
    columns: &Columns,
    arena: &mut String,
    out: &mut Vec<PackedRetroRow>,
) -> Result<(), ExtrasError> {
    let trimmed = line.trim_end_matches('\r');
    let mut fields = [""; FIELD_COUNT];
    let (mut dev_col, mut year_col, mut hack_col, mut size_col, mut players_col, mut kinds_col) =
        ("", "", "", "", "", "");
    let mut count = 0usize;

    for (idx, cell) in trimmed.split('\t').enumerate() {
        count = idx + 1;
        if idx == columns.key {
            fields[F_KEY] = cell;
        } else if idx == columns.name {
            fields[F_NAME] = cell;
        } else if columns.region == Some(idx) {
            fields[F_REGION] = cell;
        } else if columns.publisher == Some(idx) {
            fields[F_PUBLISHER] = cell;
        } else if columns.developer == Some(idx) {
            dev_col = cell;
        } else if columns.product == Some(idx) {
            fields[F_PRODUCT] = cell;
        } else if columns.box_url == Some(idx) {
            fields[F_BOX_URL] = cell;
        } else if columns.snap_url == Some(idx) {
            fields[F_SNAP_URL] = cell;
        } else if columns.code == Some(idx) {
            fields[F_CODE] = cell;
        } else if columns.disc == Some(idx) {
            fields[F_DISC] = cell;
        } else if columns.rev == Some(idx) {
            fields[F_REV] = cell;
        } else if columns.tags == Some(idx) {
            fields[F_TAGS] = cell;
        } else if columns.genres == Some(idx) {
            fields[F_GENRES] = cell;
        } else if columns.hack_kind == Some(idx) {
            fields[F_HACK_KIND] = cell;
        } else if columns.hack_src == Some(idx) {
            fields[F_HACK_SRC] = cell;
        } else if columns.year == Some(idx) {
            year_col = cell;
        } else if columns.is_hack == Some(idx) {
            hack_col = cell;
        } else if columns.size == Some(idx) {
            size_col = cell;
        } else if columns.players == Some(idx) {
            players_col = cell;
        } else if columns.kinds == Some(idx) {
            kinds_col = cell;
        }
    }
    if count != columns.count {
        return Err(ExtrasError::MalformedRow);
    }
    if fields[F_PUBLISHER].is_empty() && !dev_col.is_empty() {
        fields[F_PUBLISHER] = dev_col;
    }

    validate_row_fields(&fields)?;
    let scalars = RowScalars {
        year: parse_opt_year(year_col)?,
        size: parse_opt_u64(size_col)?,
        players: parse_opt_u8(players_col)?,
        thumb_kinds: ThumbKinds::parse(kinds_col)?,
        is_hack: columns.is_hacks_table || parse_opt_flag(hack_col)?,
    };
    out.push(PackedRetroRow::pack(arena, fields, scalars)?);
    Ok(())
}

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
