//! Exports from a title in memory to a host folder.

use std::path::PathBuf;
use std::sync::Mutex;

use super::*;
use crate::config::Settings;
use crate::files::tripwire::{Act, Moment, Op, Snag};
use crate::host::HostFs;
use crate::platform::Title;
use crate::state::{Finished, State};

const GAME: u64 = 0x0004_0000_0012_6300;
const ICON: &[u8] = b"SMDH icon bytes";
const CODE: &[u8] = b"code segment";
const BANNER: &[u8] = b"CBMD banner";
const LOGO: &[u8] = b"darc logo";

/// A title holding some ExeFS files; sizes may be claimed.
struct Shelf {
    files: Vec<(ExefsPart, Vec<u8>)>,
    /// A size reported in place of a file's own.
    claimed: Option<(ExefsPart, u64)>,
    /// Each file asked for, with the media asked on.
    asked: Mutex<Vec<(ExefsPart, Media)>>,
}

impl Shelf {
    fn holding(parts: &[ExefsPart]) -> Shelf {
        let bytes = |part: &ExefsPart| match part {
            ExefsPart::Code => CODE,
            ExefsPart::Icon => ICON,
            ExefsPart::Banner => BANNER,
            ExefsPart::Logo => LOGO,
        };
        let files = parts.iter().map(|part| (*part, bytes(part).to_vec())).collect();
        Shelf { files, claimed: None, asked: Mutex::default() }
    }
}

/// A file in memory, its size as claimed.
struct Held {
    bytes: Vec<u8>,
    size: u64,
}

impl FileRead for Held {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        assert_eq!((offset, buffer.len() as u64), (0, self.size), "one whole read");
        buffer.copy_from_slice(&self.bytes);
        Ok(self.bytes.len())
    }
}

impl Titles for Shelf {
    fn own_title(&self) -> Option<(u64, Media)> {
        None
    }

    fn titles(&self, _names: bool) -> io::Result<Vec<Title>> {
        Ok(Vec::new())
    }

    fn delete_title(&self, _id: u64, _media: Media) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn open_exefs(&self, title: u64, media: Media, part: ExefsPart) -> io::Result<Box<dyn FileRead>> {
        assert_eq!(title, GAME);
        self.asked.locked().push((part, media));
        let (_, bytes) = self.files.iter().find(|(held, _)| *held == part).ok_or(io::ErrorKind::NotFound)?;
        let claimed = self.claimed.filter(|(held, _)| *held == part).map(|(_, size)| size);
        Ok(Box::new(Held { size: claimed.unwrap_or(bytes.len() as u64), bytes: bytes.clone() }))
    }
}

struct Bench {
    root: PathBuf,
    sd: HostFs,
    state: Arc<State>,
}

fn bench(name: &str) -> Bench {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/export-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    Bench { sd: HostFs::new(&root).unwrap(), root, state: State::new(Settings::default()) }
}

fn game(media: Media) -> Source {
    Source { id: GAME, media, name: "Harbor Lights 3D".into() }
}

const ICON_ONLY: Wanted = Wanted { icon: true, exefs: false };
const BOTH: Wanted = Wanted { icon: true, exefs: true };

impl Bench {
    fn export(&self, shelf: &Shelf, wanted: Wanted) -> io::Result<u64> {
        export(shelf, &self.sd, &self.state, &game(Media::Sd), wanted)
    }

    /// Entries of the export folder with their bytes, sorted.
    fn exported(&self) -> Vec<(String, Vec<u8>)> {
        let at = self.root.join(folder(GAME).trim_start_matches('/'));
        let Ok(entries) = std::fs::read_dir(&at) else { return Vec::new() };
        let named = |path: PathBuf| (path.file_name().unwrap().to_string_lossy().into_owned(), path);
        let mut found: Vec<(String, Vec<u8>)> = entries
            .map(|entry| named(entry.unwrap().path()))
            .map(|(name, path)| (name, std::fs::read(&path).unwrap_or_default()))
            .collect();
        found.sort();
        found
    }

    fn ended(&self) -> Vec<JobEnd> {
        let job = |finished: Finished| match finished {
            Finished::Job(job) if job.job.kind == Kind::Export => Some(job.end),
            _ => None,
        };
        self.state.finished().into_iter().filter_map(job).collect()
    }

    fn logged(&self) -> Vec<String> {
        self.state
            .with_log_since(0, |fresh| fresh.lines.map(|line| line.text(lang::Language::DEFAULT.locale())).collect())
    }
}

fn file(name: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    (name.to_string(), bytes.to_vec())
}

#[test]
fn the_icon_lands_as_smdh_in_a_folder_named_by_the_title_id() {
    let bench = bench("icon");
    let shelf = Shelf::holding(&ExefsPart::ALL);
    assert_eq!(folder(GAME), format!("{}/0004000000126300", dirs::EXPORTS));
    assert_eq!(bench.export(&shelf, ICON_ONLY).unwrap(), ICON.len() as u64);
    assert_eq!(bench.exported(), [file("icon.smdh", ICON)]);
    assert_eq!(*shelf.asked.locked(), [(ExefsPart::Icon, Media::Sd)]);
    assert_eq!(bench.ended(), [JobEnd::Done]);
    assert!(bench.logged().iter().any(|line| line == "EXPORT Harbor Lights 3D 15B"), "{:?}", bench.logged());
}

#[test]
fn each_exefs_file_keeps_its_own_name_beside_the_icon() {
    let bench = bench("exefs");
    let shelf = Shelf::holding(&ExefsPart::ALL);
    let total = [ICON, CODE, ICON, BANNER, LOGO].iter().map(|bytes| bytes.len() as u64).sum::<u64>();
    assert_eq!(bench.export(&shelf, BOTH).unwrap(), total);
    let expected =
        [file(".code", CODE), file("banner", BANNER), file("icon", ICON), file("icon.smdh", ICON), file("logo", LOGO)];
    assert_eq!(bench.exported(), expected);
    assert_eq!(bench.ended(), [JobEnd::Done]);
}

#[test]
fn a_file_the_title_lacks_is_left_out_without_an_error() {
    let bench = bench("missing");
    let shelf = Shelf::holding(&[ExefsPart::Code, ExefsPart::Icon, ExefsPart::Banner]);
    bench.export(&shelf, Wanted { icon: false, exefs: true }).unwrap();
    assert_eq!(bench.exported(), [file(".code", CODE), file("banner", BANNER), file("icon", ICON)]);
    assert_eq!(bench.ended(), [JobEnd::Done]);
}

#[test]
fn a_title_that_opens_nothing_fails_and_writes_nothing() {
    let bench = bench("unreadable");
    let error = bench.export(&Shelf::holding(&[]), BOTH).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(bench.exported().is_empty());
    assert!(matches!(bench.ended().as_slice(), [JobEnd::Failed(_)]));
    assert!(bench.logged().iter().any(|line| line.starts_with("EXPORT Harbor Lights 3D: ")), "{:?}", bench.logged());
}

#[test]
fn a_file_over_the_cap_is_refused_before_anything_is_read() {
    let bench = bench("cap");
    let shelf = Shelf { claimed: Some((ExefsPart::Code, FILE_MAX_BYTES + 1)), ..Shelf::holding(&ExefsPart::ALL) };
    let error = bench.export(&shelf, BOTH).unwrap_err();
    assert_eq!(Failure::carried(&error), Some(Failure::ExefsTooLarge));
    assert_eq!(error.to_string(), ".code 16.0M", "the size carries its unit");
    assert!(!bench.root.join(folder(GAME).trim_start_matches('/')).exists(), "no folder made");
    assert!(matches!(bench.ended().as_slice(), [JobEnd::Failed(fault)] if fault.failure == Failure::ExefsTooLarge));
    let text = lang::Language::DEFAULT.text(lang::Label::ErrorExefsTooLarge);
    assert!(text.contains(&format!("{} MiB", FILE_MAX_BYTES >> 20)), "the cause names the cap: {text}");
}

#[test]
fn a_write_failing_midway_leaves_the_older_export_as_it_was() {
    let bench = bench("midway");
    let shelf = Shelf::holding(&ExefsPart::ALL);
    bench.export(&shelf, ICON_ONLY).unwrap();
    let blocker = bench.root.join(folder(GAME).trim_start_matches('/')).join(card::part_path("banner"));
    std::fs::create_dir_all(blocker.join("inside")).unwrap();
    assert!(bench.export(&Shelf::holding(&ExefsPart::ALL), BOTH).is_err());
    let left: Vec<String> = bench.exported().into_iter().map(|(name, _)| name).collect();
    assert_eq!(left, ["banner.kgb-part", "icon.smdh"], "only the blocker and the older icon");
    assert_eq!(bench.exported()[1], file("icon.smdh", ICON));
    assert!(matches!(bench.ended().as_slice(), [JobEnd::Done, JobEnd::Failed(_)]));
}

#[test]
fn a_card_title_is_read_from_the_card_into_its_id_folder() {
    let bench = bench("card");
    let shelf = Shelf::holding(&ExefsPart::ALL);
    export(&shelf, &bench.sd, &bench.state, &game(Media::GameCard), ICON_ONLY).unwrap();
    assert_eq!(*shelf.asked.locked(), [(ExefsPart::Icon, Media::GameCard)]);
    assert_eq!(bench.exported(), [file("icon.smdh", ICON)]);
}

#[test]
fn an_export_again_replaces_each_file_whole() {
    let bench = bench("again");
    let folder_on_disk = bench.root.join(folder(GAME).trim_start_matches('/'));
    std::fs::create_dir_all(&folder_on_disk).unwrap();
    std::fs::write(folder_on_disk.join("icon.smdh"), b"an older and longer icon file").unwrap();
    bench.export(&Shelf::holding(&ExefsPart::ALL), ICON_ONLY).unwrap();
    assert_eq!(bench.exported(), [file("icon.smdh", ICON)]);
}

#[test]
fn a_cancel_as_the_files_land_still_lands_them_all() {
    let bench = bench("landing");
    bench.export(&Shelf::holding(&ExefsPart::ALL), BOTH).unwrap();
    let before = bench.exported().len();
    let cancels: Moment =
        Box::new(|op| matches!(op, Op::Rename(from, to) if from == card::part_path(to)).then_some(Act::Cancel));
    let sd = Snag { inner: HostFs::new(&bench.root).unwrap(), state: bench.state.clone(), at: cancels };
    let files = ExefsPart::ALL.iter().map(|part| (*part, b"newer".to_vec())).collect();
    let newer = Shelf { files, claimed: None, asked: Mutex::default() };
    export(&newer, &sd, &bench.state, &game(Media::Sd), BOTH).unwrap();
    let exported = bench.exported();
    assert_eq!(exported.len(), before);
    assert!(exported.iter().all(|(_, bytes)| bytes == b"newer"), "{exported:?}");
}

#[test]
fn an_export_does_not_begin_while_the_room_is_unknown() {
    let bench = bench("room-unknown");
    let is_asked: Moment = Box::new(|op| (op == Op::Space).then_some(Act::Fail));
    let sd = Snag { inner: HostFs::new(&bench.root).unwrap(), state: bench.state.clone(), at: is_asked };
    let refused = export(&Shelf::holding(&ExefsPart::ALL), &sd, &bench.state, &game(Media::Sd), BOTH).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
    assert!(sd.stat(&folder(GAME)).is_err());
}

#[test]
fn a_title_named_255_units_exports_over_its_last_and_leaves_no_part() {
    let bench = bench("long");
    let shelf = Shelf::holding(&[ExefsPart::Icon, ExefsPart::Code]);
    bench.export(&shelf, BOTH).unwrap();
    let expected = bench.exported();
    for letter in ['x', '\u{436}'] {
        let source = Source { name: String::from(letter).repeat(255), ..game(Media::Sd) };
        export(&shelf, &bench.sd, &bench.state, &source, BOTH).unwrap();
        assert_eq!(bench.exported(), expected, "{letter}");
    }
}
