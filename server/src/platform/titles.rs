//! The titles installed on the console.

use std::io;
use std::sync::Arc;

use super::{FileRead, Fs};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Media {
    Sd,
    Nand,
    /// The cartridge in the slot.
    GameCard,
}

impl Media {
    pub const ALL: [Media; 3] = [Media::Sd, Media::Nand, Media::GameCard];

    pub fn as_str(self) -> &'static str {
        match self {
            Media::Sd => "sd",
            Media::Nand => "nand",
            Media::GameCard => "gamecard",
        }
    }

    pub fn parse(text: &str) -> Option<Media> {
        match text {
            "sd" => Some(Media::Sd),
            "nand" => Some(Media::Nand),
            "gamecard" => Some(Media::GameCard),
            _ => None,
        }
    }
}

/// A DLC's items: how many are installed, of how many.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Items {
    pub installed: u32,
    /// None when the title manager would not tell.
    pub total: Option<u32>,
}

/// How far a title's own files have been read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// What the title manager lists: ID, version, size.
    Listed,
    /// Its icon file's names and icon too.
    Named,
    /// Its product code, items and install date too.
    #[default]
    Detailed,
}

/// What a title's icon file tells the list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    /// The long name, where it differs from `name`.
    pub full_name: Option<String>,
    pub publisher: String,
    /// 24 by 24; empty without an icon.
    pub small: Arc<[u16]>,
    /// Bits of the regions it is locked to.
    pub region: u32,
}

impl Named {
    pub fn has_icon(&self) -> bool {
        !self.small.is_empty()
    }
}

/// How a forwarder or icon runs its RetroArch core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreMode {
    /// The title carries its own copy of the core.
    Own,
    /// The title jumps to a shared core title.
    Shared,
}

/// Core metadata read from a title's `kgb-core.txt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreInfo {
    /// Its key, such as `gambatte`.
    pub key: String,
    /// Its build revision, when stated.
    pub version: Option<u16>,
    pub mode: CoreMode,
}

/// What runs a forwarder's or icon's game.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Runner {
    /// A forwarder naming its game file on the card.
    #[default]
    Card,
    /// A RetroArch core title naming its core in `kgb-core.txt`.
    Core(CoreInfo),
    /// A Red Viper title with a ROM in RomFS.
    RedViper,
}

/// What a forwarder's or icon's own files tell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Probed {
    /// Card path such as `/roms/nds/Game.nds`; empty when bundled.
    pub path: String,
    pub runner: Runner,
}

impl Probed {
    /// A forwarder naming `path` on the SD card.
    pub fn card(path: String) -> Probed {
        Probed { path, runner: Runner::Card }
    }
}

/// What a forwarder's or icon's HOME Menu title starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Starts {
    /// Card path such as `/roms/nds/Game.nds`; empty when bundled.
    pub path: String,
    /// Whether the card file is there; none until looked for.
    pub is_there: Option<bool>,
    /// Such as `AMCE`, from its header; empty unless read.
    pub code: String,
    pub runner: Runner,
}

impl Starts {
    /// A probed target before the SD card is looked at.
    pub fn probed(probed: Probed) -> Starts {
        Starts { path: probed.path, is_there: None, code: String::new(), runner: probed.runner }
    }

    /// Its game file on the SD card; none when bundled.
    pub fn card_path(&self) -> Option<&str> {
        (!self.path.is_empty()).then_some(self.path.as_str())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Title {
    pub id: u64,
    pub media: Option<Media>,
    pub version: u16,
    pub size: u64,
    pub product: String,
    pub name: String,
    /// A DLC's items, when the title manager told them.
    pub items: Option<Items>,
    /// Seconds since 1970 when installed, once read.
    pub installed: Option<u64>,
    /// Its icon file's names and icon, once read.
    pub named: Option<Arc<Named>>,
    /// The game it starts, when it is a forwarder.
    pub starts: Option<Arc<Starts>>,
    /// Whether HOME Menu shows it; none when unknown.
    pub on_home: Option<bool>,
    pub stage: Stage,
}

impl Title {
    /// Whether its product code, items or date are still unread.
    pub fn is_reading(&self) -> bool {
        self.stage < Stage::Detailed
    }
}

/// Who signed a ticket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issuer {
    /// The shop.
    Retail,
    Other,
}

/// What only the exported ticket tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawTicket {
    pub issuer: Issuer,
    pub id: u64,
    /// The console it is tied to; 0 for any.
    pub console: u32,
    pub title: u64,
    pub version: u16,
    /// The shop account that bought it; 0 for none.
    pub account: u32,
}

/// Whether a ticket is tied to this console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tie {
    /// Its console ID is 0: any console may use it.
    Unrestricted,
    Matches,
    NoMatch,
    /// The ticket's or this console's ID is unknown.
    Unknown,
}

/// A DLC's items its tickets own, of all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnedItems {
    pub owned: u32,
    pub total: u32,
}

/// What a ticket unlocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Covers {
    /// All of a base or an update.
    All,
    Items(OwnedItems),
    /// Untold by the title manager.
    Unknown,
}

/// One installed ticket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub title: u64,
    pub id: u64,
    /// The title version it was issued for.
    pub version: u16,
    /// Bytes.
    pub size: u32,
    /// Launches it allows, when limited.
    pub launch_limit: Option<u8>,
    pub covers: Covers,
    /// None when the console refuses its export.
    pub raw: Option<RawTicket>,
    pub console: Tie,
    /// `raw` came from the ticket database, not an export.
    pub is_stored: bool,
}

/// One ticket's own bytes, as the ticket database holds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TicketCopy {
    pub bytes: Vec<u8>,
    /// The length the database lists for it, if any.
    pub listed: Option<u64>,
}

/// What one history entry records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayKind {
    Launch,
    Exit,
    /// Back to the title from the HOME Menu.
    Return,
    /// From the title to the HOME Menu.
    Leave,
    LidClosed,
    LidOpened,
    Shutdown,
    /// The clock was set.
    ClockSet,
    /// Applets, and unknown numbers.
    Other,
}

/// One entry of the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayEvent {
    pub title: u64,
    pub kind: PlayKind,
    /// Minutes since 2000-01-01 by the console's clock.
    pub minutes: u32,
}

/// One title's save data while open; closed on drop.
pub trait SaveArchive: Fs {
    /// Makes the writes last; uncommitted ones may be lost.
    fn commit(&self) -> io::Result<()>;
}

/// Layout parameters read before reformatting a 3DS save.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SaveFormat {
    pub directories: u32,
    pub files: u32,
    pub is_duplicate: bool,
}

/// Bytes at a save container's start that every save changes.
pub const SAVE_HEADER_BYTES: usize = 512;

/// A file of a title's ExeFS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExefsPart {
    Code,
    Icon,
    Banner,
    Logo,
}

impl ExefsPart {
    pub const ALL: [ExefsPart; 4] = [ExefsPart::Code, ExefsPart::Icon, ExefsPart::Banner, ExefsPart::Logo];
    /// The longest name the ExeFS keeps.
    const NAME_BYTES: usize = 8;

    /// Its name in the ExeFS.
    pub fn name(self) -> &'static str {
        match self {
            ExefsPart::Code => ".code",
            ExefsPart::Icon => "icon",
            ExefsPart::Banner => "banner",
            ExefsPart::Logo => "logo",
        }
    }

    /// Its name as a content path spells it, zeros after.
    pub fn path_name(self) -> [u8; ExefsPart::NAME_BYTES] {
        let mut bytes = [0; ExefsPart::NAME_BYTES];
        bytes[..self.name().len()].copy_from_slice(self.name().as_bytes());
        bytes
    }
}

pub trait Titles: Send + Sync {
    /// Title id and media of the running app, when installed.
    fn own_title(&self) -> Option<(u64, Media)>;
    /// The card path of the `.3dsx` the app runs as.
    fn own_program(&self) -> Option<String> {
        None
    }
    fn titles(&self, names: bool) -> io::Result<Vec<Title>>;
    /// Lends the installed titles, named.
    fn with_titles(&self, read: &mut dyn FnMut(&[Title])) -> io::Result<()> {
        read(&self.titles(true)?);
        Ok(())
    }
    /// None also when it could not be read.
    fn installed_version(&self, title: u64, media: Media) -> Option<u16> {
        self.read_version(title, media).ok()?
    }
    /// The installed version; none only when it is not there.
    fn read_version(&self, title: u64, media: Media) -> io::Result<Option<u16>> {
        let mut version = None;
        let is_it = |found: &&Title| found.id == title && found.media == Some(media);
        self.with_titles(&mut |all| version = all.iter().find(is_it).map(|found| found.version))?;
        Ok(version)
    }
    /// Lends the titles listed now, never listing; false if unlisted.
    fn listed(&self, _read: &mut dyn FnMut(&[Title])) -> bool {
        false
    }
    /// As `listed`, for what the SD card's titles tell alone.
    fn listed_on_sd(&self, read: &mut dyn FnMut(&[Title])) -> bool {
        self.listed(read)
    }
    /// Drops a cached title list.
    fn forget_titles(&self) {}
    /// Titles whose files are still to be read.
    fn reading_titles(&self) -> usize {
        0
    }
    /// Whether title `id` on `media` waits to be read.
    fn is_reading_title(&self, _id: u64, _media: Media) -> bool {
        false
    }
    /// Removes the title and leaves its ticket.
    fn delete_title(&self, id: u64, media: Media) -> io::Result<()>;
    /// The tickets of `titles`, where the console tells.
    fn tickets(&self, _titles: &[u64]) -> Vec<Ticket> {
        Vec::new()
    }
    /// Every title the console holds a ticket for, once each.
    fn ticket_titles(&self) -> io::Result<Vec<u64>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Ticket `id` of `title` as the ticket database stores it.
    fn ticket_copy(&self, _title: u64, _id: u64) -> io::Result<TicketCopy> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// The IDs of `title`'s tickets, read now.
    fn ticket_ids(&self, _title: u64) -> io::Result<Vec<u64>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Titles whose installs began and did not finish.
    fn pending_title_ids(&self) -> io::Result<Vec<u64>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Such titles on `media` alone.
    fn pending_on(&self, _media: Media) -> io::Result<Vec<u64>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Ticket `id` of `title` as the title manager exports it.
    fn ticket_export(&self, _title: u64, _id: u64) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Deletes ticket `id` of `title`, its other tickets staying.
    fn delete_ticket(&self, _title: u64, _id: u64) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Installs a whole ticket beside its title's others.
    fn install_ticket(&self, _ticket: &[u8]) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Hands over the play history, oldest first; slow.
    fn play_history(&self, _each: &mut dyn FnMut(PlayEvent)) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// The save data of game `title` on `media`, opened now.
    fn open_save(&self, _title: u64, _media: Media) -> io::Result<Box<dyn SaveArchive>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Layout parameters of `title`'s formatted save archive.
    fn save_format(&self, _title: u64, _media: Media) -> io::Result<SaveFormat> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Formats `title`'s save archive on `media` using `format`.
    fn format_save(&self, _title: u64, _media: Media, _format: SaveFormat) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Opens TWL NAND directly for DSiWare save preservation.
    fn open_twl_nand(&self) -> io::Result<Arc<dyn Fs>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// The first `SAVE_HEADER_BYTES` of game `title`'s raw save container.
    fn save_header(&self, _title: u64, _media: Media) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// File `part` of title `title`'s ExeFS, opened now.
    fn open_exefs(&self, _title: u64, _media: Media, _part: ExefsPart) -> io::Result<Box<dyn FileRead>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Deletes a game's secure value; whether it was set.
    fn delete_secure_value(&self, _title: u64) -> io::Result<bool> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_names_read_back() {
        for media in [Media::Sd, Media::Nand, Media::GameCard] {
            assert_eq!(Media::parse(media.as_str()), Some(media));
        }
        assert_eq!((Media::GameCard.as_str(), Media::parse("card")), ("gamecard", None));
    }

    #[test]
    fn exefs_names_fill_eight_bytes() {
        assert_eq!(ExefsPart::Code.path_name(), *b".code\0\0\0");
        assert_eq!(ExefsPart::Banner.path_name(), *b"banner\0\0");
        assert_eq!(ExefsPart::ALL.map(ExefsPart::name), [".code", "icon", "banner", "logo"]);
    }
}
