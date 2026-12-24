use super::*;
use crate::card::{count, create_empty, read_capped};
use crate::config::Settings;
use crate::host::HostFs;
use crate::storage::Storage;
use crate::storage::joined::Storages;

use super::tripwire::{Act, Moment, Op, Snag, Tripwire};

fn card(name: &str) -> (std::path::PathBuf, HostFs, Arc<State>) {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/files-unit").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("a/deep")).unwrap();
    std::fs::write(root.join("a/one.bin"), vec![1u8; 200_000]).unwrap();
    std::fs::write(root.join("a/deep/two.txt"), b"two").unwrap();
    std::fs::write(root.join("solo.cia"), b"solo").unwrap();
    std::fs::create_dir_all(root.join("dest")).unwrap();
    (root.clone(), HostFs::new(&root).unwrap(), State::new(Settings::default()))
}

fn last(state: &State) -> String {
    state.with_log_since(0, |mut fresh| {
        fresh.lines.next_back().map_or_default(|line| line.text(lang::Language::DEFAULT.locale()))
    })
}

#[test]
fn a_copy_that_would_fill_its_target_is_refused() {
    let (root, fs, state) = card("full");
    let fs = fs.with_space(crate::platform::Space { free: 1 << 20, total: 1 << 30 });
    run(&fs, &state, Job::Copy, &["/a".into()], "/dest", Reach::Anywhere);
    assert!(!root.join("dest/a").exists() && state.transfers().is_empty());
    assert!(last(&state).contains("needs"), "{}", last(&state));
}

#[test]
fn copies_a_tree_and_counts_its_bytes() {
    let (root, fs, state) = card("copy");
    run(&fs, &state, Job::Copy, &["/a".into(), "/solo.cia".into()], "/dest", Reach::Anywhere);
    assert_eq!(std::fs::read(root.join("dest/a/one.bin")).unwrap().len(), 200_000);
    assert_eq!(std::fs::read(root.join("dest/a/deep/two.txt")).unwrap(), b"two");
    assert_eq!(std::fs::read(root.join("dest/solo.cia")).unwrap(), b"solo");
    assert!(root.join("a/one.bin").exists() && state.transfers().is_empty());
    assert!(last(&state).ends_with("COPY 2 items 195.3K"), "{}", last(&state));
}

#[test]
fn moves_deletes_and_reports_what_it_could_not_do() {
    let (root, fs, state) = card("move");
    run(&fs, &state, Job::Move, &["/solo.cia".into()], "/dest", Reach::Anywhere);
    assert!(root.join("dest/solo.cia").exists() && !root.join("solo.cia").exists());
    assert!(last(&state).ends_with("MOVE solo.cia"), "{}", last(&state));
    // A folder cannot go into itself, and nothing is overwritten.
    std::fs::write(root.join("solo.cia"), b"new").unwrap();
    run(&fs, &state, Job::Copy, &["/a".into(), "/solo.cia".into()], "/a/deep", Reach::Anywhere);
    let into_itself = |line: &state::Line| {
        line.kind() == crate::message::Kind::Error
            && line.text(lang::Language::DEFAULT.locale()).contains("COPY a: into itself")
    };
    assert!(state.with_log_since(0, |mut fresh| fresh.lines.any(into_itself)));
    assert!(root.join("a/deep/solo.cia").exists() && last(&state).ends_with(": 1 not copied"));
    run(&fs, &state, Job::Copy, &["/solo.cia".into()], "/dest", Reach::Anywhere);
    assert!(last(&state).ends_with(": 1 not copied"));
    assert_eq!(std::fs::read(root.join("dest/solo.cia")).unwrap(), b"solo");
    run(&fs, &state, Job::Delete, &["/a".into(), "/missing".into()], "", Reach::Anywhere);
    assert!(!root.join("a").exists() && last(&state).ends_with("DELETE 2 items: 1 not deleted"), "{}", last(&state));
}

#[test]
fn a_stopped_copy_keeps_whole_files_and_no_half_one() {
    let (root, fs, state) = card("cancel");
    card::ensure_dirs(&fs, card::dirs::APP).unwrap();
    std::fs::create_dir_all(root.join("b/empty")).unwrap();
    std::fs::write(root.join("b/big.bin"), vec![7u8; 1 << 20]).unwrap();
    let fs = Tripwire { inner: fs, state: state.clone(), at: "big.bin" };
    run(&fs, &state, Job::Copy, &["/solo.cia".into(), "/b".into()], "/dest", Reach::Anywhere);
    assert_eq!(std::fs::read(root.join("dest/solo.cia")).unwrap(), b"solo");
    // A source that kept no whole file leaves no folder.
    assert!(!root.join("dest/b").exists() && root.join("b/big.bin").exists() && root.join("b/empty").is_dir());
    assert!(last(&state).ends_with("COPY 2 items 1.0M: cancelled, 1 files kept"), "{}", last(&state));
    assert!(!state.with_log_since(0, |mut fresh| fresh.lines.any(|line| line.kind() == crate::message::Kind::Error)));
}

#[test]
fn a_stopped_copy_costs_no_undo_entry_for_the_bytes_that_never_came() {
    let (root, fs, state) = card("cancel-room");
    std::fs::create_dir_all(root.join("b")).unwrap();
    for (path, bytes) in [("old.bin", 10 << 20), ("b/big.bin", 8 << 20)] {
        std::fs::File::create(root.join(path)).unwrap().set_len(bytes).unwrap();
    }
    run(&fs, &state, Job::Delete, &["/old.bin".into()], "", Reach::Anywhere);
    let fs = fs.with_space(crate::platform::Space { free: 5 << 20, total: 1 << 30 });
    let fs = Tripwire { inner: fs, state: state.clone(), at: "big.bin" };
    run(&fs, &state, Job::Copy, &["/b".into()], "/dest", Reach::Anywhere);
    assert_eq!(ended(&state), JobEnd::Cancelled);
    assert_eq!(undo::entries(&fs, &state).unwrap().len(), 1);
}

#[test]
fn a_stopped_move_across_storages_keeps_the_original() {
    let (root, _, state) = card("across");
    std::fs::create_dir_all(root.join("ctr")).unwrap();
    let console = |at| {
        let ctr = HostFs::new(root.join("ctr")).unwrap().on(Storage::CtrNand);
        let nand: Arc<dyn Fs> = Arc::new(Tripwire { inner: ctr, state: state.clone(), at });
        Storages::new(Arc::new(HostFs::new(&root).unwrap())).with_nand(Some(nand), None).with_nand_writes()
    };
    let sources = ["/solo.cia".to_string(), "/a".to_string()];
    let active = begin(&state, Job::Move, &sources, Reach::Anywhere);
    let transfer = active.transfer.clone();
    run_as(active, &console("two.txt"), &state, Job::Move, &sources, "/:ctrnand", OnClash::Fail);
    assert!(last(&state).ends_with("MOVE 2 items: cancelled, 1 of 2 moved, rest kept"), "{}", last(&state));
    assert!(root.join("ctr/solo.cia").exists() && !root.join("solo.cia").exists());
    assert!(!root.join("ctr/a").exists() && root.join("a/deep/two.txt").exists());
    assert_eq!(std::fs::read(root.join("a/one.bin")).unwrap().len(), 200_000);
    // Copying across counts bytes, not items.
    assert!(!transfer.counts_items() && transfer.total() == 200_007);
    run(&console("none"), &state, Job::Move, &["/a".into()], "/:ctrnand", Reach::Console);
    assert!(last(&state).ends_with("MOVE a") && !root.join("a").exists(), "{}", last(&state));
    assert_eq!(std::fs::read(root.join("ctr/a/deep/two.txt")).unwrap(), b"two");
}

#[test]
fn a_client_delete_counts_items_and_stops_when_cancelled() {
    let (root, fs, state) = card("client-delete");
    let peer = IpAddr::from([127, 0, 0, 1]);
    let active = begin_for(&state, peer, Kind::Delete, "/a", true);
    assert!(state.is_writing());
    active.transfer.cancel();
    assert!(delete(&fs, Some(&fs), &state, "/a", &active.transfer).is_err() && root.join("a/deep/two.txt").exists());
    drop(active);
    assert!(!state.is_writing());
    let active = begin_for(&state, peer, Kind::Delete, "/a", true);
    delete(&fs, Some(&fs), &state, "/a", &active.transfer).unwrap();
    assert!(!root.join("a").exists() && active.transfer.items_done() == 4);
}

#[test]
fn measures_a_tree_and_makes_empty_files() {
    let (root, fs, state) = card("measure");
    let all = measure(&fs, &state, &["/a".into(), "/solo.cia".into()]);
    assert_eq!(all, Some(Weight { bytes: 200_007, items: 4 }));
    assert!(last(&state).ends_with("SIZE 2 items 195.3K in 4 items"), "{}", last(&state));
    create_empty(&fs, "/new.txt").unwrap();
    assert_eq!(std::fs::read(root.join("new.txt")).unwrap(), b"");
    assert_eq!(create_empty(&fs, "/solo.cia").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(root.join("solo.cia")).unwrap(), b"solo");
}

#[test]
fn reads_whole_files_within_a_cap() {
    let (_, fs, _) = card("read");
    assert_eq!(read_capped(&fs, "/a/deep/two.txt", 3).unwrap(), b"two");
    assert_eq!(read_capped(&fs, "/a/deep/two.txt", 2).unwrap_err().kind(), io::ErrorKind::FileTooLarge);
    assert_eq!(read_capped(&fs, "/a/none.txt", 9).unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!((count(&fs, "/a", 9).unwrap(), count(&fs, "/a", 1).unwrap()), (2, 1));
    assert!(count(&fs, "/none", 9).is_err());
}

#[test]
fn a_delete_job_keeps_what_fits_and_can_be_undone() {
    let (root, fs, state) = card("undo");
    run(&fs, &state, Job::Delete, &["/a".into(), "/solo.cia".into()], "", Reach::Anywhere);
    assert!(!root.join("a").exists() && !root.join("solo.cia").exists());
    let Some(state::Finished::Job(done)) = state.finished().pop() else { panic!("a finished job") };
    let id = done.undo.unwrap();
    assert_eq!((done.end, done.done, done.total), (JobEnd::Done, 5, 5));
    let entry = &undo::entries(&fs, &state).unwrap()[0];
    assert_eq!(entry.bytes(), 200_007);
    undo::restore(&fs, &state, id).unwrap();
    assert_eq!(std::fs::read(root.join("a/one.bin")).unwrap().len(), 200_000);
    assert_eq!(std::fs::read(root.join("solo.cia")).unwrap(), b"solo");
}

#[test]
fn a_delete_larger_than_the_space_or_while_off_is_for_good() {
    let (root, fs, state) = card("for-good");
    let small = crate::config::UndoSpace::ALL[1];
    state.set_settings(Settings { undo_space: small, ..Settings::default() });
    std::fs::File::create(root.join("big.bin")).unwrap().set_len(small.bytes() + 1).unwrap();
    run(&fs, &state, Job::Delete, &["/big.bin".into()], "", Reach::Anywhere);
    state.set_settings(Settings { undo_space: crate::config::UndoSpace::OFF, ..Settings::default() });
    run(&fs, &state, Job::Delete, &["/solo.cia".into()], "", Reach::Anywhere);
    assert!(!root.join("big.bin").exists() && !root.join("solo.cia").exists());
    assert!(!root.join("3ds/kgb/undo").exists());
    let undone = |finished: &state::Finished| matches!(finished, state::Finished::Job(job) if job.undo.is_some());
    assert!(!state.finished().iter().any(undone));
}

/// The end of the job that ended last.
fn ended(state: &State) -> JobEnd {
    let Some(state::Finished::Job(done)) = state.finished().pop() else { panic!("a finished job") };
    done.end
}

fn has_line(state: &State, start: &str) -> bool {
    let starts = |line: &state::Line| line.text(lang::Language::DEFAULT.locale()).starts_with(start);
    state.with_log_since(0, |mut fresh| fresh.lines.any(starts))
}

#[test]
fn a_delete_the_space_fails_to_take_leaves_the_item() {
    let (root, fs, state) = card("space-refused");
    std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
    // A file where the space's folder would be.
    std::fs::write(root.join("3ds/kgb/undo"), b"in the way").unwrap();
    run(&fs, &state, Job::Delete, &["/solo.cia".into()], "", Reach::Anywhere);
    assert!(root.join("solo.cia").exists() && matches!(ended(&state), JobEnd::Failed(_)));
    assert!(has_line(&state, "KEEP solo.cia for undo: ") && has_line(&state, "DELETE solo.cia: "));

    // A folder with an open file refuses to move.
    let (root, inner, state) = card("space-move-refused");
    let at: Moment =
        Box::new(|op| matches!(op, Op::Rename("/a", to) if to.starts_with(card::dirs::UNDO)).then_some(Act::Fail));
    let fs = Snag { inner, state: state.clone(), at };
    run(&fs, &state, Job::Delete, &["/a".into(), "/solo.cia".into()], "", Reach::Anywhere);
    assert!(root.join("a/one.bin").exists() && root.join("a/deep/two.txt").exists());
    assert!(
        !root.join("solo.cia").exists() && last(&state).ends_with("DELETE 2 items: 1 not deleted"),
        "{}",
        last(&state)
    );
    assert!(matches!(ended(&state), JobEnd::Failed(fault) if fault.failure == Failure::AccessDenied));
    assert_eq!(undo::entries(&fs, &state).unwrap()[0].items.len(), 1);
}

#[test]
fn a_rename_in_letter_case_alone_does_not_wait_for_itself() {
    let (_, _, state) = card("respelled-hold");
    assert!(hold_move(&state, "/Straße", "/STRASSE").is_ok() && hold_move(&state, "/a", "/b").is_ok());
}

#[test]
fn nothing_an_upload_is_writing_is_deleted_moved_or_replaced() {
    let (root, fs, state) = card("uploading");
    let running = |job: Job, source: &str, target: &str| {
        let sources = vec![source.to_string()];
        run_as(begin(&state, job, &sources, Reach::Anywhere), &fs, &state, job, &sources, target, OnClash::Replace);
        matches!(ended(&state), JobEnd::Failed(fault) if fault.failure == Failure::UploadRunning)
    };
    let upload = state.claim("/a/deep/song.mp3", None, false).unwrap();
    assert!(running(Job::Delete, "/a", "") && running(Job::Move, "/a", "/dest"));
    assert!(root.join("a/deep/two.txt").exists() && !root.join("dest/a").exists());
    drop(upload);
    let _upload = state.claim("/dest/solo.cia", None, false).unwrap();
    assert!(running(Job::Copy, "/solo.cia", "/dest") && running(Job::Move, "/solo.cia", "/dest"));
    assert!(!root.join("dest/solo.cia").exists() && root.join("solo.cia").exists());
    assert!(!running(Job::Move, "/a", "/dest") && root.join("dest/a/one.bin").exists());
    // A folder that would go with the old it replaces.
    std::fs::create_dir(root.join("dest/a/a")).unwrap();
    assert!(!running(Job::Move, "/dest/a/a", "/dest"));
    assert!(root.join("dest/a/a").exists() && has_line(&state, "MOVE a: exists already"));
}

#[test]
fn moves_and_renames_on_the_card_are_moved_back() {
    let (root, fs, state) = card("moved-back");
    run(&fs, &state, Job::Move, &["/a".into(), "/solo.cia".into()], "/dest", Reach::Anywhere);
    let Some(state::Finished::Job(done)) = state.finished().pop() else { panic!("a finished job") };
    assert!(root.join("dest/a/one.bin").exists() && !root.join("3ds/kgb/undo/1").exists());
    undo::restore(&fs, &state, done.undo.unwrap()).unwrap();
    assert!(root.join("a/one.bin").exists() && root.join("solo.cia").exists() && !root.join("dest/a").exists());
    fs.rename("/solo.cia", "/renamed.cia").unwrap();
    note_renames(&fs, &state, &[("/solo.cia".into(), "/renamed.cia".into())]);
    let Some(state::Finished::Job(renamed)) = state.finished().pop() else { panic!("a finished job") };
    assert_eq!(renamed.job.title(lang::Language::DEFAULT.locale()), "Rename solo.cia");
    undo::restore(&fs, &state, renamed.undo.unwrap()).unwrap();
    assert_eq!(std::fs::read(root.join("solo.cia")).unwrap(), b"solo");
}

#[test]
fn moves_with_clashes_and_deletes_record_exact_paths() {
    let (root, fs, state) = card("move-delete-paths");
    std::fs::write(root.join("one.bin"), b"1").unwrap();
    std::fs::write(root.join("two.bin"), b"2").unwrap();
    std::fs::write(root.join("dest/one.bin"), b"old-one").unwrap();
    std::fs::write(root.join("dest/two.bin"), b"old-two").unwrap();

    // Move with OnClash::Replace records source and replaced destination.
    let replace_src = vec!["/one.bin".into()];
    let active = begin(&state, Job::Move, &replace_src, Reach::Anywhere);
    run_as(active, &fs, &state, Job::Move, &replace_src, "/dest", OnClash::Replace);
    let Some(state::Finished::Job(replaced)) = state.finished().pop() else { panic!("finished move") };
    assert_eq!(replaced.moved, [("/one.bin".into(), "/dest/one.bin".into())]);
    assert!(replaced.deleted.is_empty());

    // Move with OnClash::Rename records source and renamed beside destination.
    let rename_src = vec!["/two.bin".into(), "/solo.cia".into()];
    let active = begin(&state, Job::Move, &rename_src, Reach::Anywhere);
    run_as(active, &fs, &state, Job::Move, &rename_src, "/dest", OnClash::Rename);
    let Some(state::Finished::Job(renamed)) = state.finished().pop() else { panic!("finished move") };
    assert_eq!(
        renamed.moved,
        [("/two.bin".into(), "/dest/two (2).bin".into()), ("/solo.cia".into(), "/dest/solo.cia".into())]
    );

    // Multi-item Delete records only paths that succeeded.
    run(&fs, &state, Job::Delete, &["/dest/one.bin".into(), "/nope.bin".into(), "/a".into()], "", Reach::Anywhere);
    let Some(state::Finished::Job(deleted)) = state.finished().pop() else { panic!("finished delete") };
    assert_eq!(deleted.deleted, [("/dest/one.bin".into(), false), ("/a".into(), true)]);
}

#[test]
fn deletes_record_authoritative_folder_flags_for_dot_named_dirs_and_files() {
    let (root, fs, state) = card("delete-folder-flags");
    std::fs::create_dir_all(root.join("R.E.M.")).unwrap();
    std::fs::write(root.join("R.E.M./song.wav"), b"wav").unwrap();
    std::fs::create_dir_all(root.join("Vol. 1")).unwrap();
    std::fs::write(root.join("notes.txt"), b"txt").unwrap();

    // Undo-kept delete records dot folder and file flags.
    run(&fs, &state, Job::Delete, &["/R.E.M.".into(), "/notes.txt".into()], "", Reach::Anywhere);
    let Some(state::Finished::Job(kept)) = state.finished().pop() else { panic!("finished delete") };
    assert_eq!(kept.deleted, [("/R.E.M.".into(), true), ("/notes.txt".into(), false)]);

    // Direct delete without undo records dot folder flag accurately.
    let peer = IpAddr::from([127, 0, 0, 1]);
    let active = begin_for(&state, peer, Kind::Delete, "/Vol. 1", true);
    delete(&fs, None, &state, "/Vol. 1", &active.transfer).unwrap();
    active.end(JobEnd::Done);
    let Some(state::Finished::Job(erased)) = state.finished().pop() else { panic!("finished erase") };
    assert_eq!(erased.deleted, [("/Vol. 1".into(), true)]);
}

#[test]
fn no_job_takes_the_settings_file_or_its_folder_anywhere_but_a_delete_may() {
    let (root, fs, state) = card("settings");
    let settings = crate::storage::SETTINGS_FILE;
    card::ensure_dirs(&fs, paths::parent(settings)).unwrap();
    card::write_whole(&fs, settings, b"app_password=kmtprvxehwqabzcn\n").unwrap();
    let refused = |job: Job, source: &str| {
        run(&fs, &state, job, &["/solo.cia".into(), source.into()], "/dest", Reach::Anywhere);
        matches!(state.finished().last(), Some(state::Finished::Job(ended))
            if matches!(&ended.end, JobEnd::Failed(fault) if fault.failure == Failure::SettingsUnreadable))
    };
    for source in [settings, paths::parent(settings), "/3ds"] {
        assert!(refused(Job::Copy, source) && refused(Job::Move, source), "{source}");
    }
    assert!(count(&fs, "/dest", 9).unwrap() == 0 && root.join("solo.cia").exists(), "nothing beside it either");
    run(&fs, &state, Job::Delete, &[settings.into()], "", Reach::Anywhere);
    assert!(fs.stat(settings).is_err());
}
