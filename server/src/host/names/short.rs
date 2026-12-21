//! FAT 8.3 short alias rules for the stand-in card.

/// Maximum stem bytes in a DOS 8.3 short name.
const MAX_STEM: usize = 8;
/// Maximum extension bytes in a DOS 8.3 short name.
const MAX_EXT: usize = 3;
/// Maximum stem prefix kept before a numeric tail.
const MAX_BASE: usize = 6;

/// Whether `byte` is allowed in a FAT 8.3 name.
fn is_short_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'-'
                | b'@'
                | b'^'
                | b'_'
                | b'`'
                | b'{'
                | b'}'
                | b'~'
        )
}

/// Whether `name` already fits a FAT 8.3 directory entry.
pub(super) fn is_valid_8_3(name: &str) -> bool {
    if name.is_empty() || name.starts_with('.') || !name.is_ascii() {
        return false;
    }
    let (stem, ext) = match name.split_once('.') {
        Some((stem, ext)) => {
            if ext.is_empty() || ext.contains('.') {
                return false;
            }
            (stem, ext)
        }
        None => (name, ""),
    };
    !stem.is_empty()
        && stem.len() <= MAX_STEM
        && ext.len() <= MAX_EXT
        && stem.bytes().all(is_short_byte)
        && ext.bytes().all(is_short_byte)
}

/// Collects up to `limit` uppercase 8.3 bytes from `raw`.
fn sanitize(raw: &str, limit: usize) -> String {
    let mut out = String::with_capacity(limit);
    for ch in raw.chars() {
        if out.len() >= limit {
            break;
        }
        if matches!(ch, '.' | ' ') {
            continue;
        }
        let upper = ch.to_ascii_uppercase();
        if upper.is_ascii() && is_short_byte(upper as u8) {
            out.push(upper);
        } else {
            out.push('_');
        }
    }
    out
}

/// Generates a unique uppercase 8.3 alias for `name`.
pub(super) fn generate(name: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let trimmed = name.trim_start_matches('.');
    let (raw_stem, raw_ext) = trimmed.rsplit_once('.').unwrap_or((trimmed, ""));
    let mut base = sanitize(raw_stem, MAX_BASE);
    if base.is_empty() {
        base.push('_');
    }
    let ext = sanitize(raw_ext, MAX_EXT);
    for n in 1u64.. {
        let tail = format!("~{n}");
        let keep = MAX_STEM.saturating_sub(tail.len());
        let stem = &base[..base.len().min(keep)];
        let candidate = if ext.is_empty() { format!("{stem}{tail}") } else { format!("{stem}{tail}.{ext}") };
        if !is_taken(&candidate) {
            return candidate;
        }
    }
    String::new()
}
