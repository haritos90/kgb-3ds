//! The game card slot, polled and read off-thread.

use std::io;
use std::sync::Arc;

use ctru_sys::{CARD_CTR, CARD_TWL, FS_CardType, FSUSER_CardSlotIsInserted, FSUSER_GetCardType};
use server::lock::LockExt;
use server::platform::{Fs, Media};
use server::storage::{GameCard, GameCardSlot, RomFs};

use super::Plat;
use super::am::{self, Names};
use super::content::open_romfs;
use super::fs::Archive;
use crate::platform::{CardRead, Inserted, Slot};

/// Whether a card is in; none when unknown.
pub(super) fn inserted() -> Option<bool> {
    let mut inserted = false;
    // SAFETY: the pointer is to a live local.
    (unsafe { FSUSER_CardSlotIsInserted(&raw mut inserted) } >= 0).then_some(inserted)
}

/// The inserted card's type, when the system tells.
pub(super) fn kind() -> Option<FS_CardType> {
    let mut kind: FS_CardType = CARD_CTR;
    // SAFETY: the pointer is to a live local.
    (unsafe { FSUSER_GetCardType(&raw mut kind) } >= 0).then_some(kind)
}

/// The slot now; empty while the system cannot tell.
pub fn slot() -> Slot {
    if !inserted().unwrap_or(false) {
        return Slot::Empty;
    }
    match kind() {
        None => Slot::Empty,
        Some(CARD_TWL) => Slot::Twl,
        Some(_) => Slot::Ctr,
    }
}

/// A 3DS card: title, icon file, save data, RomFS.
fn read_ctr(names: &Names) -> io::Result<CardRead> {
    let mut title = am::card_title()?;
    let (id, media) = (title.id, am::mediatype(Media::GameCard));
    let save = Archive::open_save(id, media).ok().map(|save| Arc::new(save) as Arc<dyn Fs>);
    let romfs = open_romfs(id, media).ok().map(|file| Arc::new(RomFs::new(file)));
    let meta = names.meta(id, Media::GameCard).map(Arc::new);
    if let Some(meta) = &meta {
        title.name.clone_from(&meta.name);
        title.named = Some(Arc::new(meta.named()));
    }
    let files: Arc<dyn Fs> = Arc::new(GameCard::new(save, romfs.clone().map(|romfs| romfs as Arc<dyn Fs>)));
    let inserted = Inserted { slot: Slot::Ctr, title: Some(title), meta };
    Ok(CardRead { inserted, files: Some(files) })
}

/// A DS card: its banner alone.
fn read_twl(names: &Names) -> io::Result<CardRead> {
    let meta = names.ds_card().ok_or(io::ErrorKind::NotFound)?;
    let inserted = Inserted { slot: Slot::Twl, title: None, meta: Some(Arc::new(meta)) };
    Ok(CardRead { inserted, files: None })
}

impl Plat {
    /// The card in the slot, once read.
    pub fn game_card(&self) -> Option<Arc<Inserted>> {
        self.card.game_card()
    }

    /// Moves whenever the card shown may differ.
    pub fn card_stamp(&self) -> u32 {
        self.card.stamp()
    }

    /// Where the storages find the card's files.
    pub fn game_card_files(&self) -> GameCardSlot {
        self.card.files()
    }

    /// Once a second: polls the slot and reads new cards.
    pub fn watch_card(self: &Arc<Self>) {
        let plat = self.clone();
        self.card.watch(self.as_ref(), move |card| {
            card.poll(
                slot,
                |kind| if kind == Slot::Twl { read_twl(&plat.names) } else { read_ctr(&plat.names) },
                |title| {
                    plat.titles.set_card(title);
                    plat.wake();
                },
                |note| plat.notes.locked().push(note),
            );
        });
    }
}
