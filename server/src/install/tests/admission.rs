//! Which card packages the queue takes.

use std::sync::OnceLock;

use super::*;
use crate::state::Kind;

/// The most card packages waiting or running.
const LIMIT: usize = 128;
const TITLE: u64 = 0x0004_0000_0009_9C00;

/// A queue over a card holding packages `names`.
fn queue_over(folder: &str, names: &[&str]) -> io::Result<(Arc<Installer>, Arc<State>, Arc<HostFs>)> {
    let (installer, state, fs) = installer_in(folder)?;
    for name in names {
        card::write_whole(fs.as_ref(), &format!("/{name}"), &cia(TITLE))?;
    }
    Ok((installer, state, fs))
}

fn refusal(asked: Result<()>) -> Option<&'static str> {
    asked.err().map(|fault| fault.failure.key())
}

fn times_logged(state: &State, line: &str) -> usize {
    let locale = lang::Language::DEFAULT.locale();
    state.with_log_since(0, |fresh| fresh.lines.filter(|logged| logged.text(locale) == line).count())
}

#[test]
fn a_package_asked_for_again_waits_once() {
    // One file on a card, however its name is written.
    let (installer, state, fs) = queue_over("again", &["Game.cia", "GAME.CIA"]).unwrap();
    let slot = installer.reserve().unwrap();
    installer.install_file("/Game.cia", "Game.cia", false).unwrap();
    installer.install_file("/Game.cia", "Game.cia", false).unwrap();
    installer.install_file("/GAME.CIA", "GAME.CIA", false).unwrap();
    assert_eq!(state.transfers().len(), 1);
    assert_eq!(times_logged(&state, "QUEUE Game.cia: queued already"), 1);

    // The one that waits will not delete the file.
    assert_eq!(refusal(installer.install_file("/Game.cia", "Game.cia", true)), Some("already_running"));
    drop(slot);
    settled(&state);
    assert_eq!(state.installs_ok(), 1);
    assert!(fs.stat("/Game.cia").is_ok());

    installer.install_file("/Game.cia", "Game.cia", true).unwrap();
    settled(&state);
    assert_eq!(state.installs_ok(), 2, "an install that ended still counts as queued");
    assert!(fs.stat("/Game.cia").is_err());
    installer.stop();
}

#[test]
fn a_cancelled_package_can_be_asked_for_again() {
    let (installer, state, _) = queue_over("again-cancelled", &["game.cia"]).unwrap();
    let slot = installer.reserve().unwrap();
    installer.install_file("/game.cia", "game.cia", false).unwrap();
    assert_eq!(state.cancel_installs(true), 1);
    installer.install_file("/game.cia", "game.cia", false).unwrap();
    drop(slot);
    settled(&state);
    assert_eq!((state.installs_ok(), state.installs_failed()), (1, 1));
    installer.stop();
}

/// What is cancelled before the running package is asked again.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cancels {
    Nothing,
    Itself,
    /// One that waits, of the same name in another folder.
    Namesake,
}

/// Asks twice for one package; counts how all installs end.
fn asked_again_as_it_runs(folder: &str, cancels: Cancels) -> Result<(u32, u32)> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit").join(folder);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("b"))?;
    std::fs::write(root.join("game.cia"), cia(TITLE))?;
    std::fs::write(root.join("b/game.cia"), cia(TITLE))?;
    let state = State::new(Settings::default());
    let running: Arc<OnceLock<Weak<Installer>>> = Arc::default();
    let (is_asked, is_accepted) = (AtomicBool::new(false), Arc::new(AtomicBool::new(false)));
    let (asked, accepted, seen) = (running.clone(), is_accepted.clone(), state.clone());
    // Its row exists once the queue opens it.
    let at: Moment = Box::new(move |op| {
        if op == Op::Open("/game.cia") && seen.is_installing() && !is_asked.swap(true, Ordering::Relaxed) {
            match cancels {
                Cancels::Nothing => {}
                Cancels::Itself => drop(seen.cancel_installs(true)),
                Cancels::Namesake => {
                    let waits = seen.transfers().into_iter().rfind(|row| row.job().kind == Kind::Queued);
                    waits.iter().for_each(|row| row.cancel());
                }
            }
            let again = asked.get().and_then(Weak::upgrade);
            let answer = again.map(|installer| installer.install_file("/game.cia", "game.cia", false));
            accepted.store(matches!(answer, Some(Ok(()))), Ordering::Relaxed);
        }
        None
    });
    let fs = Arc::new(Snag { inner: HostFs::new(&root)?, state: state.clone(), at });
    let installer = Installer::start(Arc::new(HostSystem::default()), fs, state.clone())?;
    running.get_or_init(|| Arc::downgrade(&installer));
    let slot = installer.reserve();
    installer.install_file("/game.cia", "game.cia", false)?;
    if cancels == Cancels::Namesake {
        installer.install_file("/b/game.cia", "game.cia", false)?;
    }
    drop(slot);
    settled(&state);
    assert!(is_accepted.load(Ordering::Relaxed), "nothing asked while it ran");
    installer.stop();
    Ok((state.installs_ok(), state.installs_failed()))
}

#[test]
fn a_package_that_installs_is_not_queued_behind_itself() {
    assert_eq!(asked_again_as_it_runs("again-running", Cancels::Nothing).unwrap(), (1, 0));
    assert_eq!(asked_again_as_it_runs("again-namesake", Cancels::Namesake).unwrap(), (1, 1));
    // One that is stopping would not answer the new wish.
    assert_eq!(asked_again_as_it_runs("again-stopping", Cancels::Itself).unwrap(), (1, 1));
}

#[test]
fn waiting_packages_stay_within_their_bound() {
    let names: Vec<String> = (0..=LIMIT).map(|n| format!("{n}.cia")).collect();
    let (installer, state, _) =
        queue_over("again-bound", &names.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
    let _slot = installer.reserve().unwrap();
    let ask = |name: &String| refusal(installer.install_file(&format!("/{name}"), name, false));
    for name in &names[..LIMIT] {
        assert_eq!(ask(name), None, "{name}");
    }
    assert_eq!(ask(&names[LIMIT]), Some("installs_waiting"));
    assert_eq!(ask(&names[0]), None, "one that waits is not one more");
    assert_eq!(state.transfers().len(), LIMIT);
    // Cancelled ones wait for the worker, but take no room.
    for row in &state.transfers()[..10] {
        row.cancel();
    }
    assert_eq!((installer.card_room(), ask(&names[LIMIT]), installer.card_room()), (10, None, 9));
    installer.stop();
}
