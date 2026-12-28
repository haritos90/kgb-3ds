//! Removing game files and `.3dsx` programs, with undo copies.

use super::*;
use crate::config::{Settings, UndoSpace};
use crate::state::{Finished, Kind as JobKind};
use crate::tests::waiting::wait_some;

/// A program of `size` bytes, as a card holds one.
fn program(size: u64) -> Vec<u8> {
    vec![0; size as usize]
}

/// Deletes the program at `path` as the app asks.
fn delete(fs: &HostFs, state: &Arc<State>, path: &str, size: u64) -> io::Result<()> {
    let files = [Removal { path: path.into(), size }];
    remove(fs, state, "Tool", &files, crate::titles::homebrew::folder_of(path))
}

/// The job that ended last.
fn ended(state: &State) -> crate::state::FinishedJob {
    let Some(Finished::Job(done)) = state.finished().pop() else { panic!("a finished job") };
    done
}

fn logged(state: &State) -> Vec<String> {
    let text = |line: &crate::state::Line| line.text(lang::Language::DEFAULT.locale());
    state.with_log_since(0, |fresh| fresh.lines.map(text).collect())
}

#[test]
fn an_uninstall_deletes_the_chosen_files_as_one_job() {
    let fs = launchers_card("remove");
    let state = State::new(Settings::default());
    let files = [
        Removal { path: "/gba/Emerald.gba".into(), size: 512 },
        Removal { path: "/gba/Emerald.sav".into(), size: 128 },
    ];
    remove(&fs, &state, "Emerald", &files, None).unwrap();
    assert!(fs.stat("/gba/Emerald.gba").is_err() && fs.stat("/gba/Emerald.sav").is_err());
    let Some(Finished::Job(done)) = state.finished().pop() else { panic!("a finished job") };
    assert!(remove(&fs, &state, "Gone", &files[..1], None).is_err());
    assert!(fs.stat("/gba/Homebrew.gba").is_ok());
    let kept = format!("{}/{}/0", card::dirs::UNDO, done.undo.unwrap());
    assert!(remove(&fs, &state, "Kept", &[Removal { path: kept.clone(), size: 512 }], None).is_err());
    assert!(fs.stat(&kept).is_ok(), "the undo space keeps its copy");
    // The game and its save come back together.
    let restored = crate::undo::restore(&fs, &state, done.undo.unwrap()).unwrap();
    assert_eq!(restored.placed.len(), 2);
    assert!(fs.stat("/gba/Emerald.gba").is_ok() && fs.stat("/gba/Emerald.sav").is_ok());
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn an_uninstall_whose_list_is_not_read_in_time_ends_as_a_warning() {
    use crate::failure::Failure;
    use crate::state::Outcome;
    let ended = |state: &State| match state.finished().pop() {
        Some(Finished::Job(done)) => (done.end.clone(), done.outcome()),
        _ => panic!("a finished job"),
    };
    let one = |path: &str| [Removal { path: path.into(), size: 512 }];
    let (fs, state) = (launchers_card("remove-stale"), State::new(Settings::default()));
    remove_waiting(&fs, &state, "Emerald", &one("/gba/Emerald.gba"), None, Duration::ZERO).unwrap();
    assert_eq!(ended(&state), (JobEnd::Done, Outcome::Success), "nothing reads the card");
    state.serve_card_reads();
    remove_waiting(&fs, &state, "Emerald", &[], None, Duration::from_millis(10)).unwrap();
    assert_eq!(ended(&state), (JobEnd::Warned(Failure::ListStale.into()), Outcome::Warning));
    let line = state
        .with_log_since(0, |fresh| fresh.lines.map(|line| line.text(lang::Language::DEFAULT.locale())).next_back());
    assert_eq!(line.as_deref(), Some("UNINSTALL Emerald: list may be out of date"));
    // The late reading ends before the next job asks.
    state.card_read_done(state.card_read_asked().unwrap_or_default());
    let reader = state.clone();
    let read = std::thread::spawn(move || {
        reader.card_read_done(wait_some(|| reader.card_read_asked(), "a reading asked for"));
    });
    remove_waiting(&fs, &state, "Emerald", &[], None, REFRESH_LIMIT).unwrap();
    assert!(read.join().is_ok());
    assert_eq!(ended(&state), (JobEnd::Done, Outcome::Success), "a list read in time is no warning");
}

#[test]
fn a_program_alone_in_its_folder_goes_with_it_and_comes_back_with_it() {
    let fs = card("program-alone", &[("3ds/Tool/Tool.3dsx", program(64)), ("3ds/Other.3dsx", program(64))]);
    let state = State::new(Settings::default());
    delete(&fs, &state, "/3ds/Tool/Tool.3dsx", 64).unwrap();
    assert!(fs.stat("/3ds/Tool/Tool.3dsx").is_err() && fs.stat("/3ds/Tool").is_err());
    assert!(fs.stat("/3ds").is_ok() && fs.stat("/3ds/Other.3dsx").is_ok());
    let done = ended(&state);
    assert_eq!((done.job.kind, &done.end), (JobKind::Uninstall, &JobEnd::Done));
    assert_eq!(logged(&state), ["UNINSTALL Tool.3dsx", "UNINSTALL Tool"]);
    crate::undo::restore(&fs, &state, done.undo.unwrap()).unwrap();
    assert!(fs.stat("/3ds/Tool/Tool.3dsx").is_ok() && fs.stat("/3ds/Tool").unwrap().is_folder);
}

#[test]
fn a_folder_holding_anything_else_stays_as_it_is() {
    let fs = card(
        "program-mixed",
        &[
            ("3ds/Mixed/Mixed.3dsx", program(64)),
            ("3ds/Mixed/settings.ini", b"x".to_vec()),
            ("3ds/Saves/Saves.3dsx", program(64)),
        ],
    );
    fs.mkdir("/3ds/Saves/backups").unwrap();
    let state = State::new(Settings::default());
    delete(&fs, &state, "/3ds/Mixed/Mixed.3dsx", 64).unwrap();
    delete(&fs, &state, "/3ds/Saves/Saves.3dsx", 64).unwrap();
    assert!(fs.stat("/3ds/Mixed/Mixed.3dsx").is_err() && fs.stat("/3ds/Saves/Saves.3dsx").is_err());
    assert!(fs.stat("/3ds/Mixed/settings.ini").is_ok(), "a file left keeps its folder");
    assert!(fs.stat("/3ds/Saves/backups").is_ok(), "a folder left keeps its folder");
    assert_eq!(logged(&state), ["UNINSTALL Mixed.3dsx", "UNINSTALL Saves.3dsx"]);
}

#[test]
fn a_program_straight_in_the_homebrew_folder_takes_no_folder() {
    let fs = card("program-lone", &[("3ds/Lone.3dsx", program(64))]);
    // No undo copy lands in `/3ds`.
    let state = State::new(Settings { undo_space: UndoSpace::OFF, ..Settings::default() });
    delete(&fs, &state, "/3ds/Lone.3dsx", 64).unwrap();
    assert!(fs.stat("/3ds/Lone.3dsx").is_err());
    assert!(fs.stat("/3ds").is_ok(), "the homebrew folder is never removed, even empty");
    assert_eq!(logged(&state), ["UNINSTALL Lone.3dsx"]);
}

#[test]
fn a_program_is_kept_for_undo_by_the_rule_of_a_game_file() {
    const BIG: u64 = 200 << 20;
    let off = Settings { undo_space: UndoSpace::OFF, ..Settings::default() };
    let cases =
        [("fits", Settings::default(), 64, true), ("big", Settings::default(), BIG, false), ("off", off, 64, false)];
    for (name, settings, size, is_kept) in cases {
        let fs = card(&format!("program-undo-{name}"), &[("3ds/Tool/Tool.3dsx", vec![]), ("gba/Game.gba", vec![])]);
        for file in ["3ds/Tool/Tool.3dsx", "gba/Game.gba"] {
            std::fs::OpenOptions::new()
                .write(true)
                .open(root(&format!("program-undo-{name}")).join(file))
                .unwrap()
                .set_len(size)
                .unwrap();
        }
        let state = State::new(settings);
        delete(&fs, &state, "/3ds/Tool/Tool.3dsx", size).unwrap();
        let program = ended(&state);
        remove(&fs, &state, "Game", &[Removal { path: "/gba/Game.gba".into(), size }], None).unwrap();
        let game = ended(&state);
        assert_eq!((program.undo.is_some(), game.undo.is_some()), (is_kept, is_kept), "{name}");
        assert!(fs.stat("/3ds/Tool").is_err() && fs.stat("/3ds/Tool/Tool.3dsx").is_err(), "{name}: gone either way");
    }
}

#[test]
fn a_delete_that_fails_leaves_its_folder() {
    let fs = card("program-missing", &[("3ds/Other.3dsx", program(64))]);
    fs.mkdir("/3ds/Tool").unwrap();
    let state = State::new(Settings::default());
    assert!(delete(&fs, &state, "/3ds/Tool/Tool.3dsx", 64).is_err());
    assert!(fs.stat("/3ds/Tool").is_ok());
    assert!(matches!(ended(&state).end, JobEnd::Failed(_)));
}

#[test]
fn a_removal_of_two_programs_takes_each_folder_it_empties() {
    let on_card = ["3ds/Tool/Tool.3dsx", "3ds/Wide/Wide.3dsx", "3ds/Data/Data.3dsx", "3ds/Data/own.txt"];
    let fs = card("two-folders", &on_card.map(|path| (path, program(64))));
    let state = State::new(Settings::default());
    let files: Vec<_> = on_card[..3].iter().map(|path| Removal { path: format!("/{path}"), size: 64 }).collect();
    remove_all(&fs, &state, "Tool", &files, &["/3ds/Tool", "/3ds/Data", "/3ds/Wide"], true).unwrap();
    let is_there = ["/3ds/Tool", "/3ds/Wide", "/3ds/Data/own.txt"].map(|path| fs.stat(path).is_ok());
    assert_eq!(is_there, [false, false, true]);
    crate::undo::restore(&fs, &state, ended(&state).undo.unwrap()).unwrap();
    assert!(files.iter().all(|file| fs.stat(&file.path).is_ok()), "one step brings all back");
}

#[test]
fn a_removal_promised_to_undo_takes_nothing_it_cannot_keep() {
    let files = ["/3ds/Tool/Tool.3dsx", "/tool.nds"].map(|path| Removal { path: path.into(), size: 64 });
    let folders = crate::titles::homebrew::folder_of(&files[0].path);
    let off = Settings { undo_space: UndoSpace::OFF, ..Settings::default() };
    for (name, settings, is_kept) in [("on", Settings::default(), true), ("off", off, false)] {
        let on_card = [("3ds/Tool/Tool.3dsx", program(64)), ("tool.nds", program(64))];
        let (fs, state) = (card(&format!("promised-{name}"), &on_card), State::new(settings));
        let present = || files.iter().filter(|file| fs.stat(&file.path).is_ok()).count();
        assert_eq!(undo_keeps(crate::undo::limit_now(&state), &files), is_kept, "{name}");
        assert_eq!(remove_all(&fs, &state, "Tool", &files, folders.as_slice(), true).is_ok(), is_kept, "{name}");
        let done = ended(&state);
        assert_eq!(done.job.kind, JobKind::Uninstall);
        if !is_kept {
            assert_eq!(done.end, JobEnd::Failed(Failure::UndoNeeded.into()));
            assert_eq!((present(), done.undo), (2, None), "nothing goes");
            continue;
        }
        assert_eq!((present(), fs.stat("/3ds/Tool").is_err()), (0, true));
        assert_eq!(crate::undo::restore(&fs, &state, done.undo.unwrap()).unwrap().placed.len(), 2);
        assert_eq!(present(), 2, "one step brings both back");
    }
}

/// Cancels active work on the first file removal.
struct Cancelling {
    inner: HostFs,
    state: Arc<State>,
}

impl Fs for Cancelling {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn crate::platform::FileRead>> {
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn crate::platform::FileWrite>> {
        self.inner.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn crate::platform::FileWrite>> {
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        let removed = self.inner.remove_file(path);
        self.state.cancel_all();
        removed
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<crate::platform::Space> {
        self.inner.space()
    }
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_cancelled_failed_or_closing_uninstall_does_not_wait_for_the_list() {
    use std::sync::mpsc::channel;

    use crate::tests::waiting::PATIENCE;

    let off = Settings { undo_space: UndoSpace::OFF, ..Settings::default() };
    let run = |fs: &dyn Fs, state: &Arc<State>, files: &[Removal]| -> io::Result<()> {
        let (tells, told) = channel();
        std::thread::scope(|scope| {
            scope.spawn(move || tells.send(remove_waiting(fs, state, "Game", files, None, REFRESH_LIMIT)).unwrap());
            let Ok(outcome) = told.recv_timeout(PATIENCE) else {
                state.card_read_done(state.card_read_asked().unwrap_or_default());
                panic!("uninstall waited for a card reading");
            };
            outcome
        })
    };
    let fs = card("skip-wait-cancel", &[("gba/One.gba", program(64)), ("gba/Two.gba", program(64))]);
    let state = State::new(off);
    state.serve_card_reads();
    let files = [Removal { path: "/gba/One.gba".into(), size: 64 }, Removal { path: "/gba/Two.gba".into(), size: 64 }];
    let cancelling = Cancelling { inner: fs, state: state.clone() };
    run(&cancelling, &state, &files).unwrap();
    assert!(cancelling.inner.stat("/gba/Two.gba").is_ok() && state.card_read_asked().is_none());
    assert_eq!(ended(&state).end, JobEnd::Cancelled);
    let missing = [Removal { path: "/gba/Missing.gba".into(), size: 64 }];
    assert!(run(&cancelling.inner, &state, &missing).is_err() && state.card_read_asked().is_none());
    state.begin_closing();
    run(&cancelling.inner, &state, &files[1..]).unwrap();
    assert!(state.card_read_asked().is_none() && ended(&state).end == JobEnd::Done);
}
