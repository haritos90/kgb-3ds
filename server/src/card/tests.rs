mod kept;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::*;
use crate::config::Settings;
use crate::files::tripwire::{Op, Snag};
use crate::host::HostFs;
use crate::lock::LockExt;
use crate::state::State;

/// A name of 255 units, Latin and not.
fn long_names() -> [String; 2] {
    ["x".repeat(255), "\u{6f22}".repeat(255)]
}

#[test]
fn a_digest_is_short_ascii_and_the_same_in_any_ascii_case() {
    let [latin, wide] = long_names();
    for name in [latin.as_str(), &wide, "a"] {
        let made = digest(name);
        assert!(is_digest(&made) && made.is_ascii() && made.len() == 1 + 2 * DIGEST_BYTES, "{made}");
    }
    assert_eq!(digest(&latin.to_uppercase()), digest(&latin));
    assert_ne!(digest(&format!("{}y", &latin[..254])), digest(&latin));
    let near = [format!("~{}", "g".repeat(32)), format!("~{}", "0".repeat(31)), format!("~{}", "0".repeat(33))];
    for name in near.iter().map(String::as_str).chain(["~", "0123", &"0".repeat(33)]) {
        assert!(!is_digest(name), "{name}");
    }
}

#[test]
fn each_mark_has_a_bounded_form_that_keeps_it() {
    for name in long_names() {
        let path = paths::join("/d", &name);
        let bounded = Wrap::ALL.map(|wrap| wrap.forms(&path)[1].clone());
        for (wrap, made) in Wrap::ALL.iter().zip(&bounded) {
            let (before, after) = wrap.marks();
            assert_eq!(wrap.forms(&path)[0], paths::join("/d", &format!("{before}{name}{after}")));
            let made = made.strip_prefix("/d/").unwrap_or_default();
            let stand_in = made.strip_prefix(before).and_then(|rest| rest.strip_suffix(after));
            assert!(paths::is_valid_name(made) && stand_in.is_some_and(is_digest), "{made}");
        }
        assert!(bounded.iter().all(|made| bounded.iter().filter(|other| paths::is_same(made, other)).count() == 1));
    }
}

#[test]
fn a_bounded_leftover_of_a_file_is_left_by_it_alone() {
    let [latin, wide] = long_names();
    for name in [latin.as_str(), &wide, "settings.ini"] {
        let file = paths::join("/3ds/kgb", name);
        for wrap in [Wrap::Part, Wrap::Aside] {
            assert!(wrap.forms(&file).iter().all(|left| is_left_by(&left.to_uppercase(), &file)), "{wrap:?}");
        }
        let others = [Wrap::Spare.forms(&file)[1].clone(), Wrap::Part.forms(&paths::join("/3ds", name))[1].clone()];
        assert!(others.iter().all(|left| !is_left_by(left, &file)), "{name}");
    }
}

/// Both heads before one tail, the shorter name 251 units.
fn pair(one: &str, other: &str) -> [String; 2] {
    let tail = "x".repeat(251 - paths::units(one).min(paths::units(other)));
    [one, other].map(|head| paths::join("/d", &format!("{head}{tail}")))
}

#[test]
fn spares_keep_apart_names_a_card_may_hold_apart() {
    // Unit counts differ: no card takes these for one name.
    let unequal = [("Stra\u{df}e", "STRASSE"), ("\u{fb01}le", "FILE"), ("\u{130}", "i\u{307}")];
    // One unit each: whether they meet is the card's question.
    let equal = [("\u{212a}", "k"), ("\u{131}", "i"), ("\u{10d0}", "\u{1c90}"), ("\u{17f}", "s"), ("\u{e9}", "\u{c9}")];
    for (one, other) in unequal.iter().chain(&equal) {
        let [one, other] = pair(one, other);
        assert!(paths::is_valid_name(paths::name(&one)) && paths::is_valid_name(paths::name(&other)));
        for wrap in Wrap::ALL {
            assert_ne!(wrap.around(&one), wrap.around(&other), "{wrap:?}: {one}");
        }
    }
    // Every card takes ASCII letters in either case for one.
    let [lower, upper] = pair("name", "NAME");
    assert!(Wrap::ALL.into_iter().all(|wrap| paths::is_same(&wrap.around(&lower), &wrap.around(&upper))));
}

#[test]
fn each_form_turns_bounded_exactly_past_255_units() {
    // Units each mark adds, in `Wrap::ALL`'s order.
    let added = [9, 10, 9, 11, 10, 5, 6];
    for letter in ["x", "\u{436}", "\u{1f600}"] {
        let width = paths::units(letter);
        for (wrap, add) in Wrap::ALL.into_iter().zip(added) {
            for units in (230..=255).filter(|units| units % width == 0) {
                let path = paths::join("/d", &letter.repeat(units / width));
                let made = wrap.around(&path);
                let name = paths::name(&made);
                assert!(paths::is_valid_name(name), "{wrap:?} {units}");
                let is_marked = name.contains(&letter.repeat(units / width));
                assert_eq!(is_marked, units + add <= 255, "{wrap:?} {units} {letter}");
            }
        }
    }
}

#[test]
fn around_makes_the_form_forms_lists_for_its_length() {
    for units in [1, 240, 244, 246, 247, 249, 250, 251, 255] {
        let path = paths::join("/d", &"x".repeat(units));
        for wrap in Wrap::ALL {
            let [marked, bounded] = wrap.forms(&path);
            let expected = if paths::fits(paths::name(&marked)) { marked } else { bounded };
            assert_eq!(wrap.around(&path), expected, "{wrap:?} {units}");
        }
    }
}

#[test]
fn respell_notes_a_bounded_stepping_stone_before_its_first_rename() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/card-respell");
    let _ = std::fs::remove_dir_all(&root);
    let fs = HostFs::new(&root).unwrap().with_card_names();
    let from = paths::join("/", &format!("{}.bin", "x".repeat(251)));
    let to = from.to_uppercase();
    let stone = Wrap::Respell.around(&from);
    fs.create(&from, None).unwrap().finish().unwrap();
    let order = Arc::new(Mutex::new(Vec::new()));
    let seen = order.clone();
    let snag = Snag {
        inner: fs,
        state: State::new(Settings::default()),
        at: Box::new(move |op| {
            if let Op::Rename(source, target) = op {
                seen.locked().push(format!("rename:{source}->{target}"));
            }
            None
        }),
    };
    respell(&snag, &from, &to, |spare| order.locked().push(format!("note:{spare}"))).unwrap();
    assert_eq!(
        *order.locked(),
        [format!("note:{stone}"), format!("rename:{from}->{stone}"), format!("rename:{stone}->{to}")]
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_kept_file_is_read_after_a_save_stopped_between_its_renames() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/card-read-kept");
    let _ = std::fs::remove_dir_all(&root);
    let fs = HostFs::new(&root).unwrap();
    let missing = |fs: &HostFs| read_kept(fs, "/kept", 8).unwrap_err().kind() == io::ErrorKind::NotFound;
    assert!(missing(&fs));
    write_whole(&fs, "/kept", b"old").unwrap();
    write_part(&fs, "/kept", &[b"new"]).unwrap();
    fs.rename("/kept", &aside_path("/kept")).unwrap();
    assert_eq!(read_kept(&fs, "/kept", 8).unwrap(), b"old");
    assert!(metadata(&fs, &aside_path("/kept")).unwrap().is_none());

    // Removed with what an earlier save left aside.
    write_whole(&fs, &aside_path("/kept"), b"older").unwrap();
    remove_kept(&fs, "/kept").unwrap();
    assert!(missing(&fs));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn nothing_is_put_back_while_a_save_renames() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/card-swap-alone");
    let _ = std::fs::remove_dir_all(&root);
    let renames = Arc::new(Mutex::new(Vec::new()));
    let seen = renames.clone();
    let snag = Snag {
        inner: HostFs::new(&root).unwrap(),
        state: State::new(Settings::default()),
        at: Box::new(move |op| {
            if matches!(op, Op::Rename(..)) {
                seen.locked().push(SWAPPING.try_lock().is_err());
            }
            None
        }),
    };
    write_whole(&snag, "/kept", b"old").unwrap();
    write_whole(&snag, "/kept", b"new").unwrap();
    assert_eq!(*renames.locked(), [true; 3]);
    let _ = std::fs::remove_dir_all(&root);
}

struct RaceMkdirFs {
    inner: HostFs,
    makes_file: bool,
}

impl Fs for RaceMkdirFs {
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }

    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn crate::platform::FileWrite>> {
        self.inner.create(path, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn crate::platform::FileWrite>> {
        self.inner.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        if self.makes_file {
            self.inner.create(path, None)?.finish()?;
        } else {
            self.inner.mkdir(path)?;
        }
        Err(io::Error::from(io::ErrorKind::AlreadyExists))
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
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
fn ensure_dir_accepts_a_concurrent_folder_and_refuses_a_concurrent_file() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/card-ensure-race");
    let _ = std::fs::remove_dir_all(&root);
    let raced_folder = RaceMkdirFs { inner: HostFs::new(&root).unwrap(), makes_file: false };
    assert!(ensure_dir(&raced_folder, "/3ds").is_ok());
    assert!(root.join("3ds").is_dir());

    let raced_file = RaceMkdirFs { inner: HostFs::new(&root).unwrap(), makes_file: true };
    let error = ensure_dir(&raced_file, "/taken").unwrap_err();
    assert_eq!((error.kind(), Failure::of_io(&error)), (io::ErrorKind::AlreadyExists, Failure::Exists));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_name_is_missing_only_when_neither_open_failed_otherwise() {
    use io::ErrorKind::{NotFound, Other, PermissionDenied};
    let told = |file: io::ErrorKind, folder: io::ErrorKind| opens_as_neither(file.into(), folder.into()).kind();
    assert_eq!(told(NotFound, NotFound), NotFound);
    assert_eq!([told(Other, NotFound), told(NotFound, Other)], [Other; 2]);
    assert_eq!(told(PermissionDenied, Other), PermissionDenied);
}
