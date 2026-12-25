//! A package's first bytes: its kind and title.

use std::io::{self, Read};

use sha2::{Digest, Sha256};

use crate::cia;
use crate::ds;
use crate::failure::{Failure, Fault, Result};
use crate::file_type::{self, Destination, FileType};
use crate::paths;
use crate::platform::{Fs, Media, Package, System, Titles};
use crate::pump::{Buffer, Source};
use crate::roms::places::Places;
use crate::signature::Release;
use crate::state::{State, Transfer, Versions};
use crate::title_id;
use crate::titles::tickets;
use crate::undo::{self, Cluster, Takes};
use crate::version::Version;
use crate::{VERSION, card, card::dirs};

/// The most a package may need before its title shows.
const MAX_HEAD_BYTES: usize = 64 * 1024;
/// A CIA's fixed header.
const CIA_HEADER_BYTES: usize = 32;
/// A ticket up to the end of its title ID.
const TICKET_HEAD_BYTES: usize = 0x240 + 0xA4;

/// What a package installs: its title and version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub title: u64,
    /// None for a ticket, which carries no version.
    pub version: Option<u16>,
}

impl Identity {
    /// Whether it is this app, its update or its add-on.
    pub fn is_ours(self, system: &dyn Titles) -> bool {
        // Started as a `.3dsx`, the app runs as no title.
        let running = system.own_title().map(|(id, _)| id);
        running.into_iter().chain([title_id::OWN]).any(|id| title_id::low(id) == title_id::low(self.title))
    }
}

pub(super) struct Prefix {
    pub buffer: Buffer,
    pub length: usize,
    pub package: Package,
    pub title: u64,
    pub version: Option<u16>,
    pub total: u64,
    /// The signed release a package of this app must match.
    pub release: Option<Release>,
    /// Watches the first NCCH header for the seed flag.
    pub seed: Option<cia::SeedWatch>,
    /// Bytes its files take on the card, once validated.
    pub needs: u64,
    /// When undo entries leave for them.
    pub takes: Takes,
    /// Whether its list names more bytes than it brings.
    pub is_short: bool,
}
impl Prefix {
    pub fn read(reader: &mut dyn Read, name: &str) -> Result<Self> {
        Self::read_as(reader, package(name)?)
    }
    /// Reads a package whose kind is already known.
    #[optimize(size)]
    pub fn read_as(reader: &mut dyn Read, package: Package) -> Result<Self> {
        let mut buffer = Buffer::default();
        let mut length = 0;
        read_until(reader, &mut buffer, &mut length, CIA_HEADER_BYTES)?;
        let (header, needs, total) = if package == Package::Cia {
            let h = cia::Header::parse(&buffer[..length]).ok_or_else(|| Fault::from(Failure::InvalidCiaHeader))?;
            let fixed = h.tmd_offset() + cia::align64(u64::from(h.tmd)) + u64::from(h.meta);
            if h.tmd_offset() > MAX_HEAD_BYTES as u64 || fixed.checked_add(cia::align64(h.content)).is_none() {
                return Err(Fault::from(Failure::InvalidPackageSize));
            }
            (Some(h), h.title_needs(), h.total())
        } else {
            (None, TICKET_HEAD_BYTES, 0)
        };
        if needs > MAX_HEAD_BYTES {
            return Err(Fault::from(Failure::PackageHeaderLarge));
        }
        read_until(reader, &mut buffer, &mut length, needs)?;
        let title = if package == Package::Cia {
            cia::cia_title(&buffer[..length])
        } else {
            tickets::title_of(&buffer[..length])
        };
        let title = title.filter(|id| *id != 0).ok_or_else(|| Fault::from(Failure::MissingPackageTitle))?;
        let version = if package == Package::Cia {
            Some(cia::cia_version(&buffer[..length]).ok_or_else(|| Fault::from(Failure::InvalidCiaHeader))?)
        } else {
            None
        };
        // The whole list of contents, which tells their room.
        if let Some(at) = header.map(|header| header.content_offset())
            && at <= MAX_HEAD_BYTES as u64
        {
            read_until(reader, &mut buffer, &mut length, at as usize)?;
        }
        let seed = header.filter(|_| !title_id::is_dsiware(title)).map(|header| {
            let mut watch = cia::SeedWatch::of(&header);
            watch.feed(&buffer[..length]);
            watch
        });
        Ok(Self {
            buffer,
            length,
            package,
            title,
            version,
            total,
            release: None,
            seed,
            needs: 0,
            takes: Takes::Nothing,
            is_short: false,
        })
    }
    /// Whether the read prefix already showed the seed flag.
    pub fn needs_seed(&self) -> bool {
        self.seed.as_ref().is_some_and(cia::SeedWatch::needs_seed)
    }
    pub fn identity(&self) -> Identity {
        Identity { title: self.title, version: self.version }
    }
    pub fn media(&self) -> Media {
        title_id::media_for(self.title)
    }
    /// Whether it replaces the running app.
    pub fn is_own(&self, system: &dyn Titles) -> bool {
        system.own_title().is_some_and(|(id, _)| id == self.title)
    }
    /// The version it brings, when it replaces the running app.
    pub fn update_target(&self, system: &dyn Titles) -> Option<u16> {
        self.version.filter(|_| self.is_own(system))
    }
    /// The installed version, and the one it brings.
    pub fn versions(&self, system: &dyn Titles) -> Versions {
        let from = system.installed_version(self.title, self.media()).map(Version::of_title);
        Versions { from, to: self.version.map(Version::of_title), ..Versions::default() }
    }
    /// Lets a package of this app from the network in.
    #[optimize(size)]
    pub fn vouch(&mut self, system: &dyn Titles, presented: Option<Release>) -> Result<()> {
        // Its update title would run in its place.
        if !self.identity().is_ours(system) {
            return Ok(());
        }
        let release = presented.ok_or_else(|| Fault::from(Failure::UnsignedRelease))?;
        if self.version.map(Version::of_title) != Some(release.version) {
            return Err(Fault::from(Failure::ReleaseMismatch));
        }
        refuse_old(self.version)?;
        self.release = Some(release);
        Ok(())
    }
    /// Refuses what cannot install, even with an empty undo space.
    pub fn validate(&mut self, system: &dyn System, fs: &dyn Fs, state: &State, size: Option<u64>) -> Result<()> {
        self.takes = Takes::Now;
        self.validate_beside(system, fs, state, size, 0)
    }
    /// Like `validate`, in free room alone, less `coming` bytes.
    pub fn validate_free(
        &mut self,
        system: &dyn System,
        fs: &dyn Fs,
        state: &State,
        size: Option<u64>,
        coming: u64,
    ) -> Result<()> {
        self.takes = Takes::Nothing;
        self.validate_beside(system, fs, state, size, coming)
    }
    /// Counts the card bytes its files take, cluster by cluster.
    #[inline(never)]
    #[optimize(size)]
    fn weigh(&mut self, fs: &dyn Fs, size: Option<u64>) {
        let head = &self.buffer[..self.length];
        let Some(header) = cia::Header::parse(head).filter(|_| self.package == Package::Cia) else { return };
        let (cluster, start) = (Cluster::of(fs), header.content_offset());
        let mut sum = start;
        let listed = cia::each_content(head, &mut |size| sum = sum.saturating_add(cluster.file(size)));
        let brought = size.unwrap_or(self.total);
        self.is_short = listed.is_some_and(|listed| start.saturating_add(listed) > brought);
        if self.media() != Media::Sd {
            return;
        }
        let whole = cluster.file(self.total.max(size.unwrap_or(0)));
        self.needs = if listed.is_some() && !self.is_short {
            sum.max(whole)
        } else {
            // Each may leave most of a cluster empty.
            whole.saturating_add(cia::contents(head).saturating_mul(cluster.folder()))
        };
    }
    /// Refuses what this console never installs, or not now.
    #[optimize(size)]
    pub fn refuse(&self, system: &dyn System) -> Result<()> {
        let own = self.is_own(system);
        if own && !(system.replaces_itself() && self.package == Package::Cia) {
            return Err(Fault::from(Failure::RunningAppReplace));
        }
        // The system refuses the running app's own version again.
        if own && self.version.is_some() && system.installed_version(self.title, self.media()) == self.version {
            return Err(Fault::from(Failure::SameVersion));
        }
        // The system updates itself.
        if title_id::is_system(self.title) {
            return Err(Fault::from(Failure::SystemNotInstalled));
        }
        let info = system.info();
        if info.battery_critical().is_some() {
            return Err(Fault::from(Failure::BatteryCritical));
        }
        if title_id::is_new_3ds_only(self.title) && !info.is_new_3ds {
            return Err(Fault::from(Failure::NeedsNewConsole));
        }
        Ok(())
    }
    /// Refuses what cannot install once `coming` more bytes came.
    #[optimize(size)]
    fn validate_beside(
        &mut self,
        system: &dyn System,
        fs: &dyn Fs,
        state: &State,
        size: Option<u64>,
        coming: u64,
    ) -> Result<()> {
        self.refuse(system)?;
        self.weigh(fs, size);
        let need = size.unwrap_or(self.total);
        let all = self.needs.saturating_add(coming);
        match self.media() {
            Media::Sd if self.takes == Takes::Nothing && all > undo::spare(fs, state)? => {
                Err(Fault::from(Failure::SdFull))
            }
            Media::Sd if self.takes != Takes::Nothing && !undo::has_room(fs, state, all)? => {
                Err(Fault::from(Failure::SdFull))
            }
            Media::Nand => {
                let room = if title_id::is_dsiware(self.title) { system.twl_space() } else { system.info().nand };
                if room.is_some_and(|space| need > space.free) {
                    return Err(Fault::from(Failure::NandFull));
                }
                Ok(())
            }
            Media::Sd | Media::GameCard => Ok(()),
        }
    }
}
/// Refuses a version no newer than the running app's.
fn refuse_old(version: Option<u16>) -> Result<()> {
    let is_newer = version.map(Version::of_title) > Version::parse(VERSION);
    if is_newer { Ok(()) } else { Err(Fault::from(Failure::ReleaseNotNewer)) }
}

/// A package's bytes, hashed as they pass, against its release.
pub(super) struct Check {
    release: Release,
    /// The version in the package's own head.
    version: Option<u16>,
    sha: Sha256,
}

impl Check {
    /// The check `prefix` needs, its head already hashed.
    pub fn of(prefix: &Prefix) -> Option<Check> {
        let release = prefix.release.clone()?;
        let sha = Sha256::new_with_prefix(&prefix.buffer[..prefix.length]);
        Some(Check { release, version: prefix.version, sha })
    }

    /// Refuses a package other than the signed, newer release.
    pub fn verify(self) -> Result<()> {
        // The queue reads a package again before it installs.
        refuse_old(self.version)?;
        if self.release.is_package(&self.sha.finalize()) { Ok(()) } else { Err(Fault::from(Failure::ReleaseMismatch)) }
    }
}

/// A source that hashes bytes and watches for seeds.
pub(super) struct Checked<'a> {
    source: &'a mut dyn Source,
    check: Option<&'a mut Check>,
    seed: Option<&'a mut cia::SeedWatch>,
    transfer: Option<&'a Transfer>,
}

impl<'a> Checked<'a> {
    pub fn new(
        source: &'a mut dyn Source,
        check: Option<&'a mut Check>,
        seed: Option<&'a mut cia::SeedWatch>,
        transfer: Option<&'a Transfer>,
    ) -> Checked<'a> {
        Checked { source, check, seed, transfer }
    }

    fn observe(&mut self, read: &[u8]) {
        if let Some(check) = self.check.as_mut() {
            check.sha.update(read);
        }
        if let Some(seed) = self.seed.as_mut()
            && !seed.is_done()
            && seed.feed(read) == Some(true)
            && let Some(transfer) = self.transfer
        {
            transfer.set_needs_seed(true);
        }
    }
}

impl Read for Checked<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let n = self.source.read(buffer)?;
        self.observe(&buffer[..n]);
        Ok(n)
    }
}

impl Source for Checked<'_> {
    fn read_now(&mut self, buffer: &mut [u8]) -> io::Result<Option<usize>> {
        let n = self.source.read_now(buffer)?;
        if let Some(n) = n {
            self.observe(&buffer[..n]);
        }
        Ok(n)
    }
}

fn read_until(reader: &mut dyn Read, buffer: &mut [u8], length: &mut usize, needs: usize) -> io::Result<()> {
    while *length < needs {
        let n = reader.read(&mut buffer[*length..needs])?;
        if n == 0 {
            break;
        }
        *length += n;
    }
    Ok(())
}
pub(super) fn package(name: &str) -> Result<Package> {
    file_type::of(name).and_then(FileType::package).ok_or_else(|| Fault::from(Failure::UnsupportedPackage))
}
pub(super) fn is_homebrew(name: &str) -> bool {
    file_type::destination(name) == Some(Destination::Homebrew)
}
/// Where a file kept for its launcher goes.
pub(super) fn placed_target(fs: &dyn Fs, name: &str) -> Result<String> {
    let target = place_of(fs, name)?;
    if ds::Folder::by_name(name).is_some() {
        card::ensure_dirs(fs, paths::parent(&target))?;
    }
    Ok(target)
}
/// The path an uploaded file goes to; makes no folder.
pub(super) fn place_of(fs: &dyn Fs, name: &str) -> Result<String> {
    let Some(folder) = ds::Folder::by_name(name) else { return homebrew_target(fs, name) };
    let folder = folder.path(&Places::read(fs));
    let target = paths::join(&folder, name);
    // A file already there stays as it is.
    if card::metadata(fs, &target)?.is_some() {
        return Err(Fault::from(Failure::Exists));
    }
    Ok(target)
}
/// Moves a stored game file where its header says.
pub(super) fn settle(fs: &dyn Fs, stored: &str) -> Result<String> {
    let moving = ds::target_of(fs, stored)?.filter(|folder| !ds::holds(folder, paths::parent(stored)));
    let Some(folder) = moving else { return Ok(stored.to_string()) };
    let target = paths::join(&folder, paths::name(stored));
    if card::metadata(fs, &target)?.is_some() {
        card::discard(fs, stored);
        return Err(Fault::from(Failure::Exists));
    }
    card::ensure_dirs(fs, &folder)?;
    fs.rename(stored, &target)?;
    Ok(target)
}
/// Where an installed `.3dsx` is stored.
pub(super) fn homebrew_target(fs: &dyn Fs, name: &str) -> Result<String> {
    let stem = paths::stem(name);
    if stem.is_empty() {
        return Err(Fault::from(Failure::MissingFileStem));
    }
    let home = dirs::HOMEBREW;
    let nested = format!("{home}/{stem}/{stem}.3dsx");
    // A stem of dots would name a folder above.
    let found = if paths::is_valid_name(stem) { card::metadata(fs, &nested) } else { Ok(None) };
    let found = match found {
        // A path too long to exist holds no program.
        Err(error) if error.kind() == io::ErrorKind::InvalidFilename => None,
        found => found?,
    };
    let is_nested = found.is_some_and(|entry| !entry.is_folder);
    Ok(if is_nested { nested } else { format!("{home}/{stem}.3dsx") })
}

/// A smallest package, for the tests here and above.
#[cfg(test)]
pub(crate) fn cia(title: u64) -> Vec<u8> {
    let mut bytes = vec![0; 0x2300];
    bytes[..4].copy_from_slice(&0x2020u32.to_le_bytes());
    bytes[0x2040..0x2044].copy_from_slice(&0x10004u32.to_be_bytes());
    bytes[0x21CC..0x21D4].copy_from_slice(&title.to_be_bytes());
    bytes[0x221C..0x221E].copy_from_slice(&0x0410u16.to_be_bytes());
    bytes
}

/// `package` at the highest title version there is.
#[cfg(test)]
pub(crate) fn newest(mut package: Vec<u8>) -> Vec<u8> {
    package[0x221C..0x221E].copy_from_slice(&u16::MAX.to_be_bytes());
    package
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_headers_without_overflow() {
        let bytes = cia(0x0004000000000100);
        let prefix = Prefix::read(&mut bytes.as_slice(), "test.CIA").unwrap();
        assert_eq!(prefix.identity(), Identity { title: 0x0004000000000100, version: Some(0x0410) });
        let mut bytes = bytes;
        bytes[0x18..0x20].copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(Prefix::read(&mut bytes.as_slice(), "test.cia").err().map(|fault| fault.status()), Some(415));
        bytes[0x18..0x20].fill(0);
        bytes[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Prefix::read(&mut bytes.as_slice(), "test.cia").err().map(|fault| fault.status()), Some(415));
        assert!(Prefix::read(&mut b"garbage".as_slice(), "test.tik").is_err());
    }

    #[cfg(not(target_os = "horizon"))]
    #[test]
    fn vouch_requires_release_for_own_package_only() {
        use crate::bytes::hex;
        use crate::host::HostSystem;
        use crate::signature::tests::{stand_in_key, stand_in_signature};
        const OWN: u64 = 0x0004_0000_0009_9B00;
        const OTHER: u64 = 0x0004_0000_0009_9C00;
        let mut system = HostSystem::default();
        system.own = Some((OWN, Media::Sd));
        let other_bytes = cia(OTHER);
        let mut other = Prefix::read(&mut other_bytes.as_slice(), "other.cia").unwrap();
        assert!(other.vouch(&system, None).is_ok());
        assert_eq!(other.release, None);
        let own_bytes = newest(cia(OWN));
        let mut own = Prefix::read(&mut own_bytes.as_slice(), "own.cia").unwrap();
        assert_eq!(own.vouch(&system, None).err().map(|fault| fault.failure), Some(Failure::UnsignedRelease));
        assert_eq!(own.release, None);
        for high in [title_id::UPDATE, title_id::DLC] {
            let bytes = cia(title_id::with_high(OWN, high));
            let mut part = Prefix::read(&mut bytes.as_slice(), "part.cia").unwrap();
            assert_eq!(part.vouch(&system, None).err().map(|fault| fault.failure), Some(Failure::UnsignedRelease));
        }
        let line = format!("{}\t{}", Version::of_title(u16::MAX), hex(&Sha256::digest(&own_bytes)));
        let sig = stand_in_signature(format!("{line}\n").as_bytes());
        let release = Release::vouched(&stand_in_key(), &line, &sig).unwrap();
        assert!(own.vouch(&system, Some(release.clone())).is_ok());
        assert_eq!(own.release, Some(release));
    }
}
