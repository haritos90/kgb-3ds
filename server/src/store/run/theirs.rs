//! What a run asks before it changes other stores' apps.

use std::collections::{BTreeMap, HashSet};

use super::{Work, answered, is_folder};
use crate::card::metadata;
use crate::failure::{Failure, Fault, Result};
use crate::install::errand::Turn;
use crate::paths;
use crate::state::Versions;
use crate::store::consent::picked_in;
use crate::store::follow::{Ask, Held, Replaced, Theirs};
use crate::store::note::folded;
use crate::store::script::Step;
use crate::title_id;
use crate::undo::{Allowance, Item, Kind};

/// Files found, by the path their app gave them, folded.
type Found = BTreeMap<String, Held>;

/// The title's name as the console lists it now.
fn name(turn: &Turn<'_>, title: u64) -> Option<String> {
    let (mut name, media) = (None, Some(title_id::media_for(title)));
    turn.system().listed(&mut |titles| {
        let listed = titles.iter().find(|listed| listed.id == title && listed.media == media);
        name = listed.map(|listed| listed.name.clone()).filter(|name| !name.is_empty());
    });
    name
}

impl Work<'_, '_> {
    /// Whether it asks about other stores' files at all.
    fn asks_for_others(&self) -> bool {
        !self.order.origin.is_signed() && self.owned.has_holders()
    }

    fn is_theirs(&self, path: &str) -> bool {
        self.owned.holder(self.turn.fs(), path, &self.placed).is_some()
    }

    /// Adds `path` to `found` if another store's app placed it.
    fn find(&self, path: &str, found: &mut Found) {
        let holder = self.owned.holder(self.turn.fs(), path, &self.placed);
        let Some(holder) = holder.filter(|_| !paths::is_junk(path)) else { return };
        let key = folded(&self.placed.came_from(path));
        if !self.consent.may_change(&key) {
            found.entry(key).or_insert_with(|| Held { path: path.into(), holder });
        }
    }

    /// Other stores' files among `paths`, each a file.
    pub(super) fn theirs<'p>(&self, paths: impl Iterator<Item = &'p str>) -> Result<Found> {
        let mut found = Found::new();
        for path in paths.filter(|path| self.asks_for_others() && self.is_theirs(path)) {
            // One that is gone needs no question.
            if metadata(self.turn.fs(), path)?.is_some() {
                self.find(path, &mut found);
            }
        }
        Ok(found)
    }

    /// Other stores' files at `path` or inside it.
    pub(super) fn theirs_in(&self, path: &str) -> Result<Found> {
        let fs = self.turn.fs();
        if !self.asks_for_others() || !is_folder(fs, path)? {
            return self.theirs(std::iter::once(path));
        }
        let mut found = Found::new();
        let inside = picked_in(fs, &self.transfer, path, &[path], |path| self.is_theirs(path))?;
        inside.iter().for_each(|path| self.find(path, &mut found));
        Ok(found)
    }

    /// Those of `found` that undo has no room for, folded.
    fn lost(&self, at: usize, found: &Found) -> Result<HashSet<String>> {
        let (fs, state) = (self.turn.fs(), self.turn.state());
        let mut room = Allowance::now(fs, state).unwrap_or_default();
        // A move alone loses no file.
        let is_moved = |path: &str| {
            let holds = |from: &str| paths::is_same(from, path) || paths::is_inside(from, path);
            self.order.plan.steps[at..].iter().any(|step| matches!(step, Step::Move { from, .. } if holds(from)))
        };
        let mut lost = HashSet::new();
        for Held { path, .. } in found.values().filter(|held| !is_moved(&held.path)) {
            let size = metadata(fs, path)?.map_or(0, |found| found.size);
            if !room.takes(&Item::stored(Kind::Replaced, path, false, size)) {
                lost.insert(folded(path));
            }
        }
        Ok(lost)
    }

    /// Asks about `found` and what later steps name.
    pub(super) fn spare(&mut self, at: usize, mut found: Found) -> Result<()> {
        if found.is_empty() {
            return Ok(());
        }
        for path in self.order.plan.named_from(at + 1) {
            if !self.consent.is_refused(path) {
                found.extend(self.theirs_in(path)?);
            }
        }
        let lost = self.lost(at, &found)?;
        let (keys, files): (Vec<String>, Vec<Held>) = found.into_iter().unzip();
        if !self.ask(Ask::Theirs(Theirs::new(files, lost.len())))? {
            return Err(Fault::cancelled());
        }
        self.consent.allow(keys);
        self.consent.allow_loss(lost);
        Ok(())
    }

    /// Installs the package at `source` once it may land.
    pub(super) fn install_from(&mut self, source: &str, package: &str) -> Result<u64> {
        let Work { follow, turn, transfer, order, placed, owned, journal, .. } = self;
        let mut agree = |turn: &Turn<'_>, title: u64, versions: Versions| {
            let is_own = placed.titles().contains(&title) || owned.has_title(title);
            let holder = owned.title_holder(title).filter(|_| !placed.titles().contains(&title));
            if let Some(installed) = versions.from
                && !order.origin.is_signed()
                && !is_own
            {
                let package = versions.to.ok_or(Failure::InvalidCiaHeader)?;
                let (name, holder) = (name(turn, title), holder.clone());
                let ask = Ask::Title(Replaced { title, name, installed, package, holder });
                if !answered(follow, turn, transfer, ask)? {
                    return Err(Fault::cancelled());
                }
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
