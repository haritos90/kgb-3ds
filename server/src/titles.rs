//! Installed titles grouped by game: game, update and DLC.

pub mod banner;
pub mod claimed;
pub mod contents;
pub mod description;
pub mod dsiware;
pub mod export;
pub mod forwarder;
pub mod found;
pub mod home_icons;
pub mod homebrew;
pub(crate) mod installed;
pub mod kept;
pub mod launcher;
pub mod listing;
pub mod mods;
pub mod play_time;
mod reader;
pub mod ready;
pub mod rows;
mod save;
pub mod started;
pub mod table;
pub mod taken;
pub mod ticket_db;
pub mod tickets;
pub mod title_type;
mod uninstall;
pub mod unused;

use std::collections::{HashMap, HashSet};

use self::ready::Readiness;
use crate::catalog::{self, Class, Known};
use crate::games::{Fact, Facts};
use crate::platform::{Media, Starts, Title};
use crate::title_id::{self, GAME, Kind, SYSTEM, Slot};
use crate::version::Version;

pub use self::installed::Dates;
pub use self::reader::{Run, read_all, scan};
pub use self::save::{extdata_bytes, root_in, save_bytes};
pub use self::uninstall::{Removal, uninstall};

/// A listed system app, else the game.
fn family_id(id: u64, listed: &HashSet<u64>) -> u64 {
    let base = |high: u32| title_id::with_high(id, high);
    match Kind::of(id) {
        Kind::Update | Kind::Dlc if listed.contains(&base(SYSTEM)) => base(SYSTEM),
        Kind::Update | Kind::Dlc => base(GAME),
        _ => id,
    }
}

/// How much of one part is installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Absent,
    Whole,
    /// Only some of its items are installed.
    Partial,
    /// Not installed, though it exists.
    Missing,
}

/// A part offered for removal, and whether it starts ticked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    pub slot: Slot,
    pub is_on: bool,
}

/// A game with its update and DLC, or one title.
#[derive(Clone, Debug, Default)]
pub struct Family {
    pub id: u64,
    pub name: String,
    /// The game, or the one title of another kind.
    pub base: Option<Title>,
    pub update: Option<Title>,
    pub dlc: Option<Title>,
    /// What exists besides what is installed.
    pub known: Known,
    /// The games table's row; none without one.
    pub table: Option<Fact>,
    pub class: Class,
    /// When a part was last installed, once read.
    pub installed: Option<u64>,
    /// The version its app's file tells; the title has none.
    pub file_version: Option<Version>,
    /// Whether it can start; none for all but DS-type apps.
    pub readiness: Option<Readiness>,
}

impl Family {
    pub fn part(&self, slot: Slot) -> Option<&Title> {
        match slot {
            Slot::Game => self.base.as_ref(),
            Slot::Update => self.update.as_ref(),
            Slot::Dlc => self.dlc.as_ref(),
        }
    }

    /// The installed parts: game, update, DLC.
    pub fn members(&self) -> impl Iterator<Item = &Title> {
        [&self.base, &self.update, &self.dlc].into_iter().flatten()
    }

    /// The base, else the first installed part.
    pub fn lead(&self) -> Option<&Title> {
        self.members().next()
    }

    pub fn kind(&self) -> Kind {
        Kind::of(self.id)
    }

    pub fn size(&self) -> u64 {
        self.members().map(|title| title.size).sum()
    }

    /// Game, update and DLC, installed or known to exist.
    pub fn parts(&self) -> [Part; 3] {
        let has_extras = self.update.is_some() || self.dlc.is_some();
        let game = match (&self.base, has_extras) {
            (Some(_), _) => Part::Whole,
            (None, true) => Part::Missing,
            (None, false) => Part::Absent,
        };
        let update = match (&self.update, self.known.update) {
            (Some(installed), Some(newest)) if installed.version < newest => Part::Partial,
            (Some(_), _) => Part::Whole,
            (None, Some(_)) => Part::Missing,
            (None, None) => Part::Absent,
        };
        let dlc = match (&self.dlc, self.known.dlc) {
            (None, Some(_)) => Part::Missing,
            (None, None) => Part::Absent,
            (Some(dlc), newest) => {
                let is_counted =
                    dlc.items.is_some_and(|items| items.total.is_some_and(|total| items.installed < total));
                let is_old = newest.is_some_and(|newest| dlc.version < newest);
                if is_counted || is_old { Part::Partial } else { Part::Whole }
            }
        };
        [game, update, dlc]
    }

    /// Whether its name is yet to come: unnamed, partly unread.
    pub fn is_naming(&self) -> bool {
        self.members().all(|title| title.name.is_empty()) && self.members().any(Title::is_reading)
    }

    /// The name its parts carry; none unread or without one.
    pub fn own_name(&self) -> Option<&str> {
        self.members().map(|title| title.name.as_str()).find(|name| !name.is_empty())
    }

    /// Named by its parts, else its product code or ID.
    fn named(&self) -> String {
        let name = self.own_name();
        let product = || self.lead().map(|title| title.product.as_str()).filter(|code| !code.is_empty());
        name.or_else(product)
            .map_or_else(|| format!("{:016X}", self.lead().map_or(self.id, |title| title.id)), String::from)
    }

    /// The game file it starts, as a forwarder.
    pub fn starts(&self) -> Option<&Starts> {
        self.base.as_ref().and_then(|game| game.starts.as_deref())
    }

    /// By the table; an update alone, a forwarder are games.
    fn classed(&self, facts: &Facts) -> Class {
        let product = self.lead().map_or("", |title| title.product.as_str());
        match title_type::class(facts, self.id, product) {
            Class::Homebrew if self.base.is_none() || self.starts().is_some() => Class::Game,
            class => class,
        }
    }

    /// Parts that may be removed; the game alone starts ticked.
    pub fn picks(&self, own: Option<u64>) -> Vec<Pick> {
        let allowed = |slot: &Slot| self.part(*slot).is_some_and(|title| is_removable(title, own));
        let slots: Vec<Slot> = Slot::ALL.into_iter().filter(allowed).collect();
        let has_game = slots.contains(&Slot::Game);
        slots.into_iter().map(|slot| Pick { slot, is_on: !has_game || slot == Slot::Game }).collect()
    }
}

/// System titles and the running app stay.
pub fn is_removable(title: &Title, own: Option<u64>) -> bool {
    let media = title.media.unwrap_or(Media::Sd);
    title_id::is_removable(title.id, media) && own != Some(title.id) && title_id::high(title.id) != SYSTEM
}

/// Groups `titles` by family, in the order first listed.
pub fn families(titles: Vec<Title>, facts: &Facts) -> Vec<Family> {
    let mut found: Vec<Family> = Vec::new();
    let mut at: HashMap<u64, usize> = HashMap::new();
    let systems: HashSet<u64> = titles.iter().map(|title| title.id).filter(|&id| catalog::is_system_app(id)).collect();
    for title in titles {
        let id = family_id(title.id, &systems);
        let i = *at.entry(id).or_insert_with(|| {
            let table = facts.of(id);
            let known = table.as_ref().map_or_default(|row| row.known);
            found.push(Family { id, known, table, ..Family::default() });
            found.len() - 1
        });
        let family = &mut found[i];
        let slot = match Slot::of(title.id) {
            Slot::Game => &mut family.base,
            Slot::Update => &mut family.update,
            Slot::Dlc => &mut family.dlc,
        };
        slot.get_or_insert(title);
    }
    found.iter_mut().for_each(|family| {
        family.name = family.named();
        family.class = family.classed(facts);
        family.installed = family.members().filter_map(|title| title.installed).max();
    });
    found
}

/// `families` by the test table's rows.
#[cfg(test)]
pub(crate) fn known_families(titles: Vec<Title>) -> Vec<Family> {
    let facts = crate::games::known(titles.iter().map(|title| title.id));
    families(titles, &facts)
}

#[cfg(test)]
mod tests;
