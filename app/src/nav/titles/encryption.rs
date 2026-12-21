//! The selected title's encryption, read in the background.

use server::ncch::Encryption;
use server::platform::Media;
use server::title_id;
use server::titles::Family;
use ui::Label;
use ui::model::CellValue;

use super::card::{dash, plain, said};
use super::panel::PENDING;
use crate::app::App;
use crate::nav::lane::Lane;

/// The lead title, unless DSiWare, which has no NCCH.
fn ncch_title(family: Option<&Family>) -> Option<(u64, Media)> {
    let lead = family?.lead()?;
    Some((lead.id, lead.media?)).filter(|(id, _)| !title_id::is_dsiware(*id))
}

/// One title's flags; none when unreadable.
struct Read {
    title: (u64, Media),
    encryption: Option<Encryption>,
}

#[derive(Default)]
pub struct Encryptions {
    lane: Lane<Read>,
    last: Option<Read>,
}

impl Encryptions {
    /// The titles may have changed.
    pub fn forget(&mut self) {
        self.last = None;
    }

    /// The cell of `family`'s lead title: pending until read.
    pub fn value(&self, family: &Family) -> CellValue {
        let Some(title) = ncch_title(Some(family)) else { return dash() };
        match self.last.as_ref().filter(|read| read.title == title) {
            Some(read) => read.encryption.map_or_else(dash, |encryption| said(label(encryption))),
            None => plain(PENDING),
        }
    }

    /// Takes a finished reading; starts one for the selected family.
    pub fn prepare(&mut self, app: &App, family: Option<&Family>) {
        if let Some(read) = self.lane.take() {
            self.last = Some(read);
        }
        let Some(title) = ncch_title(family) else { return };
        if self.last.as_ref().is_some_and(|read| read.title == title) || !self.lane.is_free() {
            return;
        }
        let plat = app.plat.clone();
        // Without a thread free, the next frame tries again.
        self.lane.start(app, move || {
            let head = plat.ncch_head(title.0, title.1);
            Read { title, encryption: head.ok().as_deref().and_then(Encryption::of) }
        });
    }
}

/// The card's words for `encryption`.
fn label(encryption: Encryption) -> Label {
    match encryption {
        Encryption::Decrypted => Label::EncryptionDecrypted,
        Encryption::Encrypted => Label::EncryptionEncrypted,
        Encryption::Seed => Label::EncryptionSeed,
    }
}

#[cfg(test)]
mod tests;
