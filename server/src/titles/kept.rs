//! What a scan read of each title, kept between runs.

use std::io;
use std::sync::{Arc, Mutex, Once};

use super::forwarder;
use crate::bytes::{u16_le, u32_le, u64_le};
use crate::card;
use crate::lock::LockExt;
use crate::platform::{CoreInfo, CoreMode, Fs, Items, Media, Named, Probed, Runner, Stage, Title};
use crate::storage::TITLES_FILE;

/// The file's first bytes; earlier files lack runner details.
const MAGIC: [u8; 4] = *b"H3T3";
/// The checksum that ends the file.
const SUM_BYTES: usize = 4;
/// Pixels of a kept icon: 24 by 24.
pub const ICON_PIXELS: usize = 24 * 24;
/// Far above a full console's titles and their icons.
const FILE_BYTES_MAX: u64 = 4 << 20;
/// A row's flags: the parts that follow them.
const HAS_ITEMS: u8 = 1;
const HAS_TOTAL: u8 = 2;
const HAS_DATE: u8 = 4;
const HAS_FULL_NAME: u8 = 8;
const HAS_ICON: u8 = 16;
const HAS_GAME: u8 = 32;
/// Encoded runner kinds for forwarder rows.
const RUNNER_CARD: u8 = 0;
const RUNNER_RED_VIPER: u8 = 1;
const RUNNER_CORE: u8 = 2;
/// Flags packed beside a core runner.
const CORE_SHARED: u8 = 1;
const CORE_HAS_VERSION: u8 = 2;

/// One installed build; an update or reinstall changes it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Build {
    pub id: u64,
    pub media: Media,
    pub version: u16,
    pub size: u64,
}

/// What a build's files told a scan.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Reading {
    pub product: String,
    pub items: Option<Items>,
    /// Seconds since 1970 when installed.
    pub installed: Option<u64>,
    pub name: String,
    /// The long name, where it differs from `name`.
    pub full_name: Option<String>,
    pub publisher: String,
    /// Bits of the regions it is locked to.
    pub region: u32,
    /// 24 by 24; empty without an icon.
    pub small: Arc<[u16]>,
    /// What a forwarder or icon starts.
    pub starts: Option<Probed>,
}

impl Build {
    /// A listed title's build; none without its media.
    pub fn of(title: &Title) -> Option<Build> {
        Some(Build { id: title.id, media: title.media?, version: title.version, size: title.size })
    }
}

impl Reading {
    /// What a read title tells; none before its details.
    pub fn of(title: &Title) -> Option<Reading> {
        let named = title.named.as_deref().cloned().unwrap_or_default();
        (title.stage == Stage::Detailed).then(|| Reading {
            product: title.product.clone(),
            items: title.items,
            installed: title.installed,
            name: named.name,
            full_name: named.full_name,
            publisher: named.publisher,
            region: named.region,
            small: named.small,
            starts: title
                .starts
                .as_ref()
                .map(|starts| Probed { path: starts.path.clone(), runner: starts.runner.clone() }),
        })
    }

    /// Its icon file's part; none when it told nothing.
    pub fn named(&self) -> Option<Named> {
        let is_blank = self.name.is_empty() && self.small.is_empty() && self.publisher.is_empty();
        (!is_blank).then(|| Named {
            name: self.name.clone(),
            full_name: self.full_name.clone(),
            publisher: self.publisher.clone(),
            small: self.small.clone(),
            region: self.region,
        })
    }

    /// `build` listed with all this tells.
    pub fn title(&self, build: &Build) -> Title {
        Title {
            id: build.id,
            media: Some(build.media),
            version: build.version,
            size: build.size,
            product: self.product.clone(),
            name: self.name.clone(),
            items: self.items,
            installed: self.installed,
            named: self.named().map(Arc::new),
            starts: self.starts.clone().map(forwarder::probed),
            on_home: None,
            stage: Stage::Detailed,
        }
    }
}

fn media_byte(media: Media) -> Option<u8> {
    match media {
        Media::Sd => Some(0),
        Media::Nand => Some(1),
        Media::GameCard => None,
    }
}

fn put_text(out: &mut Vec<u8>, text: &str) -> Option<()> {
    out.extend(u16::try_from(text.len()).ok()?.to_le_bytes());
    out.extend(text.as_bytes());
    Some(())
}

fn put_starts(out: &mut Vec<u8>, starts: &Probed) -> Option<()> {
    put_text(out, &starts.path)?;
    match &starts.runner {
        Runner::Card => out.push(RUNNER_CARD),
        Runner::RedViper => out.push(RUNNER_RED_VIPER),
        Runner::Core(info) => {
            out.push(RUNNER_CORE);
            let mode = if info.mode == CoreMode::Shared { CORE_SHARED } else { 0 };
            let version = if info.version.is_some() { CORE_HAS_VERSION } else { 0 };
            out.push(mode | version);
            if let Some(core_ver) = info.version {
                out.extend(core_ver.to_le_bytes());
            }
            put_text(out, &info.key)?;
        }
    }
    Some(())
}

/// One row; none for a card's title or oversized text.
fn row(build: &Build, reading: &Reading) -> Option<Vec<u8>> {
    let has = |is_there: bool, flag: u8| if is_there { flag } else { 0 };
    let has_icon = reading.small.len() == ICON_PIXELS;
    let flags = has(reading.items.is_some(), HAS_ITEMS)
        | has(reading.items.is_some_and(|items| items.total.is_some()), HAS_TOTAL)
        | has(reading.installed.is_some(), HAS_DATE)
        | has(reading.full_name.is_some(), HAS_FULL_NAME)
        | has(has_icon, HAS_ICON)
        | has(reading.starts.is_some(), HAS_GAME);
    let mut out = Vec::new();
    out.extend(build.id.to_le_bytes());
    out.push(media_byte(build.media)?);
    out.extend(build.version.to_le_bytes());
    out.extend(build.size.to_le_bytes());
    out.extend(reading.region.to_le_bytes());
    out.push(flags);
    if let Some(items) = reading.items {
        out.extend(items.installed.to_le_bytes());
        out.extend(items.total.unwrap_or_default().to_le_bytes());
    }
    out.extend(reading.installed.unwrap_or_default().to_le_bytes());
    put_text(&mut out, &reading.product)?;
    put_text(&mut out, &reading.name)?;
    put_text(&mut out, reading.full_name.as_deref().unwrap_or_default())?;
    put_text(&mut out, &reading.publisher)?;
    if has_icon {
        out.extend(reading.small.iter().flat_map(|pixel| pixel.to_le_bytes()));
    }
    if let Some(starts) = &reading.starts {
        put_starts(&mut out, starts)?;
    }
    Some(out)
}

/// The file for `rows`, read in the console's `language`.
pub fn pack(language: u8, rows: &[(Build, Arc<Reading>)]) -> Vec<u8> {
    let packed: Vec<Vec<u8>> = rows.iter().filter_map(|(build, reading)| row(build, reading)).collect();
    let mut out = MAGIC.to_vec();
    out.push(language);
    out.extend((packed.len() as u32).to_le_bytes());
    packed.iter().for_each(|row| out.extend(row));
    out.extend(crc32fast::hash(&out).to_le_bytes());
    out
}

/// Reads a packed file from its start.
struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let part = self.bytes.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(part)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    fn u16(&mut self) -> Option<u16> {
        u16_le(self.take(2)?, 0)
    }

    fn u32(&mut self) -> Option<u32> {
        u32_le(self.take(4)?, 0)
    }

    fn u64(&mut self) -> Option<u64> {
        u64_le(self.take(8)?, 0)
    }

    fn text(&mut self) -> Option<String> {
        let count = usize::from(self.u16()?);
        String::from_utf8(self.take(count)?.to_vec()).ok()
    }

    fn starts(&mut self) -> Option<Probed> {
        let path = self.text()?;
        let runner = match self.u8()? {
            RUNNER_CARD => (!path.is_empty()).then_some(Runner::Card)?,
            RUNNER_RED_VIPER => path.is_empty().then_some(Runner::RedViper)?,
            RUNNER_CORE => {
                let bits = self.u8()?;
                if path.is_empty() || bits & !(CORE_SHARED | CORE_HAS_VERSION) != 0 {
                    return None;
                }
                let mode = if bits & CORE_SHARED == 0 { CoreMode::Own } else { CoreMode::Shared };
                let version =
                    if bits & CORE_HAS_VERSION != 0 { Some(self.u16().filter(|ver| *ver > 0)?) } else { None };
                let key = self.text().filter(|key| !key.is_empty())?;
                Runner::Core(CoreInfo { key, version, mode })
            }
            _ => return None,
        };
        Some(Probed { path, runner })
    }

    fn row(&mut self) -> Option<(Build, Arc<Reading>)> {
        let id = self.u64()?;
        let media = [Media::Sd, Media::Nand]
            .into_iter()
            .find(|media| media_byte(*media) == self.bytes.get(self.at).copied())?;
        self.at += 1;
        let build = Build { id, media, version: self.u16()?, size: self.u64()? };
        let (region, flags) = (self.u32()?, self.u8()?);
        let items = if flags & HAS_ITEMS == 0 {
            None
        } else {
            let (installed, total) = (self.u32()?, self.u32()?);
            Some(Items { installed, total: (flags & HAS_TOTAL != 0).then_some(total) })
        };
        let installed = (flags & HAS_DATE != 0).then_some(self.u64()?);
        let (product, name) = (self.text()?, self.text()?);
        let full_name = (flags & HAS_FULL_NAME != 0).then_some(self.text()?);
        let publisher = self.text()?;
        let small: Arc<[u16]> = if flags & HAS_ICON == 0 {
            Arc::default()
        } else {
            self.take(ICON_PIXELS * 2)?.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect()
        };
        let starts = if flags & HAS_GAME == 0 { None } else { Some(self.starts()?) };
        let reading = Reading { product, items, installed, name, full_name, publisher, region, small, starts };
        Some((build, Arc::new(reading)))
    }
}

/// The checksum a file ends with; it tells files apart.
fn sum_of(bytes: &[u8]) -> Option<u32> {
    u32_le(bytes, bytes.len().checked_sub(SUM_BYTES)?)
}

/// A file's rows; none when damaged or another language's.
pub fn unpack(language: u8, bytes: &[u8]) -> Option<Vec<(Build, Arc<Reading>)>> {
    let body = bytes.get(..bytes.len().checked_sub(SUM_BYTES)?)?;
    if sum_of(bytes) != Some(crc32fast::hash(body)) {
        return None;
    }
    let mut cursor = Cursor { bytes: body, at: 0 };
    if cursor.take(MAGIC.len())? != MAGIC || cursor.u8()? != language {
        return None;
    }
    let count = cursor.u32()?;
    let mut rows = Vec::new();
    for _ in 0..count {
        rows.push(cursor.row()?);
    }
    (cursor.at == body.len()).then_some(rows)
}

/// Sort key for a build, matching `Build` equality.
fn build_key(build: &Build) -> (u64, u8, u16, u64) {
    let media = match build.media {
        Media::Sd => 0,
        Media::Nand => 1,
        Media::GameCard => 2,
    };
    (build.id, media, build.version, build.size)
}

/// Deduplicates and sorts `rows` by build key, keeping last.
fn sort_readings(rows: Vec<(Build, Arc<Reading>)>) -> Vec<(Build, Arc<Reading>)> {
    let mut sorted = Vec::with_capacity(rows.len());
    for (build, reading) in rows {
        let key = build_key(&build);
        if sorted.last().is_none_or(|(last, _)| build_key(last) < key) {
            sorted.push((build, reading));
            continue;
        }
        match sorted.binary_search_by_key(&key, |(kept, _)| build_key(kept)) {
            Ok(at) => sorted[at].1 = reading,
            Err(at) => sorted.insert(at, (build, reading)),
        }
    }
    sorted
}

/// What the store holds, under one lock.
#[derive(Default)]
struct Held {
    readings: Vec<(Build, Arc<Reading>)>,
    /// The checksum of the file as last read or written.
    saved: Option<u32>,
    /// Titles forgotten since the running scan began.
    dropped: Vec<u64>,
    /// Everything was dropped since the running scan began.
    is_cleared: bool,
}

/// The readings of every listed build, and the file's state.
pub struct Kept {
    held: Mutex<Held>,
    restored: Once,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept { held: Mutex::default(), restored: Once::new() }
    }
}

impl Kept {
    /// Reads the file, the first time only.
    pub fn restore(&self, fs: &dyn Fs, language: u8) {
        self.restored.call_once(|| {
            let Ok(bytes) = card::read_kept(fs, TITLES_FILE, FILE_BYTES_MAX) else { return };
            if let Some(rows) = unpack(language, &bytes) {
                let mut held = self.held.locked();
                held.saved = sum_of(&bytes);
                if !held.is_cleared {
                    let kept = rows.into_iter().filter(|(build, _)| !held.dropped.contains(&build.id)).collect();
                    held.readings = sort_readings(kept);
                }
            }
        });
    }

    /// Starts what `keep` ends; drops after this stay out.
    pub fn begin_keep(&self) {
        let mut held = self.held.locked();
        (held.dropped, held.is_cleared) = (Vec::new(), false);
    }

    /// Starts what `keep` ends; the first reads the file.
    pub fn begin(&self, fs: &dyn Fs, language: u8) {
        self.restore(fs, language);
        self.begin_keep();
    }

    pub fn of(&self, build: &Build) -> Option<Arc<Reading>> {
        let key = build_key(build);
        let held = self.held.locked();
        held.readings
            .binary_search_by_key(&key, |(kept, _)| build_key(kept))
            .ok()
            .map(|at| Arc::clone(&held.readings[at].1))
    }

    /// Drops every build of `id`, as an install does.
    pub fn forget(&self, id: u64) {
        let mut held = self.held.locked();
        held.readings.retain(|(build, _)| build.id != id);
        held.dropped.push(id);
    }

    /// Drops every reading; the next scan reads all again.
    pub fn clear(&self) {
        let mut held = self.held.locked();
        held.readings.clear();
        held.is_cleared = true;
    }

    /// Ends what `begin` started: keeps `rows`, writes on a change.
    pub fn keep(&self, fs: &dyn Fs, language: u8, mut rows: Vec<(Build, Arc<Reading>)>) -> io::Result<()> {
        let mut held = self.held.locked();
        // What was dropped while the scan ran stays dropped.
        rows.retain(|(build, _)| !held.is_cleared && !held.dropped.contains(&build.id));
        let bytes = pack(language, &rows);
        held.readings = sort_readings(rows);
        let sum = sum_of(&bytes);
        if held.saved == sum {
            return Ok(());
        }
        drop(held);
        card::write_whole(fs, TITLES_FILE, &bytes)?;
        self.held.locked().saved = sum;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
