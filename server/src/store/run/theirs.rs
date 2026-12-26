//! What a run asks before it changes files of others.

use std::collections::HashSet;

use super::{Work, answered, is_folder};
use crate::card::metadata;
use crate::failure::{Failure, Fault, Result};
use crate::homebrew::standing::lists;
use crate::install::errand::Turn;
use crate::paths;
use crate::platform::{Media, Title};
use crate::state::Versions;
use crate::store::consent::picked_in;
use crate::store::follow::{Ask, Changed, Held, Replaced, Theirs};
use crate::store::note::folded;
use crate::store::script::Step;
use crate::title_id;
use crate::titles::claimed;
use crate::titles::installed::Dates;
use crate::undo::{Allowance, Item, Kind};

/// What becomes of a file that a step changes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Goes {
    /// It is deleted or written over.
    Away,
    /// It is only moved, or a later step tells.
    Elsewhere,
}

/// Files found, by the path their app gave them, folded.
type Found = Vec<(String, Held)>;

/// The title's name as the console lists it now.
#[optimize(size)]
fn name(turn: &Turn<'_>, title: u64) -> Option<String> {
    let mut name = None;
    turn.system().listed(&mut |titles| {
        // A game card names its title too.
        let mut listed = titles.iter().filter(|listed| listed.id == title).map(|listed| &listed.name);
        name = listed.find(|name| !name.is_empty()).cloned();
    });
    name
}

/// When the installed `title` was put there, if it tells.
fn dated(turn: &Turn<'_>, title: u64) -> Option<u64> {
    let media = if title_id::is_dsiware(title) { Media::Nand } else { Media::Sd };
    Dates::new(turn.fs()).of(&Title { id: title, media: Some(media), ..Title::default() })
}

/// Whether the game card that is in holds `title`.
fn is_on_game_card(turn: &Turn<'_>, title: u64) -> bool {
    let mut is_there = false;
    turn.system().listed(&mut |titles| {
        is_there = titles.iter().any(|listed| listed.id == title && listed.media == Some(Media::GameCard));
    });
    is_there
}

/// The game that `title` updates or adds to.
fn game_of(title: u64) -> Option<u64> {
    matches!(title_id::Kind::of(title), title_id::Kind::Update | title_id::Kind::Dlc)
        .then(|| title_id::with_high(title, title_id::GAME))
}

impl Work<'_, '_> {
    /// Whether the sheet named `path` or a folder around it.
    fn is_named(&self, path: &str) -> bool {
        self.order.named.iter().any(|named| paths::is_same(named, path) || paths::is_inside(named, path))
    }

    /// Drops files told of; never a store's or moved ones.
    pub(super) fn drop_agreed(&self, found: &mut Found) {
        if self.order.origin.is_signed() {
            let is_told = |from: &str, path: &str| folded(path) == from && self.order.agreed.covers(from);
            found.retain(|(from, held)| held.holder.is_some() || !is_told(from, &held.path));
        }
    }

    /// Whether the sheet told that the file, once `before`, goes.
    fn is_told_gone(&self, before: &str, is_moved: bool) -> bool {
        // Of an unmoved folder only its name was told.
        let is_told = |gone: &String| paths::is_same(gone, before) || (is_moved && paths::is_inside(gone, before));
        self.order.gone.iter().any(is_told)
    }

    /// The file at `path`, if the run must ask.
    #[optimize(size)]
    fn stranger(&self, path: &str, goes: Goes) -> Option<Held> {
        if paths::is_junk(path) || self.placed.lists(path) {
            return None;
        }
        let before = self.placed.came_from(path);
        if self.consent.may_change(&folded(&before)) {
            return None;
        }
        // What is gone or unreadable is not lost.
        let found = self.turn.fs().stat(path).ok().filter(|found| !found.is_folder)?;
        let holder = self.owned.holder(self.turn.fs(), path, &self.placed);
        let is_moved = self.placed.nearest(path).is_some();
        // A yes to a move allows nothing else.
        let is_named = || match goes {
            // Told to go with a folder that then stayed.
            Goes::Away if is_moved && self.consent.is_kept(path) => false,
            Goes::Away => self.is_told_gone(&before, is_moved),
            Goes::Elsewhere => self.is_named(&before),
        };
        let is_told = match &holder {
            // An added store always asks before it changes another's.
            Some(_) => self.order.origin.is_signed() && is_named(),
            None => self.owned.knows(&before, &found) || is_named(),
        };
        (!is_told).then(|| Held { path: path.into(), holder, is_lost: false })
    }

    /// Files among `paths` that are not the app's.
    pub(super) fn theirs<'p>(&self, paths: impl Iterator<Item = &'p str>, goes: Goes) -> Found {
        let held = paths.filter_map(|path| Some((folded(&self.placed.came_from(path)), self.stranger(path, goes)?)));
        held.collect()
    }

    /// The same at `path` or inside it.
    #[optimize(size)]
    pub(super) fn theirs_in(&self, path: &str, goes: Goes) -> Result<Found> {
        let fs = self.turn.fs();
        if !is_folder(fs, path)? {
            return Ok(self.theirs(std::iter::once(path), goes));
        }
        if self.order.origin.is_signed() && self.is_named(path) {
            return Ok(Found::new());
        }
        let is_theirs = |path: &str| self.stranger(path, goes).is_some();
        let inside = picked_in(fs, &self.transfer, path, &[path], is_theirs)?;
        Ok(self.theirs(inside.iter().map(String::as_str), goes))
    }

    /// Files that go for good; whether undo returns every one.
    #[optimize(size)]
    fn lost(&self, at: usize, found: &Found) -> Result<(HashSet<String>, bool)> {
        let (fs, state) = (self.turn.fs(), self.turn.state());
        let mut room = Allowance::now(fs, state).unwrap_or_default();
        let plan = &self.order.plan;
        // Past the last step, kept files land.
        let is_taken = |path: &&String| at >= plan.steps.len() || plan.may_take(at, path);
        let paths = found.iter().map(|(_, held)| &held.path);
        let (taken, moved): (Vec<&String>, Vec<&String>) = paths.partition(is_taken);
        let mut lost = HashSet::new();
        for path in taken {
            let size = metadata(fs, path)?.map_or(0, |found| found.size);
            if !room.takes(&Item::stored(Kind::Replaced, path, false, size)) {
                lost.insert(folded(path));
            }
        }
        // A move alone loses no file, with undo or without.
        let is_moved_back = moved.first().is_none_or(|path| room.takes(&Item::moved(path, path, false)));
        let has_undo = lost.is_empty() && is_moved_back;
        Ok((lost, has_undo))
    }

    /// Whether no step from `at` on moves or deletes `path`.
    fn stays_in_place(&self, at: usize, path: &str) -> bool {
        let holds = |folder: &str| paths::is_same(folder, path) || paths::is_inside(folder, path);
        !self.order.plan.steps.iter().skip(at).any(|step| match step {
            Step::Delete { path: gone } => paths::is_same(gone, path),
            Step::Move { from: folder, .. } | Step::RemoveFolder { path: folder } => holds(folder),
            _ => false,
        })
    }

    /// Asks about `found` and what later steps name.
    #[optimize(size)]
    pub(super) fn spare(&mut self, at: usize, mut found: Found) -> Result<()> {
        if found.is_empty() {
            return Ok(());
        }
        for path in self.order.plan.named_from(at + 1) {
            // A signed script's folders have questions of their own.
            if self.order.origin.is_signed() {
                found.extend(self.theirs(std::iter::once(path), Goes::Elsewhere));
            } else if !self.consent.is_refused(path) {
                found.extend(self.theirs_in(path, Goes::Elsewhere)?);
            }
        }
        // Two steps may name one file.
        found.sort_unstable_by(|(one, _), (other, _)| one.cmp(other));
        found.dedup_by(|(one, _), (other, _)| one == other);
        let (lost, has_undo) = self.lost(at, &found)?;
        found.iter_mut().for_each(|(_, held)| held.is_lost = lost.contains(&folded(&held.path)));
        let is_replaced = found.iter().all(|(_, held)| self.stays_in_place(at, &held.path));
        let (keys, files): (Vec<String>, Vec<Held>) = found.into_iter().unzip();
        if !self.ask(Ask::Theirs(Theirs::new(files, has_undo, is_replaced)))? {
            return Err(Fault::cancelled());
        }
        self.consent.allow(keys);
        self.consent.allow_loss(lost);
        Ok(())
    }

    /// Installs the package at `source` once it may land.
    #[optimize(size)]
    pub(super) fn install_from(&mut self, source: &str, package: &str) -> Result<u64> {
        let Work { follow, turn, transfer, order, placed, owned, journal, .. } = self;
        let mut agree = |turn: &Turn<'_>, title: u64, versions: Versions| {
            let is_placed = |title| placed.titles().contains(&title);
            let is_noted = owned.has_title(title);
            let is_listed = is_noted || lists(&order.ids, title);
            let is_own = || {
                let (name, on) = (name(turn, title), dated(turn, title));
                let may_be = |name: &String| claimed::may_be(name, &order.app, &order.called);
                // Apps may share an ID: the sheet told whose.
                let is_known = order.titles.contains(&title) && name.as_ref().is_some_and(may_be);
                is_known || (owned.installed(title, on) && (on.is_some() || name.as_ref().is_none_or(may_be)))
            };
            let is_older = versions.from.is_some_and(|from| versions.to.is_some_and(|to| to < from));
            let holder = owned.title_holder(title).filter(|_| !is_placed(title));
            let replaced = versions.from.filter(|_| (is_older && !order.is_step_back) || !is_own());
            // Its code or data joins the game, installed or not.
            let is_strange = |game: &u64| {
                // The app's own copy is not the game card's.
                let is_brought = is_placed(*game) || owned.has_title(*game);
                !is_listed && (!is_brought || is_on_game_card(turn, *game))
            };
            let ask = if is_placed(title) {
                None
            } else if let Some(installed) = replaced {
                let package = versions.to.ok_or(Failure::InvalidCiaHeader)?;
                Some(Ask::Title(Replaced {
                    title,
                    name: name(turn, title),
                    installed,
                    package,
                    holder: holder.clone(),
                }))
            } else {
                let game = game_of(title).filter(is_strange);
                game.map(|game| Ask::Game(Changed { game, name: name(turn, game) }))
            };
            if let Some(ask) = ask
                && !answered(follow, turn, transfer, ask)?
            {
                return Err(Fault::cancelled());
            }
            if holder.is_some() {
                let mut coming = placed.clone();
                coming.announce_title(title);
                journal.add(turn.fs(), turn.state(), coming, true);
            }
            Ok(())
        };
        turn.install(source, package, &mut agree)
    }
}
