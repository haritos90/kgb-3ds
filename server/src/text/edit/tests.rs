mod cut;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::card::dirs;
use crate::config::Settings;
use crate::files::tripwire::{Act, Moment, Op, Snag};
use crate::host::HostFs;

const PATH: &str = "/games/pixel/config.ini";
/// A config: byte order mark, CRLF lines, no last end.
const OLD: &[u8] = b"\xEF\xBB\xBFscale = 2\r\nfilter = sharp\r\nshow_fps = true";

/// A card in the build folder, with `bytes` at `PATH`.
fn card(name: &str, bytes: &[u8]) -> (PathBuf, HostFs, Arc<State>) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/edit-unit").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("games/pixel")).unwrap();
    std::fs::write(root.join(&PATH[1..]), bytes).unwrap();
    let fs = HostFs::new(&root).unwrap();
    (root, fs, State::new(Settings::default()))
}

fn read(root: &std::path::Path, path: &str) -> Vec<u8> {
    std::fs::read(root.join(&path[1..])).unwrap()
}

fn draft<'a>(opened: &'a Opened, text: &'a str) -> Draft<'a> {
    Draft { path: PATH, text, has_bom: opened.has_bom, seen: opened.seen, reach: Reach::Anywhere }
}

fn last_line(state: &State) -> String {
    let text = |line: &crate::state::Line| line.text(lang::Language::DEFAULT.locale());
    state.with_log_since(0, |mut fresh| fresh.lines.next_back().map_or_default(text))
}

#[test]
fn a_file_opened_and_saved_untouched_keeps_every_byte() {
    let found: [&[u8]; 7] = [
        b"",
        b"\xEF\xBB\xBF",
        b"a = 1\n",
        b"a = 1\r\nb = 2\r\n",
        b"mixed\r\nends\nno last end",
        b"\xEF\xBB\xBF{\r\n\t\"name\": \"Caf\xC3\xA9\"\r\n}",
        "decomposed = Cafe\u{301}\n\u{1F468}\u{200D}\u{1F469}\n".as_bytes(),
    ];
    for (i, bytes) in found.into_iter().enumerate() {
        let (root, fs, state) = card(&format!("untouched-{i}"), bytes);
        let opened = open(&fs, &state, PATH).unwrap();
        assert_eq!(opened.has_bom, bytes.starts_with(BYTE_ORDER_MARK));
        let saved = save(&fs, &state, &draft(&opened, &opened.text), Over::Unchanged).unwrap();
        assert!(matches!(saved, Saved::Done { undo: Some(_), .. }), "{saved:?}");
        assert_eq!(read(&root, PATH), bytes, "{i}");
        assert_eq!(last_line(&state), format!("SAVE {PATH}"));
    }
}

#[test]
fn a_save_puts_the_old_version_in_the_undo_space_and_undo_brings_it_back() {
    let (root, fs, state) = card("undo", OLD);
    let opened = open(&fs, &state, PATH).unwrap();
    assert_eq!(opened.text, "scale = 2\r\nfilter = sharp\r\nshow_fps = true");
    let edited = opened.text.replace("true", "false");
    let Saved::Done { undo: Some(id), seen } = save(&fs, &state, &draft(&opened, &edited), Over::Unchanged).unwrap()
    else {
        panic!("kept")
    };
    assert_eq!(read(&root, PATH), [BYTE_ORDER_MARK, edited.as_bytes()].concat());
    assert_eq!(seen.size, read(&root, PATH).len() as u64);
    assert_eq!(read(&root, &format!("{}/{id}/0", dirs::UNDO)), OLD);
    let Some(crate::state::Finished::Job(done)) = state.finished().pop() else { panic!("a finished job") };
    assert_eq!((done.job.kind, done.undo), (Kind::Replace, Some(id)));
    undo::restore(&fs, &state, id).unwrap();
    assert_eq!(read(&root, PATH), OLD);
}

#[test]
fn without_undo_space_the_old_version_goes_and_the_save_says_so() {
    let (root, fs, state) = card("unkept", OLD);
    state.set_settings(Settings { undo_space: crate::config::UndoSpace::OFF, ..Settings::default() });
    assert!(!keeps_old(&state, PATH));
    let opened = open(&fs, &state, PATH).unwrap();
    let saved = save(&fs, &state, &draft(&opened, "scale = 3"), Over::Unchanged).unwrap();
    assert!(matches!(saved, Saved::Done { undo: None, .. }), "{saved:?}");
    assert_eq!(read(&root, PATH), [BYTE_ORDER_MARK, b"scale = 3"].concat());
    assert!(!root.join(dirs::UNDO.trim_start_matches('/')).exists());
}

#[test]
fn a_persons_own_part_file_stays_beside_an_edit() {
    let (root, fs, state) = card("own-part", OLD);
    let own = root.join("games/pixel/config.ini.part");
    std::fs::write(&own, b"a download").unwrap();
    let opened = open(&fs, &state, PATH).unwrap();
    assert!(save(&fs, &state, &draft(&opened, "mine"), Over::Unchanged).is_ok());
    assert_eq!(std::fs::read(&own).unwrap(), b"a download");
    // A save that fails removes only what it wrote.
    let opened = open(&fs, &state, PATH).unwrap();
    let full: Moment = Box::new(|op| matches!(op, Op::Rename(..)).then_some(Act::Fail));
    let snag = Snag { inner: fs, state: state.clone(), at: full };
    assert!(save(&snag, &state, &draft(&opened, "again"), Over::Unchanged).is_err());
    assert_eq!(std::fs::read(&own).unwrap(), b"a download");
    assert!(!root.join("games/pixel/config.ini.kgb-part").exists());
}

#[test]
fn a_folder_in_the_part_files_place_stops_the_save_and_is_left() {
    let (root, fs, state) = card("part-folder", OLD);
    let opened = open(&fs, &state, PATH).unwrap();
    let part = root.join("games/pixel/config.ini.kgb-part");
    std::fs::create_dir(&part).unwrap();
    assert!(save(&fs, &state, &draft(&opened, "mine"), Over::Unchanged).is_err());
    assert!(part.is_dir(), "a folder is not the save's to remove");
    assert_eq!(read(&root, PATH), OLD);
}

#[test]
fn a_file_changed_meanwhile_is_written_only_when_told_to_replace() {
    let (root, fs, state) = card("changed", OLD);
    let opened = open(&fs, &state, PATH).unwrap();
    std::fs::write(root.join(&PATH[1..]), b"scale = 4\n").unwrap();
    let saved = save(&fs, &state, &draft(&opened, "mine"), Over::Unchanged).unwrap();
    assert!(matches!(saved, Saved::Changed { mtime: Some(_) }), "{saved:?}");
    assert_eq!(read(&root, PATH), b"scale = 4\n");
    assert!(!root.join("games/pixel/config.ini.kgb-part").exists());
    let Saved::Done { undo: Some(id), .. } = save(&fs, &state, &draft(&opened, "mine"), Over::Changed).unwrap() else {
        panic!("replaced")
    };
    assert_eq!(read(&root, PATH), [BYTE_ORDER_MARK, b"mine"].concat());
    undo::restore(&fs, &state, id).unwrap();
    assert_eq!(read(&root, PATH), b"scale = 4\n");
}

#[test]
fn a_new_time_of_the_same_size_counts_as_changed() {
    let (root, fs, state) = card("touched", OLD);
    let opened = open(&fs, &state, PATH).unwrap();
    let file = std::fs::File::options().write(true).open(root.join(&PATH[1..])).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(120);
    file.set_modified(later).unwrap();
    let saved = save(&fs, &state, &draft(&opened, "mine"), Over::Unchanged).unwrap();
    assert!(matches!(saved, Saved::Changed { .. }), "{saved:?}");
    assert_eq!(read(&root, PATH), OLD);
}

#[test]
fn expected_bytes_refuse_a_same_size_same_time_change() {
    let other = b"\xEF\xBB\xBFscale = 9\r\nfilter = sharp\r\nshow_fps = true";
    assert_eq!(OLD.len(), other.len());
    let (root, fs, state) = card("expected", OLD);
    let opened = open(&fs, &state, PATH).unwrap();
    let full = root.join(&PATH[1..]);
    let mtime = std::fs::metadata(&full).unwrap().modified().unwrap();
    std::fs::write(&full, other).unwrap();
    std::fs::File::options().write(true).open(&full).unwrap().set_modified(mtime).unwrap();
    let saved = save(&fs, &state, &draft(&opened, "mine"), Over::Expected(OLD)).unwrap();
    assert!(matches!(saved, Saved::Changed { .. }), "{saved:?}");
    assert_eq!(read(&root, PATH), other);
    let saved = save(&fs, &state, &draft(&opened, "mine"), Over::Expected(other)).unwrap();
    assert!(matches!(saved, Saved::Done { .. }), "{saved:?}");
    assert_eq!(read(&root, PATH), [BYTE_ORDER_MARK, b"mine"].concat());
}

#[test]
fn a_file_deleted_meanwhile_is_a_cause_and_nothing_is_made() {
    let (root, fs, state) = card("deleted", OLD);
    let opened = open(&fs, &state, PATH).unwrap();
    std::fs::remove_file(root.join(&PATH[1..])).unwrap();
    for over in [Over::Unchanged, Over::Changed] {
        let failed = save(&fs, &state, &draft(&opened, "mine"), over).unwrap_err();
        assert_eq!(failed.failure, Failure::NotFound);
    }
    assert_eq!(std::fs::read_dir(root.join("games/pixel")).unwrap().count(), 0);
}

#[test]
fn files_that_cannot_be_edited_are_refused_each_for_its_cause() {
    let (root, fs, state) = card("refused", b"");
    let write = |path: &str, bytes: &[u8]| {
        let at = root.join(&path[1..]);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, bytes).unwrap();
    };
    let cap = usize::try_from(EDIT_CAP_BYTES).unwrap();
    write("/games/big.txt", &vec![b'a'; cap + 1]);
    write("/games/full.txt", &vec![b'a'; cap]);
    write("/games/latin1.ini", b"name = Caf\xE9\n");
    write("/games/nul.cfg", b"key = a\0b\n");
    write(storage::SETTINGS_FILE, b"pin = 1234\n");
    write(storage::TITLES_FILE, b"titles\n");
    write(&format!("{}/3/0", dirs::UNDO), b"kept = 1\n");
    let refused = |path: &str| match open(&fs, &state, path) {
        Err(NotOpened::Refused(refusal)) => Some(refusal),
        _ => None,
    };
    assert_eq!(refused("/games/big.txt"), Some(Refusal::TooLarge));
    assert!(open(&fs, &state, "/games/full.txt").is_ok_and(|opened| opened.text.len() == cap));
    assert_eq!(refused("/games/latin1.ini"), Some(Refusal::NotText));
    assert_eq!(refused("/games/nul.cfg"), Some(Refusal::NotText));
    assert_eq!(refused(storage::SETTINGS_FILE), Some(Refusal::OwnSettings));
    assert_eq!(refused(storage::TITLES_FILE), Some(Refusal::OwnFile));
    assert_eq!(refused(&format!("{}/3/0", dirs::UNDO)), Some(Refusal::UndoSpace));
    assert_eq!(refused("/:ctrnand/rw/luma/config.ini"), Some(Refusal::NandOff));
    let failed = |path: &str| match open(&fs, &state, path) {
        Err(NotOpened::Failed(fault)) => Some(fault.failure),
        _ => None,
    };
    assert_eq!(failed("/games/gone.ini"), Some(Failure::NotFound));
    assert_eq!(failed("/games"), Some(Failure::NotAFile));
    assert_eq!(failed("/:gamecard/rom/config.ini"), Some(Failure::GameCardReadOnly));
}

#[test]
fn a_save_is_refused_where_opening_is_and_past_the_cap() {
    let (root, fs, state) = card("save-refused", OLD);
    let opened = open(&fs, &state, PATH).unwrap();
    let kept = format!("{}/1/0", dirs::UNDO);
    let on = |path| Draft { path, ..draft(&opened, "x") };
    let failure = |draft: Draft| save(&fs, &state, &draft, Over::Changed).unwrap_err().failure;
    assert_eq!(failure(on(storage::SETTINGS_FILE)), Failure::KeptReadOnly);
    assert_eq!(failure(on(&kept)), Failure::UndoPrivate);
    assert_eq!(failure(on("/:ctrnand/rw/luma/config.ini")), Failure::NandOff);
    let long = "a".repeat(opened.most_text() + 1);
    assert_eq!(opened.most_text(), usize::try_from(EDIT_CAP_BYTES).unwrap() - BYTE_ORDER_MARK.len());
    assert_eq!(failure(draft(&opened, &long)), Failure::TooLarge);
    assert_eq!(read(&root, PATH), OLD);
}

#[test]
fn a_save_waits_for_an_upload_or_job_on_the_file() {
    let (root, fs, state) = card("busy", OLD);
    let opened = open(&fs, &state, PATH).unwrap();
    let claim = state.claim(PATH, None, false).unwrap();
    assert!(is_busy(&state, PATH));
    let failed = save(&fs, &state, &draft(&opened, "mine"), Over::Changed).unwrap_err();
    assert_eq!(failed.failure, Failure::UploadRunning);
    drop(claim);
    let job = state.begin(Job::new(Kind::Move, Subject::Path("/games/pixel".into())), 0, Reach::Anywhere);
    assert!(is_busy(&state, PATH) && !is_busy(&state, "/games/other.ini"));
    let failed = save(&fs, &state, &draft(&opened, "mine"), Over::Changed).unwrap_err();
    assert_eq!(failed.failure, Failure::TransfersRunning);
    job.end(crate::state::JobEnd::Done);
    assert!(!is_busy(&state, PATH));
    assert_eq!(read(&root, PATH), OLD);
}

#[test]
fn a_save_never_lands_in_the_undo_space() {
    let (root, fs, state) = card("undo-save", OLD);
    let opened = open(&fs, &state, PATH).unwrap();
    let kept = format!("{}/4/0.ini", dirs::UNDO);
    std::fs::create_dir_all(root.join(&dirs::UNDO[1..]).join("4")).unwrap();
    std::fs::write(root.join(&kept[1..]), OLD).unwrap();
    let draft = Draft { path: &kept, text: "scale = 3", ..draft(&opened, "") };
    let refused = save(&fs, &state, &draft, Over::Changed).map(|_| ()).map_err(|fault| fault.failure);
    assert_eq!(refused, Err(Failure::UndoPrivate));
    assert_eq!(read(&root, &kept), OLD);
}

#[test]
fn a_save_s_row_says_who_may_cancel_it() {
    for reach in [Reach::Console, Reach::Anywhere] {
        let (_, inner, state) = card("reach", OLD);
        // Rows seen as files are made, and those agreeing.
        let counts = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
        let (watched, seen) = (state.clone(), counts.clone());
        let at: Moment = Box::new(move |op| {
            if matches!(op, Op::Create(_)) {
                for row in watched.transfers() {
                    seen.0.fetch_add(1, Ordering::Relaxed);
                    if row.is_console_only() == (reach == Reach::Console) {
                        seen.1.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            None
        });
        let fs = Snag { inner, state: state.clone(), at };
        let opened = open(&fs, &state, PATH).unwrap();
        let saved = save(&fs, &state, &Draft { reach, ..draft(&opened, "scale = 3") }, Over::Unchanged);
        assert!(matches!(saved, Ok(Saved::Done { .. })), "{saved:?}");
        let (rows, agreeing) = (counts.0.load(Ordering::Relaxed), counts.1.load(Ordering::Relaxed));
        assert!(rows > 0 && rows == agreeing, "{reach:?}: {agreeing} of {rows}");
    }
}

#[test]
fn a_file_of_255_units_saves_over_and_leaves_no_part() {
    for letter in ['x', '\u{436}'] {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/edit-unit").join(format!("long-{letter}"));
        let _ = std::fs::remove_dir_all(&root);
        let (fs, state) = (HostFs::new(&root).unwrap().with_card_names(), State::new(Settings::default()));
        let path = format!("/{}.ini", String::from(letter).repeat(251));
        card::write_whole(&fs, &path, b"a = 1").unwrap();
        let opened = open(&fs, &state, &path).unwrap();
        let draft = Draft { path: &path, text: "a = 2", has_bom: false, seen: opened.seen, reach: Reach::Anywhere };
        assert!(matches!(save(&fs, &state, &draft, Over::Unchanged), Ok(Saved::Done { undo: Some(_), .. })));
        assert_eq!(card::read_capped(&fs, &path, 64).unwrap(), b"a = 2");
        let mut names = Vec::new();
        fs.list("/", &mut |entry| {
            names.push(entry.name);
            true
        })
        .unwrap();
        names.sort();
        assert_eq!(names, ["3ds", &path[1..]]);
    }
}

#[test]
fn a_save_whose_aside_cannot_exist_is_refused_before_writing() {
    let (root, _, _) = card("tight", OLD);
    // Its part fits 30 units; its set-aside does not.
    let part = card::part_path(PATH);
    let at: Moment = Box::new(move |op| (op == Op::Create(&part)).then_some(Act::Fail));
    let state = State::new(Settings { undo_space: crate::config::UndoSpace::OFF, ..Settings::default() });
    let fs = Snag { inner: HostFs::new(&root).unwrap().with_path_units(30), state: state.clone(), at };
    let opened = open(&fs, &state, PATH).unwrap();
    let saved = save(&fs, &state, &draft(&opened, "scale = 3"), Over::Unchanged);
    assert!(matches!(&saved, Err(fault) if fault.failure == Failure::PathTooLong), "{saved:?}");
    assert_eq!(read(&root, PATH), OLD);
}
