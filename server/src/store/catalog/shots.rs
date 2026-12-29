//! Multi-platform screenshot provenance and on-demand shard coordinator.

use super::super::details::{Shot, ShotLayout};
use super::super::extras::index::{ShotsTable, StoreIndex};
use super::super::extras::shard::{
    MAX_SHOTS, ShotFolder, ShotPointer, shard_bucket, shard_filename, shard_key, shard_lookup_key,
};
use super::super::extras::{ExtrasError, is_commit_sha};
use super::super::words::is_hidden;
use super::url::is_safe_https_url;
use super::{CatalogEntryRef, RetroRow, RetroRowRef, StorePlatform, ThumbKinds};

const MAX_KEY_LEN: usize = 64;
const TITLE_ID_LEN: usize = 16;
const CODE4_LEN: usize = 4;
const MAX_ENCODED_THUMB_LEN: usize = 424;
const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";
const LIBRETRO_BASE: &str = "https://raw.githubusercontent.com/libretro-thumbnails";
const DSDB_URL_TEMPLATE: &str =
    "https://raw.githubusercontent.com/ghost-land/3dsdb/{commit}/db/3ds/{folder}/{id}/screenshots/screenshot_{n}.jpg";

/// Provenance kind of a resolved screenshot or artwork link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotKind {
    Screenshot,
    Snap,
    BoxArt,
}

/// One validated screenshot URL paired with its screen layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedShot {
    pub url: String,
    pub layout: ShotLayout,
    pub kind: ShotKind,
}

impl ResolvedShot {
    /// Converts this resolved entry into a store viewer `Shot`.
    pub fn into_shot(self) -> Shot {
        Shot { link: self.url, caption: String::new(), layout: self.layout }
    }
}

/// Optional box-art, snapshot, and thumbnail metadata for retro entries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RetroMedia<'a> {
    pub box_url: Option<&'a str>,
    pub snap_url: Option<&'a str>,
    pub name: Option<&'a str>,
    pub code4: Option<&'a str>,
    pub source_table: Option<&'a str>,
    pub thumb_kinds: ThumbKinds,
}

impl<'a> RetroMedia<'a> {
    /// Extracts media links and thumbnail metadata from `RetroRow`.
    pub fn from_row(row: &'a RetroRow) -> RetroMedia<'a> {
        RetroMedia {
            box_url: row.box_url.as_deref(),
            snap_url: row.snap_url.as_deref(),
            name: (!row.name.is_empty()).then_some(row.name.as_str()),
            code4: row.code.as_deref(),
            source_table: None,
            thumb_kinds: row.thumb_kinds,
        }
    }

    /// Extracts media links and thumbnail metadata from `RetroRowRef`.
    pub fn from_ref(row: RetroRowRef<'a>) -> RetroMedia<'a> {
        RetroMedia {
            box_url: row.box_url(),
            snap_url: row.snap_url(),
            name: (!row.name().is_empty()).then_some(row.name()),
            code4: row.code(),
            source_table: None,
            thumb_kinds: row.thumb_kinds(),
        }
    }

    /// Extracts media links and source table from `CatalogEntryRef`.
    pub fn from_entry(entry: CatalogEntryRef<'a>) -> RetroMedia<'a> {
        let source = entry.source_table();
        RetroMedia { source_table: (!source.is_empty()).then_some(source), ..RetroMedia::from_ref(entry.row()) }
    }

    /// Whether any explicit link or thumbnail flag is present.
    pub const fn has_media(self) -> bool {
        self.snap_url.is_some() || self.box_url.is_some() || !self.thumb_kinds.is_empty()
    }
}

/// Optional metadata sources consulted for screenshot resolution.
#[derive(Clone, Copy, Debug, Default)]
pub struct ShotSources<'a> {
    pub index: Option<&'a StoreIndex>,
    pub shots_table: Option<&'a ShotsTable>,
    pub pointer: Option<&'a ShotPointer>,
    pub retro: RetroMedia<'a>,
}

/// On-demand description shard coordinates for one title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DescShardTarget {
    pub shard_platform: &'static str,
    pub lookup_key: String,
    pub bucket: u8,
    pub bucket_hex: String,
    pub filename: String,
}

impl DescShardTarget {
    /// Returns the `(shard_platform, shard_bucket_hex)` pair.
    pub fn pair(&self) -> (&'static str, &str) {
        (self.shard_platform, &self.bucket_hex)
    }

    /// Relative manifest path for this platform's shards.
    pub fn manifest_path(&self) -> String {
        format!("desc/{}/manifest.tsv", self.shard_platform)
    }

    /// Relative path for this title's compressed shard.
    pub fn shard_path(&self) -> String {
        format!("desc/{}/{}", self.shard_platform, self.filename)
    }
}

/// Resolves screenshot layout provenance from a raw platform key.
pub fn layout_for_platform_key(raw_platform: &str) -> ShotLayout {
    StorePlatform::from_key(raw_platform).map_or(ShotLayout::Auto, StorePlatform::shot_layout)
}

/// Returns `raw` when safe for keys and URL segments.
pub fn sanitize_safe_key(raw: &str) -> Option<&str> {
    let bytes = raw.as_bytes();
    if bytes.is_empty()
        || bytes.len() > MAX_KEY_LEN
        || !bytes[0].is_ascii_alphanumeric()
        || bytes[bytes.len() - 1] == b'.'
        || raw.contains("..")
    {
        return None;
    }
    let valid = bytes.iter().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    valid.then_some(raw)
}

/// Expands a validated `3dsdb` screenshot URL from `index`.
#[optimize(size)]
#[inline(never)]
pub fn expand_dsdb_url(index: &StoreIndex, folder: ShotFolder, id: &str, number: u8) -> Result<String, ExtrasError> {
    if !is_commit_sha(&index.dsdb_commit) {
        return Err(ExtrasError::InvalidCommit);
    }
    if number == 0 || number > MAX_SHOTS {
        return Err(ExtrasError::OutOfBounds);
    }
    if !index.dsdb_url_template.is_empty() && index.dsdb_url_template != DSDB_URL_TEMPLATE {
        return Err(ExtrasError::InvalidUrl);
    }
    let mut id_buf = [0u8; TITLE_ID_LEN];
    let clean_id = normalize_dsdb_id(id, &mut id_buf).ok_or(ExtrasError::MalformedRow)?;
    let lower_commit = index.dsdb_commit.to_ascii_lowercase();
    let folder_str = folder.as_str();

    let expanded = format!(
        "https://raw.githubusercontent.com/ghost-land/3dsdb/{lower_commit}/db/3ds/{folder_str}/{clean_id}/screenshots/screenshot_{number}.jpg"
    );
    if !is_safe_https_url(&expanded) {
        return Err(ExtrasError::InvalidUrl);
    }
    Ok(expanded)
}

/// Resolves validated screenshot URLs and layout provenance.
#[optimize(size)]
#[inline(never)]
pub fn resolve_shots(platform: StorePlatform, key: &str, sources: &ShotSources<'_>) -> Vec<ResolvedShot> {
    let layout = platform.shot_layout();
    let mut out = Vec::new();

    if let Some(clean_key) = sanitize_safe_key(key)
        && let Some(index) = sources.index
    {
        let pointer = sources
            .pointer
            .cloned()
            .or_else(|| sources.shots_table.and_then(|table| lookup_shot_table(table, clean_key)));
        if let Some(ptr) = pointer
            && ptr.count > 0
            && ptr.count <= MAX_SHOTS
        {
            for number in 1..=ptr.count {
                if let Ok(url) = expand_dsdb_url(index, ptr.folder, &ptr.target_id, number) {
                    push_unique(&mut out, url, layout, ShotKind::Screenshot);
                }
            }
        }
    }

    if let Some(snap) = sources.retro.snap_url
        && is_safe_https_url(snap)
    {
        push_unique(&mut out, snap.into(), layout, ShotKind::Snap);
    }
    if let Some(box_art) = sources.retro.box_url
        && is_safe_https_url(box_art)
    {
        push_unique(&mut out, box_art.into(), ShotLayout::Auto, ShotKind::BoxArt);
    }
    push_libretro_shots(&mut out, platform, key, layout, sources.retro);
    out
}

/// Maps a retro source table key to `libretro-thumbnails` repo.
#[optimize(size)]
fn libretro_repo_for_table(raw: &str) -> Option<&'static str> {
    const MAP: &[(&str, &str)] = &[
        ("fds", "Nintendo_-_Family_Computer_Disk_System"),
        ("mame2003", "MAME"),
        ("mame2000", "MAME"),
        ("fbneo", "FBNeo_-_Arcade_Games"),
        ("dsi", "Nintendo_-_Nintendo_DSi"),
        ("nds", "Nintendo_-_Nintendo_DS"),
        ("nes", "Nintendo_-_Nintendo_Entertainment_System"),
        ("gba", "Nintendo_-_Game_Boy_Advance"),
        ("gb", "Nintendo_-_Game_Boy"),
        ("gbc", "Nintendo_-_Game_Boy_Color"),
        ("snes", "Nintendo_-_Super_Nintendo_Entertainment_System"),
        ("md", "Sega_-_Mega_Drive_-_Genesis"),
        ("sms", "Sega_-_Master_System_-_Mark_III"),
        ("gg", "Sega_-_Game_Gear"),
        ("pce", "NEC_-_PC_Engine_-_TurboGrafx_16"),
        ("psx", "Sony_-_PlayStation"),
        ("vb", "Nintendo_-_Virtual_Boy"),
        ("ngp", "SNK_-_Neo_Geo_Pocket"),
        ("ngpc", "SNK_-_Neo_Geo_Pocket_Color"),
        ("ws", "Bandai_-_WonderSwan"),
        ("wsc", "Bandai_-_WonderSwan_Color"),
        ("a2600", "Atari_-_2600"),
        ("a7800", "Atari_-_7800"),
        ("lynx", "Atari_-_Lynx"),
        ("32x", "Sega_-_32X"),
        ("sg1000", "Sega_-_SG-1000"),
        ("n64", "Nintendo_-_Nintendo_64"),
    ];
    let base = if raw.len() > 6 && raw.as_bytes()[raw.len() - 6..].eq_ignore_ascii_case(b"-hacks") {
        &raw[..raw.len() - 6]
    } else {
        raw
    };
    MAP.iter().find(|&&(key, _)| key.eq_ignore_ascii_case(base)).map(|&(_, repo)| repo)
}

/// Maps source table or platform to `libretro-thumbnails` repo.
#[optimize(size)]
fn libretro_repo(
    platform: StorePlatform,
    key: &str,
    code4: Option<&str>,
    source_table: Option<&str>,
) -> Option<&'static str> {
    if let Some(repo) = source_table.and_then(libretro_repo_for_table) {
        return Some(repo);
    }
    match platform {
        StorePlatform::DsAndDsi => {
            let code = code4.filter(|val| !val.is_empty()).unwrap_or(key);
            if is_dsi_code4(code) { Some("Nintendo_-_Nintendo_DSi") } else { Some("Nintendo_-_Nintendo_DS") }
        }
        _ => platform.retro_table_keys().first().and_then(|table| libretro_repo_for_table(table)),
    }
}

/// Sanitizes and percent-encodes a title for `libretro-thumbnails`.
#[optimize(size)]
fn encode_libretro_name(raw: &str) -> Option<String> {
    if raw.trim().is_empty()
        || raw == "."
        || raw == ".."
        || raw.len() > MAX_ENCODED_THUMB_LEN
        || raw.chars().any(|ch| is_hidden(ch) || matches!(ch, '\u{2028}' | '\u{2029}'))
    {
        return None;
    }
    let mut encoded = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        let mapped = match byte {
            b'&' | b'*' | b'/' | b':' | b'`' | b'"' | b'<' | b'>' | b'?' | b'\\' | b'|' => b'_',
            other => other,
        };
        if mapped.is_ascii_alphanumeric() || matches!(mapped, b'.' | b'_' | b'~' | b'-') {
            encoded.push(mapped as char);
        } else {
            encoded.push('%');
            encoded.push(HEX_UPPER[usize::from(mapped >> 4)] as char);
            encoded.push(HEX_UPPER[usize::from(mapped & 0x0F)] as char);
        }
        if encoded.len() > MAX_ENCODED_THUMB_LEN {
            return None;
        }
    }
    Some(encoded)
}

#[optimize(size)]
#[inline(never)]
fn push_libretro_shots(
    out: &mut Vec<ResolvedShot>,
    platform: StorePlatform,
    key: &str,
    layout: ShotLayout,
    retro: RetroMedia<'_>,
) {
    if retro.thumb_kinds.is_empty() {
        return;
    }
    let Some(repo) = libretro_repo(platform, key, retro.code4, retro.source_table) else { return };
    let Some(name) = retro.name.and_then(encode_libretro_name) else { return };
    let folders = [
        (retro.thumb_kinds.has_snap(), "Named_Snaps", layout, ShotKind::Snap),
        (retro.thumb_kinds.has_title(), "Named_Titles", layout, ShotKind::Screenshot),
        (retro.thumb_kinds.has_box(), "Named_Boxarts", ShotLayout::Auto, ShotKind::BoxArt),
    ];
    for (present, folder, shot_layout, kind) in folders {
        if !present {
            continue;
        }
        let mut url = String::with_capacity(LIBRETRO_BASE.len() + repo.len() + folder.len() + name.len() + 14);
        url.push_str(LIBRETRO_BASE);
        url.push('/');
        url.push_str(repo);
        url.push_str("/master/");
        url.push_str(folder);
        url.push('/');
        url.push_str(&name);
        url.push_str(".png");
        if is_safe_https_url(&url) {
            push_unique(out, url, shot_layout, kind);
        }
    }
}

/// Resolves on-demand description shard coordinates without preloading.
#[optimize(size)]
pub fn resolve_desc_shard(
    platform: StorePlatform,
    key: &str,
    product: Option<&str>,
    index: Option<&StoreIndex>,
) -> Option<DescShardTarget> {
    let clean_key = sanitize_safe_key(key)?;
    let candidates = shard_candidates(platform, clean_key);
    let shard_platform = match index {
        Some(idx) => candidates.iter().copied().find(|cand| idx.desc(cand).is_some())?,
        None => *candidates.first()?,
    };
    Some(build_shard_target(shard_platform, clean_key, product))
}

/// Resolves description shard coordinates for an explicit shard platform.
pub fn resolve_desc_shard_for_key(shard_platform: &str, key: &str, product: Option<&str>) -> Option<DescShardTarget> {
    let clean_key = sanitize_safe_key(key)?;
    let canonical = canonical_shard_platform(shard_platform)?;
    Some(build_shard_target(canonical, clean_key, product))
}

#[optimize(size)]
pub(crate) fn build_shard_target(shard_platform: &'static str, key: &str, product: Option<&str>) -> DescShardTarget {
    let bucket_key = shard_key(shard_platform, key, product);
    let lookup_key = shard_lookup_key(shard_platform, key);
    let bucket = shard_bucket(&bucket_key);
    let bucket_hex = format!("{bucket:02x}");
    let filename = shard_filename(bucket);
    DescShardTarget { shard_platform, lookup_key, bucket, bucket_hex, filename }
}

pub(crate) fn shard_candidates(platform: StorePlatform, clean_key: &str) -> &'static [&'static str] {
    if platform == StorePlatform::DsAndDsi {
        if is_title_id_hex(clean_key) {
            // KGG5 DSiWare 16-hex Title IDs live in `desc/3ds/`.
            &["3ds"]
        } else if is_dsi_code4(clean_key) {
            &["dsi", "nds"]
        } else {
            &["nds", "dsi"]
        }
    } else {
        platform.extras_shard_keys()
    }
}

fn canonical_shard_platform(raw: &str) -> Option<&'static str> {
    StorePlatform::ALL
        .into_iter()
        .flat_map(StorePlatform::extras_shard_keys)
        .copied()
        .find(|known| known.eq_ignore_ascii_case(raw))
}

fn is_title_id_hex(key: &str) -> bool {
    let bytes = key.as_bytes();
    bytes.len() == TITLE_ID_LEN && bytes.iter().all(u8::is_ascii_hexdigit)
}

fn is_dsi_code4(key: &str) -> bool {
    let bytes = key.as_bytes();
    bytes.len() == CODE4_LEN
        && matches!(bytes[0], b'H' | b'h' | b'K' | b'k' | b'Z' | b'z')
        && bytes.iter().all(u8::is_ascii_alphanumeric)
}

fn normalize_dsdb_id<'a>(id: &str, buf: &'a mut [u8; TITLE_ID_LEN]) -> Option<&'a str> {
    if !is_title_id_hex(id) {
        return None;
    }
    for (slot, byte) in buf.iter_mut().zip(id.bytes()) {
        *slot = byte.to_ascii_uppercase();
    }
    std::str::from_utf8(buf).ok()
}

#[optimize(size)]
fn lookup_shot_table(table: &ShotsTable, clean_key: &str) -> Option<ShotPointer> {
    if let Some(found) = table.lookup(clean_key) {
        return Some(found);
    }
    let bytes = clean_key.as_bytes();
    if bytes.len() > MAX_KEY_LEN {
        return None;
    }
    let mut buf = [0u8; MAX_KEY_LEN];
    for (slot, byte) in buf.iter_mut().zip(bytes) {
        *slot = byte.to_ascii_uppercase();
    }
    let upper = std::str::from_utf8(&buf[..bytes.len()]).ok()?;
    table.lookup(upper)
}

fn push_unique(out: &mut Vec<ResolvedShot>, url: String, layout: ShotLayout, kind: ShotKind) {
    if !out.iter().any(|existing| existing.url == url) {
        out.push(ResolvedShot { url, layout, kind });
    }
}
