//! The undo space's work, off the screen thread.

use std::sync::Arc;

use server::failure::Failure;
use server::files;
use server::platform::{Fs, Worker};
use server::state::{Note, State};
use server::toast::Toast;
use server::undo;

use crate::app::App;

/// Work on the card and state, run once.
type Work = Box<dyn FnOnce(&dyn Fs, &Arc<State>) + Send>;

/// Runs `work` with the card and state; false if refused.
#[inline(never)]
fn spawn(app: &App, worker: Worker, work: Work) -> bool {
    let (fs, state): (Arc<dyn Fs>, _) = (app.storages.clone(), app.state.clone());
    let started = app.plat.spawn(worker, Box::new(move || work(fs.as_ref(), &state)));
    if let Err(error) = &started {
        app.state.log(Note::worker_not_started(worker.as_str(), error));
    }
    started.is_ok()
}

/// As `spawn`, for a press: a refused start says why.
fn spawn_pressed(app: &App, worker: Worker, work: Work) {
    if !spawn(app, worker, work) {
        app.refusals.because(Toast::NotStarted, Failure::NoThread);
    }
}

/// Tidies the undo space once, off the screen thread.
pub fn sweep(app: &App) {
    let limit = undo::limit_now(&app.state);
    spawn(
        app,
        Worker::Delete,
        Box::new(move |fs, state| {
            state.log_err(undo::sweep(fs, state, limit), Note::undo_save_failed);
            drop_gone_offers(fs, state);
        }),
    );
}

/// Clears what an earlier run left: part files, undo, set-asides.
pub fn sweep_at_start(app: &App) {
    let (sd, limit) = (app.sd.clone(), undo::limit_now(&app.state));
    spawn(
        app,
        Worker::Delete,
        Box::new(move |fs, state| {
            state.sweep_parts(fs);
            state.log_err(undo::sweep(fs, state, limit), Note::undo_save_failed);
            drop_gone_offers(fs, state);
            files::sweep_asides(sd.as_ref(), state);
        }),
    );
}

/// Finished rows stop offering Undo for entries that left.
fn drop_gone_offers(fs: &dyn Fs, state: &Arc<State>) {
    let offered = state.finished_undos();
    if offered.is_empty() {
        return;
    }
    if let Ok(entries) = undo::entries(fs, state) {
        let gone: Vec<u32> = offered.into_iter().filter(|id| entries.iter().all(|entry| entry.id != *id)).collect();
        state.forget_undo(&gone);
    }
}

// Each job below logs its own failure.

/// Brings entry `id` back as a job, tickets installed again.
pub fn restore(app: &App, id: u32) {
    let plat = app.plat.clone();
    let work: Work = Box::new(move |fs, state| drop(undo::restore_job(fs, state, plat.as_ref(), id, None)));
    spawn_pressed(app, Worker::Move, work);
}

/// Brings back the newest change in `folder`; says when none.
pub fn restore_in(app: &App, folder: String) {
    let refusals = app.refusals.clone();
    let work: Work = Box::new(move |fs, state| match undo::restore_in_job(fs, state, &folder) {
        Ok(Some(_)) => {}
        Ok(None) => refusals.toast(Toast::NothingToUndo, &[]),
        Err(error) => refusals.because(Toast::NotUndone, Failure::of_io(&error)),
    });
    spawn_pressed(app, Worker::Move, work);
}

/// Deletes entry `id` for good as a job; see `Warned`.
pub fn forget(app: &App, id: u32, warned: undo::Warned) {
    let work: Work = Box::new(move |fs, state| drop(undo::forget_job(fs, state, id, None, warned)));
    spawn_pressed(app, Worker::Delete, work);
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use server::card;
    use server::host::HostFs;
    use server::storage::ASIDES_FILE;

    use super::{sweep, sweep_at_start};
    use crate::tests::{Bench, card as fresh};
    use crate::whole::FsExt;

    #[test]
    fn a_start_removes_the_part_of_an_upload_that_a_cut_left() {
        let sd = fresh("undo-parts");
        sd.mkdirs("/3ds/kgb").unwrap();
        sd.mkdirs("/roms").unwrap();
        sd.write_all("/roms/.game.3ds.part", b"half").unwrap();
        sd.write_all("/3ds/kgb/parts-v1", b"/roms/game.3ds\n").unwrap();
        let bench = Bench::on(sd.clone());

        // Mid-session sweeps of the undo space leave it.
        sweep(&bench.app);
        assert!(sd.stat("/roms/.game.3ds.part").is_ok());

        sweep_at_start(&bench.app);
        assert!(sd.stat("/roms/.game.3ds.part").is_err(), "the part file is still there");
    }

    #[test]
    fn start_sweep_drops_landed_asides_while_space_sweep_leaves_them() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/app-undo-unit/asides");
        let _ = std::fs::remove_dir_all(&root);
        let sd = Arc::new(HostFs::new(&root).unwrap());
        sd.mkdirs("/dest").unwrap();
        sd.write_all("/dest/landed.sav", b"new").unwrap();
        sd.write_all("/dest/.landed.sav.kgb-old", b"old landed").unwrap();
        sd.write_all("/dest/.missing.sav.kgb-old", b"old missing").unwrap();
        let bench = Bench::on(sd.clone());
        sd.write_all(ASIDES_FILE, b"/dest/landed.sav\n/dest/missing.sav\n").unwrap();

        // Mid-session undo space sweeps never touch replace set-asides.
        sweep(&bench.app);
        assert_eq!(sd.read_all("/dest/.landed.sav.kgb-old").unwrap(), b"old landed");
        assert!(card::metadata(sd.as_ref(), ASIDES_FILE).unwrap().is_some());

        sweep_at_start(&bench.app);

        assert!(card::metadata(sd.as_ref(), "/dest/.landed.sav.kgb-old").unwrap().is_none());
        assert_eq!(sd.read_all("/dest/landed.sav").unwrap(), b"new");
        assert_eq!(sd.read_all("/dest/.missing.sav.kgb-old").unwrap(), b"old missing");
        assert!(card::metadata(sd.as_ref(), ASIDES_FILE).unwrap().is_none());
    }
}
