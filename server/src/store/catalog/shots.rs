//! Multi-platform screenshot provenance and on-demand shard coordinator.

use super::super::details::{Shot, ShotLayout};
use super::super::extras::index::{ShotsTable, StoreIndex};
use super::super::extras::shard::{MAX_SHOTS, ShotFolder, ShotPointer, shard_bucket, shard_filename, shard_key};
use super::super::extras::{ExtrasError, is_commit_sha};
use super::url::is_safe_https_url;
use super::{RetroRow, RetroRowRef, StorePlatform};

const MAX_KEY_LEN: usize = 64;
const TITLE_ID_LEN: usize = 16;
const CODE4_LEN: usize = 4;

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

/// Optional box-art and snapshot pointers for a retro entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RetroMedia<'a> {
    pub box_url: Option<&'a str>,
    pub snap_url: Option<&'a str>,
}

impl<'a> RetroMedia<'a> {
    /// Extracts optional media links from a `RetroRow`.
    pub fn from_row(row: &'a RetroRow) -> RetroMedia<'a> {
        RetroMedia { box_url: row.box_url.as_deref(), snap_url: row.snap_url.as_deref() }
    }

    /// Extracts optional media links from a borrowed `RetroRowRef`.
    pub fn from_ref(row: RetroRowRef<'a>) -> RetroMedia<'a> {
        RetroMedia { box_url: row.box_url(), snap_url: row.snap_url() }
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
    if bytes.is_empty() || bytes.len() > MAX_KEY_LEN || !bytes[0].is_ascii_alphanumeric() {
        return None;
    }
    let valid = bytes.iter().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    valid.then_some(raw)
}

/// Expands a validated `3dsdb` screenshot URL from `index`.
#[inline(never)]
pub fn expand_dsdb_url(index: &StoreIndex, folder: ShotFolder, id: &str, number: u8) -> Result<String, ExtrasError> {
    if !is_commit_sha(&index.dsdb_commit) {
        return Err(ExtrasError::InvalidCommit);
    }
    if number == 0 || number > MAX_SHOTS {
        return Err(ExtrasError::OutOfBounds);
    }
    let mut id_buf = [0u8; TITLE_ID_LEN];
    let clean_id = normalize_dsdb_id(id, &mut id_buf).ok_or(ExtrasError::MalformedRow)?;
    let lower_commit = index.dsdb_commit.to_ascii_lowercase();
    let folder_str = folder.as_str();

    let expanded = if index.dsdb_url_template.is_empty() {
        format!(
            "https://raw.githubusercontent.com/ghost-land/3dsdb/{lower_commit}/db/3ds/{folder_str}/{clean_id}/screenshots/screenshot_{number}.jpg"
        )
    } else {
        if !index.dsdb_url_template.starts_with("https://") {
            return Err(ExtrasError::InvalidUrl);
        }
        let num_str = number.to_string();
        let url = index
            .dsdb_url_template
            .replace("{commit}", &lower_commit)
            .replace("{folder}", folder_str)
            .replace("{id}", clean_id)
            .replace("{n}", &num_str);
        if url.contains('{') || url.contains('}') {
            return Err(ExtrasError::InvalidUrl);
        }
        url
    };

    if !is_safe_https_url(&expanded) {
        return Err(ExtrasError::InvalidUrl);
    }
    Ok(expanded)
}

/// Resolves validated screenshot URLs and layout provenance.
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
        push_unique(&mut out, box_art.into(), layout, ShotKind::BoxArt);
    }
    out
}

/// Resolves on-demand description shard coordinates without preloading.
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

fn build_shard_target(shard_platform: &'static str, key: &str, product: Option<&str>) -> DescShardTarget {
    let lookup_key = shard_key(shard_platform, key, product);
    let bucket = shard_bucket(&lookup_key);
    let bucket_hex = format!("{bucket:02x}");
    let filename = shard_filename(bucket);
    DescShardTarget { shard_platform, lookup_key, bucket, bucket_hex, filename }
}

fn shard_candidates(platform: StorePlatform, clean_key: &str) -> &'static [&'static str] {
    if platform == StorePlatform::DsAndDsi {
        if is_dsi_key(clean_key) { &["dsi", "nds"] } else { &["nds", "dsi"] }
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

fn is_dsi_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    let is_tid = bytes.len() == TITLE_ID_LEN && bytes.iter().all(u8::is_ascii_hexdigit);
    let is_dsi_code = bytes.len() == CODE4_LEN
        && matches!(bytes[0], b'K' | b'k' | b'H' | b'h')
        && bytes.iter().all(u8::is_ascii_alphanumeric);
    is_tid || is_dsi_code
}

fn normalize_dsdb_id<'a>(id: &str, buf: &'a mut [u8; TITLE_ID_LEN]) -> Option<&'a str> {
    let bytes = id.as_bytes();
    let is_tid = bytes.len() == TITLE_ID_LEN && bytes.iter().all(u8::is_ascii_hexdigit);
    let is_code4 = bytes.len() == CODE4_LEN && bytes.iter().all(u8::is_ascii_alphanumeric);
    if !is_tid && !is_code4 {
        return None;
    }
    for (slot, byte) in buf.iter_mut().zip(bytes) {
        *slot = byte.to_ascii_uppercase();
    }
    std::str::from_utf8(&buf[..bytes.len()]).ok()
}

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
