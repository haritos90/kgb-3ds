//! Whose files stand on the card, as the note tells.

use std::io;

use server::card::dirs;
use server::paths;
use server::platform::Fs;
use server::store::note::{Installed, Noted, Owned, Placed, every_file};
use server::store::place;
use server::store::script::{Effect, Plan, Step};
use server::titles::found::Proof;
use server::titles::homebrew;
use server::undo::{Allowance, Item, Kind};

use super::orders::{Offered, Shared, Wanted};

/// Whether an archive unpacked into `folder` may fill `path`.
pub fn fills(folder: &str, path: &str) -> bool {
    folder == "/" || paths::is_same(folder, path) || paths::is_inside(folder, path)
}

/// Paths a script leaves a file at, or fills.
pub fn footprint(plan: &Plan, path: &str) -> bool {
    plan.effects().iter().any(|effect| match effect {
        Effect::Covers(own) | Effect::Moves { to: own, .. } => paths::is_same(own, path),
        Effect::Fills(own) => fills(own, path),
        Effect::Deletes(_) | Effect::Removes(_) => false,
    })
}

/// Whether `plan` places what `proof` found.
pub fn places(plan: &Plan, proof: &Proof) -> bool {
    match proof {
        Proof::Title(_) => plan.steps.iter().any(|step| matches!(step, Step::Install { .. })),
        Proof::Scanned(path) | Proof::Path(path) => footprint(plan, path),
        Proof::Running => false,
    }
}

/// Whether `plan` brings a title for one, files for files.
pub fn is_formed(plan: &Plan, proof: &Proof) -> bool {
    let is_title = plan.steps.iter().any(|step| matches!(step, Step::Install { .. }));
    matches!(proof, Proof::Title(_)) == is_title
}

/// What one app and all others have on the card.
pub struct Claims<'a> {
    pub fs: &'a dyn Fs,
    /// What `wanted`'s own runs placed.
    pub own: Owned<'a>,
    /// Whether any run of `wanted` is noted.
    is_noted: bool,
    others: Vec<&'a Installed>,
    /// What undo still takes.
    pub room: Allowance,
}

impl<'a> Claims<'a> {
    pub fn new(fs: &'a dyn Fs, noted: &'a Noted, wanted: &'a Wanted, room: Allowance) -> Claims<'a> {
        let is_own = |run: &&Installed| run.is_of(&wanted.origin, &wanted.app);
        let others = noted.all().filter(|run| !is_own(run)).collect();
        let is_noted = noted.all().any(|run| is_own(&run));
        Claims { fs, own: Owned::new(noted, &wanted.origin, &wanted.app), is_noted, others, room }
    }

    /// Whether the app's runs placed `path`, or `by_hand` names it.
    fn is_own(&self, path: &str, by_hand: &[Item]) -> bool {
        self.own.holds(self.fs, path, &Placed::default()) || by_hand.iter().any(|file| paths::is_same(&file.path, path))
    }

    /// Whether to believe that the file `path` is `wanted`'s.
    fn is_believed(&self, wanted: &Wanted, plan: &Plan, path: &str) -> bool {
        // An added store can name any file of the card.
        let is_new = || self.is_noted && !self.own.files().any(|file| paths::is_same(&file.path, path));
        wanted.origin.is_signed() || (place::is_program(path) && footprint(plan, path) && !is_new())
    }

    /// The program that shows `wanted` here, and its side files.
    #[optimize(size)]
    fn by_hand(&self, wanted: &Wanted, plan: &Plan) -> Vec<Item> {
        let mut files = Vec::new();
        for proof in &wanted.proofs {
            let (Proof::Scanned(path) | Proof::Path(path)) = proof else { continue };
            if !self.is_believed(wanted, plan, path) {
                continue;
            }
            let Some(program) = self.fs.stat(path).ok().filter(|found| !found.is_folder) else { continue };
            files.push(Item::stored(Kind::Replaced, path, false, program.size));
            let beside = homebrew::side_files(self.fs, path);
            files.extend(beside.iter().map(|side| Item::stored(Kind::Replaced, &side.path, false, side.size)));
        }
        files.retain(|file| !self.is_own(&file.path, &[]));
        files
    }

    /// Whether something else of the card's goes with `path`.
    fn is_others(&self, path: &str, by_hand: &[Item]) -> bool {
        match self.fs.stat(path) {
            Ok(found) if found.is_folder => !every_file(self.fs, path, |path| self.is_own(path, by_hand)),
            Ok(_) => !self.is_own(path, by_hand),
            Err(error) => error.kind() != io::ErrorKind::NotFound,
        }
    }

    /// Whether `plan` takes a file that is not the app's.
    #[optimize(size)]
    pub fn loses(&self, plan: &Plan, by_hand: &[Item]) -> bool {
        let is_others = |path| self.is_others(path, by_hand);
        plan.effects().iter().any(|effect| match *effect {
            Effect::Covers(path) | Effect::Deletes(path) | Effect::Removes(path) => is_others(path),
            Effect::Moves { from, to } => is_others(from) || is_others(to),
            // Only the run knows what else an archive brings.
            Effect::Fills(path) => match self.fs.stat(path) {
                Ok(found) if !found.is_folder => is_others(path),
                _ => self.has_changed(path, by_hand),
            },
        })
    }

    /// Whether an archive goes where a found program keeps more.
    fn meets_others(&self, plan: &Plan, by_hand: &[Item]) -> bool {
        plan.effects().iter().any(|effect| {
            let Effect::Fills(into) = *effect else { return false };
            by_hand.iter().filter_map(|file| homebrew::folder_of(&file.path)).any(|own| {
                let inner = if paths::is_inside(own, into) { into } else { own };
                fills(into, inner) && self.is_others(inner, by_hand)
            })
        })
    }

    /// Whether a noted file in `folder` is another now.
    fn has_changed(&self, folder: &str, by_hand: &[Item]) -> bool {
        let is_inside = |path: &str| folder == "/" || paths::is_inside(folder, path);
        let mut files = self.own.files().map(|file| file.path.as_str()).filter(|path| is_inside(path));
        files.any(|path| !self.is_own(path, by_hand) && self.fs.stat(path).is_ok())
    }

    /// Files of others that `effects` replace, and undo has no room for.
    #[optimize(size)]
    pub fn lost(&self, effects: &[Effect<'_>]) -> Vec<String> {
        let (mut room, mut lost) = (self.room, Vec::new());
        for effect in effects {
            let (Effect::Covers(path) | Effect::Fills(path) | Effect::Moves { to: path, .. }) = *effect else {
                continue;
            };
            let Some(old) = self.fs.stat(path).ok().filter(|found| !found.is_folder) else { continue };
            if !room.takes(&Item::stored(Kind::Replaced, path, false, old.size)) && !self.is_own(path, &[]) {
                lost.push(path.into());
            }
        }
        lost
    }

    /// The app's own folder that an archive unpacked into `into` fills, as `proof` shows it.
    fn own_folder<'p>(&self, into: &'p str, proof: &'p Proof) -> Option<&'p str> {
        let (Proof::Scanned(path) | Proof::Path(path)) = proof else { return None };
        let is_shared = into == "/" || paths::is_same(into, dirs::HOMEBREW);
        let own = if is_shared { homebrew::folder_of(path).filter(|own| fills(into, own)) } else { Some(into) };
        let holds = |own: &&str| paths::is_inside(own, path) && self.fs.stat(path).is_ok_and(|found| !found.is_folder);
        // Where a store placed files, the note tells of each one.
        let is_noted = |own: &str| self.own.files().any(|file| paths::is_inside(own, &file.path));
        own.filter(holds).filter(|own| !place::is_guarded(own) && !is_noted(own))
    }

    /// The app's own folders that `effects` fill, and that no store placed.
    #[optimize(size)]
    pub fn unplaced(&self, wanted: &Wanted, effects: &[Effect<'_>]) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        // An added store can name any file of the card.
        for proof in wanted.proofs.iter().filter(|_| wanted.origin.is_signed()) {
            for effect in effects {
                if let Effect::Fills(into) = *effect
                    && let Some(own) = self.own_folder(into, proof)
                    && !found.iter().any(|known| paths::is_same(known, own))
                {
                    found.push(own.into());
                }
            }
        }
        found
    }

    /// Whether the card has nothing at `path`; a failure to look proves nothing.
    pub fn is_absent(&self, path: &str) -> bool {
        self.fs.stat(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    }

    /// Whether `plan` stops at a question that no sheet answers.
    pub fn asks(&self, plan: &Plan) -> bool {
        plan.steps.iter().any(|step| matches!(step, Step::Ask { .. }))
            || plan.effects().iter().any(|effect| matches!(effect, Effect::Removes(path) if self.is_others(path, &[])))
    }

    /// Whether `own` runs without a question, undo having `room`.
    #[optimize(size)]
    pub fn allows(&self, own: &mut Offered, wanted: &Wanted, room: &mut Allowance) -> bool {
        let Ok(plan) = &own.script.plan else { return true };
        let by_hand = self.by_hand(wanted, plan);
        if (own.takes_others && self.loses(plan, &by_hand)) || self.meets_others(plan, &by_hand) {
            return false;
        }
        let is_taken = own.takes_others || by_hand.iter().any(|file| footprint(plan, &file.path));
        if !is_taken {
            return true;
        }
        let mut left = *room;
        let is_kept = by_hand.iter().all(|file| left.takes(file));
        if is_kept {
            (*room, own.by_hand) = (left, by_hand);
        }
        is_kept
    }

    /// Another app that has a file where `effect` changes one.
    #[optimize(size)]
    pub fn sharing(&self, effect: Effect<'_>) -> Option<Shared> {
        let (taken, put) = match effect {
            Effect::Deletes(path) | Effect::Removes(path) => (Some(path), None),
            Effect::Covers(path) | Effect::Fills(path) => (None, Some(path)),
            Effect::Moves { from, to } => (Some(from), Some(to)),
        };
        // A new copy of a file of both serves both.
        let put = put.filter(|path| !self.is_own(path, &[]));
        self.others.iter().find_map(|run| {
            let path = taken.into_iter().chain(put).find(|path| run.placed.holds(path))?;
            Some(Shared { app: run.app.clone(), path: path.into() })
        })
    }
}
