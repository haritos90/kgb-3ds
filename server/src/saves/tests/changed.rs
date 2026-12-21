//! Changed saves are found by their marker, then backed up.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

use crate::config::Settings;
use crate::host::HostFs;
use crate::lock::LockExt;
use crate::saves::{
    Checked, Hash, Index, Outcome, Pace, Reading, Run, Verdict, back_up_changed, backups, find_changed, read_marker,
};
use crate::state::State;
use crate::storage::saves::tests::{GAME, OTHER, Shelf, game};
use crate::storage::saves::{Game, games};

const THIRD: u64 = 0x0004_0000_0009_1100;

/// Three games with saves, each chosen, on one card.
struct Fleet {
    shelf: Arc<Shelf>,
    sd: HostFs,
    state: Arc<State>,
    games: Vec<Game>,
    index: Index,
}

fn fleet(name: &str) -> Fleet {
    let titles = vec![game(GAME, "Alpha"), game(OTHER, "Bravo"), game(THIRD, "Charlie")];
    let shelf = Arc::new(Shelf::new(&format!("changed-{name}"), titles));
    for (id, byte) in [(GAME, 1), (OTHER, 2), (THIRD, 3)] {
        shelf.fill(id, &[("main.sav", &[byte; 4]), ("slot/2.sav", b"second")]);
    }
    *shelf.knobs.headers.locked() = Some(vec![(GAME, header(1)), (OTHER, header(2)), (THIRD, header(3))]);
    let sd = HostFs::new(shelf.root.join("sd")).unwrap();
    let games = games(&shelf.titles);
    let mut index = Index::default();
    games.iter().for_each(|game| index.set_chosen(game, true));
    Fleet { shelf, sd, state: State::new(Settings::default()), games, index }
}

fn header(byte: u8) -> Vec<u8> {
    vec![byte; 512]
}

fn marker(byte: u8) -> Hash {
    Hash::of(&Sha256::digest(header(byte)))
}

/// A pace that holds for some polls, and may stop.
#[derive(Default)]
struct Calm {
    holds: AtomicU32,
    rests: AtomicU32,
    is_stopped: AtomicBool,
}

impl Pace for Calm {
    fn is_held(&self) -> bool {
        self.holds.load(Ordering::Relaxed) > 0
    }

    fn rest(&self) {
        self.rests.fetch_add(1, Ordering::Relaxed);
        self.holds.fetch_sub(1, Ordering::Relaxed);
    }

    fn is_stopped(&self) -> bool {
        self.is_stopped.load(Ordering::Relaxed)
    }
}

impl Fleet {
    fn find(&self, calm: &Calm) -> Vec<Checked> {
        find_changed(self.shelf.as_ref(), &self.index, &self.games, calm, &mut |_, _| {})
    }

    fn run(&mut self, checked: &[Checked], calm: &Calm) -> Vec<(u64, Outcome)> {
        let run = Run { device: "Test console", keep: None };
        back_up_changed(self.shelf.as_ref(), &self.sd, &self.state, &mut self.index, checked, &run, calm)
    }

    /// Finds, then backs up.
    fn pass(&mut self) -> (Vec<Verdict>, Vec<(u64, Outcome)>) {
        let calm = Calm::default();
        let checked = self.find(&calm);
        let outcomes = self.run(&checked, &calm);
        (checked.into_iter().map(|each| each.verdict).collect(), outcomes)
    }

    fn versions(&self, game: usize) -> usize {
        backups(&self.sd, &self.games[game]).len()
    }
}

#[test]
fn the_marker_is_a_hash_of_the_containers_first_bytes() {
    let fleet = fleet("marker");
    assert_eq!(read_marker(fleet.shelf.as_ref(), &fleet.games[0]), Reading::Marker(marker(1)));
}

#[test]
fn a_first_pass_backs_up_every_chosen_game_and_a_second_finds_nothing() {
    let mut fleet = fleet("first");
    let (verdicts, outcomes) = fleet.pass();
    assert_eq!(verdicts, [Verdict::Changed(marker(1)), Verdict::Changed(marker(2)), Verdict::Changed(marker(3))]);
    assert_eq!(outcomes, [(GAME, Outcome::Made), (OTHER, Outcome::Made), (THIRD, Outcome::Made)]);
    let info = backups(&fleet.sd, &fleet.games[0]).remove(0).info.unwrap();
    assert_eq!(
        (info.origin, info.fingerprint, info.device.as_deref()),
        (crate::saves::Origin::Auto, Some(marker(1)), Some("Test console"))
    );
    let (verdicts, outcomes) = fleet.pass();
    assert_eq!(verdicts, [Verdict::Unchanged, Verdict::Unchanged, Verdict::Unchanged]);
    assert!(outcomes.is_empty());
    assert_eq!((fleet.versions(0), fleet.versions(1), fleet.versions(2)), (1, 1, 1));
}

#[test]
fn a_played_game_is_backed_up_and_a_committed_but_equal_one_only_noted() {
    let mut fleet = fleet("played");
    fleet.pass();
    fleet.shelf.fill(OTHER, &[("main.sav", &[9; 4])]);
    fleet.shelf.knobs.headers.locked().as_mut().unwrap().iter_mut().for_each(|(id, bytes)| {
        if *id != GAME {
            *bytes = header(if *id == OTHER { 0x20 } else { 0x30 });
        }
    });
    let (verdicts, outcomes) = fleet.pass();
    assert_eq!(verdicts[0], Verdict::Unchanged);
    assert_eq!(outcomes, [(OTHER, Outcome::Made), (THIRD, Outcome::Same)]);
    assert_eq!((fleet.versions(0), fleet.versions(1), fleet.versions(2)), (1, 2, 1));
    let noted = backups(&fleet.sd, &fleet.games[2]).remove(0).info.unwrap();
    assert_eq!(noted.fingerprint, Some(marker(0x30)));
    let (verdicts, _) = fleet.pass();
    assert!(verdicts.iter().all(|verdict| *verdict == Verdict::Unchanged));
}

#[test]
fn a_run_removes_no_version_however_many_there_are() {
    let mut fleet = fleet("keeps-all");
    fleet.pass();
    for round in 0..12u8 {
        fleet.shelf.fill(OTHER, &[("main.sav", &[round; 4])]);
        let moved = header(0x40 + round);
        fleet.shelf.knobs.headers.locked().as_mut().unwrap().iter_mut().for_each(|(id, bytes)| {
            if *id == OTHER {
                bytes.clone_from(&moved);
            }
        });
        assert_eq!(fleet.pass().1, [(OTHER, Outcome::Made)]);
    }
    assert_eq!((fleet.versions(0), fleet.versions(1), fleet.versions(2)), (1, 13, 1));
}

#[test]
fn only_chosen_games_are_read() {
    let mut fleet = fleet("chosen");
    fleet.index.set_chosen(&fleet.games[1], false);
    let (verdicts, outcomes) = fleet.pass();
    assert_eq!(verdicts.len(), 2);
    assert_eq!(fleet.shelf.knobs.header_reads.load(Ordering::Relaxed), 2);
    assert_eq!(outcomes.len(), 2);
    assert_eq!(fleet.versions(1), 0);
}

#[test]
fn a_console_that_cannot_read_says_so_and_backs_nothing_up() {
    let mut fleet = fleet("unavailable");
    *fleet.shelf.knobs.headers.locked() = None;
    let (verdicts, outcomes) = fleet.pass();
    assert_eq!(verdicts, vec![Verdict::NotAvailable; 3]);
    assert_ne!(verdicts[0], Verdict::Unchanged);
    assert!(outcomes.is_empty());
    assert_eq!(fleet.versions(0), 0);
}

#[test]
fn a_failed_read_is_told_per_game_and_the_others_go_on() {
    let mut fleet = fleet("unreadable");
    fleet.shelf.knobs.header_fails.locked().push(OTHER);
    let (verdicts, outcomes) = fleet.pass();
    assert_eq!(verdicts[1], Verdict::Failed(io::ErrorKind::PermissionDenied));
    assert_eq!(outcomes, [(GAME, Outcome::Made), (THIRD, Outcome::Made)]);
}

#[test]
fn a_header_of_the_wrong_size_is_refused() {
    let mut fleet = fleet("short");
    fleet.shelf.knobs.headers.locked().as_mut().unwrap()[0].1 = vec![1; 100];
    fleet.shelf.knobs.headers.locked().as_mut().unwrap()[1].1 = Vec::new();
    let (verdicts, _) = fleet.pass();
    assert_eq!(
        verdicts[..2],
        [Verdict::Failed(io::ErrorKind::UnexpectedEof), Verdict::Failed(io::ErrorKind::UnexpectedEof)]
    );
}

#[test]
fn the_run_waits_between_games_while_a_transfer_runs() {
    let mut fleet = fleet("held");
    let calm = Arc::new(Calm::default());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (hook_calm, hook_seen, opens) = (calm.clone(), seen.clone(), AtomicU32::new(0));
    *fleet.shelf.knobs.on_open.locked() = Some(Box::new(move || {
        if opens.fetch_add(1, Ordering::Relaxed) == 0 {
            hook_calm.holds.store(3, Ordering::Relaxed);
        } else {
            hook_seen.locked().push(hook_calm.holds.load(Ordering::Relaxed));
        }
    }));
    let checked = fleet.find(&calm);
    let outcomes = fleet.run(&checked, &calm);
    assert_eq!(outcomes.len(), 3);
    assert_eq!(calm.rests.load(Ordering::Relaxed), 3);
    assert_eq!(*seen.locked(), [0, 0]);
}

#[test]
fn a_stopped_run_leaves_the_games_it_had_not_reached() {
    let mut fleet = fleet("stopped");
    let calm = Arc::new(Calm::default());
    let hook_calm = calm.clone();
    *fleet.shelf.knobs.on_open.locked() = Some(Box::new(move || hook_calm.is_stopped.store(true, Ordering::Relaxed)));
    let checked = fleet.find(&Calm::default());
    let outcomes = fleet.run(&checked, &calm);
    assert_eq!(outcomes, [(GAME, Outcome::Made), (OTHER, Outcome::Stopped), (THIRD, Outcome::Stopped)]);
    assert_eq!((fleet.versions(0), fleet.versions(1), fleet.versions(2)), (1, 0, 0));
    assert!(fleet.index.row(&fleet.games[1]).is_some_and(|row| row.fingerprint.is_none()));
}

#[test]
fn a_stopped_check_marks_the_games_it_had_not_read() {
    let fleet = fleet("stopped-check");
    let calm = Calm::default();
    calm.is_stopped.store(true, Ordering::Relaxed);
    let verdicts: Vec<Verdict> = fleet.find(&calm).into_iter().map(|each| each.verdict).collect();
    assert_eq!(verdicts, vec![Verdict::Stopped; 3]);
}

#[test]
fn a_cancelled_backup_stops_the_run() {
    let mut fleet = fleet("cancelled");
    let state = fleet.state.clone();
    *fleet.shelf.knobs.on_open.locked() = Some(Box::new(move || {
        state.cancel_all();
    }));
    let (_, outcomes) = fleet.pass();
    assert_eq!(outcomes, [(GAME, Outcome::Stopped), (OTHER, Outcome::Stopped), (THIRD, Outcome::Stopped)]);
    assert_eq!(fleet.versions(0), 0);
}

#[test]
fn a_game_whose_backup_fails_is_told_and_the_others_go_on() {
    let mut fleet = fleet("failed");
    std::fs::remove_dir_all(fleet.shelf.save(OTHER)).unwrap();
    let (_, outcomes) = fleet.pass();
    assert_eq!(
        outcomes,
        [(GAME, Outcome::Made), (OTHER, Outcome::Failed(io::ErrorKind::NotFound)), (THIRD, Outcome::Made)]
    );
}

#[test]
fn a_game_that_changes_again_after_a_failure_is_tried_again() {
    let mut fleet = fleet("retry");
    std::fs::rename(fleet.shelf.save(OTHER), fleet.shelf.root.join("held-back")).unwrap();
    assert!(matches!(fleet.pass().1[1], (_, Outcome::Failed(_))));
    std::fs::rename(fleet.shelf.root.join("held-back"), fleet.shelf.save(OTHER)).unwrap();
    assert_eq!(fleet.pass().1, [(OTHER, Outcome::Made)]);
}

#[test]
fn a_restore_notes_the_marker_the_save_now_has() {
    let mut fleet = fleet("restore");
    fleet.pass();
    let made = backups(&fleet.sd, &fleet.games[0]).remove(0);
    fleet.index.store(&fleet.sd).unwrap();
    fleet.shelf.fill(GAME, &[("main.sav", &[7; 4])]);
    fleet.shelf.knobs.headers.locked().as_mut().unwrap()[0].1 = header(8);
    crate::saves::restore(fleet.shelf.as_ref(), &fleet.sd, &fleet.state, &fleet.games[0], &made).unwrap();
    let row = Index::load(&fleet.sd).row(&fleet.games[0]).cloned().unwrap();
    assert_eq!(row.fingerprint, Some(marker(8)));
    assert!(row.is_chosen);
}

#[test]
fn a_restore_of_a_game_with_no_row_writes_no_index() {
    let fleet = fleet("restore-bare");
    let made = crate::saves::back_up(fleet.shelf.as_ref(), &fleet.sd, &fleet.state, &fleet.games[0]).unwrap();
    crate::saves::restore(fleet.shelf.as_ref(), &fleet.sd, &fleet.state, &fleet.games[0], &made).unwrap();
    assert!(
        !fleet.shelf.root.join("sd").join(crate::card::dirs::SAVES.trim_start_matches('/')).join("index.tsv").exists()
    );
}

#[test]
fn only_a_whole_index_file_counts_as_stored() {
    let fleet = fleet("stored");
    let file = fleet.shelf.root.join("sd").join(crate::card::dirs::SAVES.trim_start_matches('/')).join("index.tsv");
    assert!(Index::stored(&fleet.sd).is_none());
    fleet.index.store(&fleet.sd).unwrap();
    assert_eq!(Index::stored(&fleet.sd), Some(fleet.index.clone()));
    std::fs::write(file, "damaged").unwrap();
    assert!(Index::stored(&fleet.sd).is_none());
}
