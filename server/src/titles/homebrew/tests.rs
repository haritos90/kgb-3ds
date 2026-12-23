use super::*;
use crate::config::Settings;
use crate::homebrew::standing::{
    Named, Standing, app_standing, comparable, file_standing, is_numbered, is_same_app, lists_title, release_of_app,
    unique_id,
};
use crate::host::HostFs;
use crate::state::{Kind, Reach, State};
use crate::time;
use crate::version::Version;

const CHECKPOINT: u64 = 0x0004_0000_0BCF_FF00;

fn release(name: &str, version: &str, ids: &[u64], files: &[&str]) -> Release {
    Release {
        name: name.into(),
        version: version.into(),
        released: "2026-10-13".into(),
        ids: ids.to_vec(),
        files: files.iter().map(ToString::to_string).collect(),
        ..Release::default()
    }
}

fn list() -> Vec<Release> {
    vec![
        release("Checkpoint", "v5.3.0", &[0xB_CFFF], &["%3DSX%/Checkpoint.3dsx"]),
        release("ftpd", "v3.2.1", &[0xB_EEF5], &["%3DSX%/ftpd.3dsx", "%NDS%/plain.3dsx", "%3DSX%/ftpd-classic.3dsx"]),
        release("Anemone3DS", "v3.0.1", &[0xB_DE0E], &[]),
    ]
}

fn file(path: &str, title: &str) -> HomebrewFile {
    HomebrewFile { path: path.into(), title: title.into(), ..HomebrewFile::default() }
}

#[test]
fn an_app_matches_by_its_unique_id() {
    assert_eq!(unique_id(CHECKPOINT), 0xB_CFFF);
    assert_eq!(unique_id(0x0004_0000_000F_F3FF), 0xF_F3);
    let releases = list();
    assert_eq!(release_of_app(&releases, CHECKPOINT).map(|at| releases[at].name.as_str()), Some("Checkpoint"));
    assert!(release_of_app(&releases, 0x0004_0000_0FFF_FF00).is_none());
}

#[test]
fn an_id_wider_than_the_unique_id_matches_too() {
    const WIDE: u64 = 0x0004_0000_88B9_6200;
    let lists = |id| lists_title(&release("Wide", "v1", &[id], &[]), WIDE);
    assert!(lists(0x88_B962) && lists(0x8_B962) && lists(WIDE) && !lists(0x18_B962));
}

#[test]
fn a_full_title_id_matches_the_whole_title() {
    const TWILIGHT: u64 = 0x0004_8004_5352_4C41;
    let mut releases = list();
    releases.push(release("TWiLight Menu++", "v27.25.1", &[TWILIGHT], &[]));
    let name = |title| release_of_app(&releases, title).map(|at| releases[at].name.as_str());
    assert_eq!(name(TWILIGHT), Some("TWiLight Menu++"));
    assert_eq!(name(0x0004_8004_5352_4C42), None);
    assert_eq!(name(CHECKPOINT), Some("Checkpoint"));
}

#[test]
fn dsiware_matches_only_by_its_full_id() {
    const TWILIGHT: u64 = 0x0004_8004_5352_4C41;
    const SAME_UNIQUE: u64 = 0x0004_0000_0352_4C00;
    assert_eq!(unique_id(TWILIGHT), unique_id(SAME_UNIQUE));
    let mut releases = list();
    releases.push(release("Clash", "v1.0.0", &[u64::from(unique_id(SAME_UNIQUE))], &[]));
    releases.push(release("TWiLight Menu++", "v27.25.1", &[TWILIGHT], &[]));
    let name = |title| release_of_app(&releases, title).map(|at| releases[at].name.as_str());
    assert_eq!((name(TWILIGHT), name(SAME_UNIQUE)), (Some("TWiLight Menu++"), Some("Clash")));
    assert_eq!(app_standing(releases.last(), TWILIGHT, 0, None), Standing::Unknown);
    assert_eq!(app_standing(releases.last(), TWILIGHT, 1 << 10, None), Standing::Unknown);
    assert_eq!(app_standing(releases.first(), CHECKPOINT, 1 << 10, None), Standing::Outdated);
}

#[test]
fn a_file_matches_by_name_then_by_title() {
    let releases = list();
    let name = |file: &HomebrewFile| release_of_file(&releases, file).map(|at| releases[at].name.clone());
    assert_eq!(name(&file("/3ds/FTPD-CLASSIC.3dsx", "")), Some("ftpd".into()));
    assert_eq!(name(&file("/3ds/Anemone/anemone.3dsx", "anemone3ds")), Some("Anemone3DS".into()));
    assert_eq!(name(&file("/3ds/Checkpoint/Checkpoint.3dsx", "Other")), Some("Checkpoint".into()));
    assert_eq!(name(&file("/3ds/boot.3dsx", "")), None);
    assert_eq!(name(&file("/3ds/x.3dsx", "Nothing")), None);
    assert_eq!(name(&file("/3ds/plain.3dsx", "")), None, "listed for another folder");
    assert!(is_same_text("Ünïcode", "üNÏCODE"));
}

#[test]
fn an_app_is_outdated_by_version() {
    let releases = list();
    let checkpoint = release_of_app(&releases, CHECKPOINT).map(|at| &releases[at]);
    assert_eq!(app_standing(checkpoint, CHECKPOINT, 5 << 10 | 2 << 4, None), Standing::Outdated);
    assert_eq!(app_standing(checkpoint, CHECKPOINT, 5 << 10 | 3 << 4, None), Standing::Current);
    assert_eq!(app_standing(checkpoint, CHECKPOINT, 6 << 10, None), Standing::Current);
    assert_eq!(app_standing(None, CHECKPOINT, 1 << 10, None), Standing::Unknown);
    let odd = release("Odd", "nightly", &[], &[]);
    assert_eq!(app_standing(Some(&odd), CHECKPOINT, 1 << 10, None), Standing::Current);
}

#[test]
fn versions_numbered_apart_are_not_compared() {
    const DAY: u64 = 86_400;
    let dated = |version: &str| Release { released: "2026-03-25".into(), ..release("Listed", version, &[], &[]) };
    let day = time::parse_day("2026-03-25").unwrap();
    let stands =
        |version: &str, installed: u16, on: Option<u64>| app_standing(Some(&dated(version)), CHECKPOINT, installed, on);
    // The same digits grouped anew are one version.
    assert_eq!(stands("0.94", 9 << 4 | 4, Some(day - DAY)), Standing::Current);
    assert_eq!(stands("v0.94", 9 << 4 | 4, None), Standing::Current);
    // Other digits, or letters before them: only dates tell.
    assert_eq!(stands("0.95", 9 << 4 | 4, Some(day + DAY)), Standing::Current);
    assert_eq!(stands("0.95", 9 << 4 | 4, Some(day - DAY)), Standing::Outdated);
    assert_eq!(stands("b34.1", 5 << 4 | 4, Some(day + DAY)), Standing::Current);
    assert_eq!(stands("b34.1", 5 << 4 | 4, Some(day - DAY)), Standing::Outdated);
    assert_eq!(stands("b34.1", 5 << 4 | 4, None), Standing::Current);
    // Versions a title can carry still compare by number.
    assert_eq!(stands("1.10", 1 << 10 | 1 << 4, Some(day + DAY)), Standing::Outdated);
    assert_eq!(stands("v1.6.2", 1 << 10 | 6 << 4 | 2, Some(day - DAY)), Standing::Current);
    // No version of its own: a later release still tells.
    assert_eq!(stands("1.0", 0, Some(day - DAY)), Standing::Outdated);
    assert_eq!(stands("1.0", 0, Some(day + DAY)), Standing::Unknown);
    assert_eq!(
        [comparable("v5.3").map(|version| version.to_string()), comparable("0.94").map(|version| version.to_string())],
        [Some("5.3.0".into()), None]
    );
    assert_eq!(comparable("b34.1"), None);
}

#[test]
fn a_packages_number_tells_before_the_versions_name() {
    let day = time::parse_day("2026-03-25").unwrap();
    let release = |version: &str, packed: u16| Release {
        released: "2026-03-25".into(),
        packed: Some(packed),
        ..release("Listed", version, &[], &[])
    };
    let stands =
        |version, packed, installed, on| app_standing(Some(&release(version, packed)), CHECKPOINT, installed, on);
    // Named 2.0, its package says 1.4.
    let named_apart = 1 << 10 | 4 << 4;
    assert_eq!(stands("v2.0", named_apart, 1 << 10 | 3 << 4, Some(day + 1)), Standing::Outdated);
    assert_eq!(stands("v2.0", named_apart, named_apart + 1, Some(day - 1)), Standing::Current);
    assert_eq!(stands("v2.0", named_apart, 0, None), Standing::Outdated, "no number is below any");
    // Every version carries this number: the day tells.
    assert_eq!(stands("v2.0", named_apart, named_apart, Some(day - 1)), Standing::Outdated);
    assert_eq!(stands("v2.0", named_apart, named_apart, Some(day)), Standing::Current);
    assert_eq!(stands("v2.0", named_apart, named_apart, None), Standing::Unknown);
    // The number is the version.
    assert_eq!(stands("v1.4", named_apart, named_apart, Some(day - 1)), Standing::Current);
    assert_eq!(
        [release("v1.4", named_apart), release("v2.0", named_apart)].map(|own| is_numbered(&own)),
        [true, false]
    );
}

#[test]
fn version_zero_is_no_version_and_compares_with_nothing() {
    let releases = list();
    assert_eq!(Version::of_app(0), None);
    assert_eq!(Version::of_app(5 << 10 | 2 << 4).map(|version| version.to_string()).as_deref(), Some("5.2.0"));
    assert_eq!(app_standing(releases.first(), CHECKPOINT, 0, None), Standing::Unknown);
}

#[test]
fn a_file_is_outdated_only_when_older_than_the_release() {
    let releases = list();
    let released = time::parse_day("2026-10-13");
    let at = |days: i64| released.map(|day| day.saturating_add_signed(days * 86_400));
    assert_eq!(file_standing(releases.first(), at(-250)), Standing::Outdated);
    assert_eq!(file_standing(releases.first(), at(0)), Standing::Current);
    assert_eq!(file_standing(releases.first(), at(3)), Standing::Current);
    assert_eq!(file_standing(releases.first(), None), Standing::Current);
    assert_eq!(file_standing(None, at(-250)), Standing::Unknown);
}

#[test]
fn one_app_has_one_release_or_one_name() {
    let named = |name, release| Named { name, release };
    let (checkpoint, ftpd) = (Some(0), Some(1));
    assert!(is_same_app(named("Checkpoint", checkpoint), named("Other name", checkpoint)));
    assert!(!is_same_app(named("ftpd", checkpoint), named("ftpd", ftpd)));
    assert!(is_same_app(named("Anemone3DS", None), named("ANEMONE3DS", None)));
    assert!(!is_same_app(named("Anemone3DS", None), named("ftpd", ftpd)));
}

/// A `.3dsx` whose extended header points at an icon file.
fn program(title: &str, has_icon: bool) -> Vec<u8> {
    program_in(has_icon, &[(1, title, "")])
}

/// A `.3dsx` of `publisher`, ending in `fill`.
pub(crate) fn program_by(publisher: &str, title: &str, fill: u8) -> Vec<u8> {
    let mut bytes = program(title, true);
    let at = 0x100 + 8 + 0x200 + 0x180;
    let units: Vec<u8> = publisher.encode_utf16().flat_map(u16::to_le_bytes).collect();
    bytes[at..at + units.len()].copy_from_slice(&units);
    bytes.push(fill);
    bytes
}

/// Language, short name, long name.
type LanguageSlot<'a> = (usize, &'a str, &'a str);

/// A `.3dsx` with an icon file holding `slots`.
fn program_in(has_icon: bool, slots: &[LanguageSlot]) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x100];
    bytes[..4].copy_from_slice(MAGIC);
    let header = if has_icon { HEADER_BYTES } else { 0x20 };
    bytes[HEADER_SIZE_AT..HEADER_SIZE_AT + 2].copy_from_slice(&(header as u16).to_le_bytes());
    bytes[ICON_OFFSET_AT..ICON_OFFSET_AT + 4].copy_from_slice(&0x100u32.to_le_bytes());
    bytes[ICON_SIZE_AT..ICON_SIZE_AT + 4].copy_from_slice(&(smdh::SIZE as u32).to_le_bytes());
    let mut icon = vec![0u8; smdh::SIZE];
    icon[..4].copy_from_slice(b"SMDH");
    for (language, title, long) in slots {
        for (at, text) in [(8 + 0x200 * language, title), (8 + 0x200 * language + 0x80, long)] {
            let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            icon[at..at + units.len()].copy_from_slice(&units);
        }
    }
    bytes.extend(icon);
    bytes
}

#[test]
fn the_scan_reads_3ds_and_its_folders_but_not_kgb() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/homebrew-unit");
    let _ = std::fs::remove_dir_all(&root);
    for folder in ["3ds/Checkpoint/deeper", "3ds/kgb"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    let files = [
        ("3ds/ftpd.3dsx", program("ftpd", true)),
        ("3ds/plain.3DSX", program("", false)),
        ("3ds/Checkpoint/Checkpoint.3dsx", program("Checkpoint", true)),
        ("3ds/Checkpoint/deeper/far.3dsx", program("Far", true)),
        ("3ds/Checkpoint/notes.txt", b"notes".to_vec()),
        ("3ds/kgb/kgb.3dsx", program("KGB", true)),
        ("3ds/short.3dsx", b"3DSX".to_vec()),
    ];
    files.iter().for_each(|(path, bytes)| std::fs::write(root.join(path), bytes).unwrap());
    let fs = HostFs::new(&root).unwrap();
    let state = State::new(Settings::default());
    let job = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    let mut found = scan(&fs, 1, &[], &job.transfer);
    found.sort_by(|left, right| left.path.cmp(&right.path));
    let transfer = &job.transfer;
    // Three top files, two in Checkpoint; KGB's are left out.
    let counts = (transfer.done(), transfer.total(), transfer.found());
    assert_eq!(counts, (5, 5, 4));
    let stopped = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    stopped.transfer.cancel();
    assert!(scan(&fs, 1, &[], &stopped.transfer).is_empty());
    assert_eq!(stopped.transfer.done(), 0);
    let paths: Vec<&str> = found.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["/3ds/Checkpoint/Checkpoint.3dsx", "/3ds/ftpd.3dsx", "/3ds/plain.3DSX", "/3ds/short.3dsx"]);
    let names: Vec<&str> = found.iter().map(HomebrewFile::name).collect();
    assert_eq!(names, ["Checkpoint", "ftpd", "plain.3DSX", "short.3dsx"]);
    assert!(found[0].small.as_ref().is_some_and(|pixels| pixels.len() == 24 * 24) && found[2].small.is_none());
    assert!(large_icon(&fs, &found[0].path).is_some_and(|pixels| pixels.len() == 48 * 48));
    assert!(large_icon(&fs, &found[2].path).is_none() && large_icon(&fs, "/3ds/none.3dsx").is_none());
    assert!(found.iter().all(|file| file.written.is_some() && file.size > 0));
    // Unchanged files keep their reading; changed ones are reread.
    let mut known = found.clone();
    known[1].title = "kept".into();
    known[0] = HomebrewFile { size: 1, title: "stale".into(), ..known[0].clone() };
    let again = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    let mut reread = scan(&fs, 1, &known, &again.transfer);
    reread.sort_by(|left, right| left.path.cmp(&right.path));
    assert_eq!((reread[0].title.as_str(), reread[1].title.as_str()), ("Checkpoint", "kept"));
}

#[test]
fn an_entry_hidden_or_named_from_a_dot_is_concealed() {
    let entry = |name: &str, is_hidden| Entry { name: name.into(), is_folder: false, size: 0, mtime: None, is_hidden };
    assert!(entry("._Checkpoint.3dsx", false).is_concealed() && entry(".hidden.3dsx", false).is_concealed());
    assert!(entry("Checkpoint.3dsx", true).is_concealed());
    assert!(!entry("Checkpoint.3dsx", false).is_concealed() && !entry("a.b.3dsx", false).is_concealed());
}

#[test]
fn the_scan_leaves_out_dot_named_files_and_folders() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/homebrew-dotted");
    let _ = std::fs::remove_dir_all(&root);
    for folder in ["3ds/Checkpoint", "3ds/.Trashes"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    let sidecar = b"\0\x05\x16\x07\0\x02\0\0".to_vec();
    let files = [
        ("3ds/ftpd.3dsx", program("ftpd", true)),
        ("3ds/._ftpd.3dsx", sidecar.clone()),
        ("3ds/.hidden.3dsx", program("Hidden", true)),
        ("3ds/Checkpoint/Checkpoint.3dsx", program("Checkpoint", true)),
        ("3ds/Checkpoint/._Checkpoint.3dsx", sidecar),
        ("3ds/.Trashes/Old.3dsx", program("Old", true)),
    ];
    files.iter().for_each(|(path, bytes)| std::fs::write(root.join(path), bytes).unwrap());
    let state = State::new(Settings::default());
    let job = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    let mut found = scan(&HostFs::new(&root).unwrap(), 1, &[], &job.transfer);
    found.sort_by(|left, right| left.path.cmp(&right.path));
    let paths: Vec<&str> = found.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["/3ds/Checkpoint/Checkpoint.3dsx", "/3ds/ftpd.3dsx"]);
    // A folder left out is never entered.
    assert_eq!((job.transfer.done(), job.transfer.total(), job.transfer.found()), (5, 5, 2));
}

#[test]
fn the_scan_keeps_a_description_that_adds_to_the_name_in_the_consoles_language() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/homebrew-description");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("3ds")).unwrap();
    let orbit = [(1, "Orbit Notes", "A notebook for ideas"), (2, "Carnet Orbite", "Un carnet pour les idées")];
    let files = [
        ("3ds/own.3dsx", program_in(true, &orbit)),
        ("3ds/same.3dsx", program_in(true, &[(1, "Orbit Notes", "ORBIT  NOTES™")])),
        ("3ds/empty.3dsx", program_in(true, &[(1, "Orbit", "")])),
        ("3ds/blank.3dsx", program_in(true, &[(1, "Orbit", " \n\u{3000} ")])),
        ("3ds/english.3dsx", program_in(true, &[(1, "Tide Table", "Tide times\nfor the coast")])),
        ("3ds/plain.3dsx", program("", false)),
    ];
    files.iter().for_each(|(path, bytes)| std::fs::write(root.join(path), bytes).unwrap());
    let fs = HostFs::new(&root).unwrap();
    let state = State::new(Settings::default());
    let described = |language: usize| {
        let job = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
        let mut found = scan(&fs, language, &[], &job.transfer);
        found.sort_by(|left, right| left.path.cmp(&right.path));
        found.into_iter().map(|file| (file.title, file.description)).collect::<Vec<_>>()
    };
    let own = |title: &str, description: &str| (title.to_string(), description.to_string());
    // Sorted by path: blank, empty, english, own, plain, same.
    let english = [
        own("Orbit", ""),
        own("Orbit", ""),
        own("Tide Table", "Tide times for the coast"),
        own("Orbit Notes", "A notebook for ideas"),
        own("", ""),
        own("Orbit Notes", ""),
    ];
    assert_eq!(described(1), english);
    // French where the file has it, else English.
    let french = [
        own("Orbit", ""),
        own("Orbit", ""),
        own("Tide Table", "Tide times for the coast"),
        own("Carnet Orbite", "Un carnet pour les idées"),
        own("", ""),
        own("Orbit Notes", ""),
    ];
    assert_eq!(described(2), french);
    // Unchanged files keep their reading; changed ones are reread.
    let job = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    let mut known = scan(&fs, 1, &[], &job.transfer);
    known.sort_by(|left, right| left.path.cmp(&right.path));
    known[3].description = "kept".into();
    known[2] = HomebrewFile { size: 1, description: "stale".into(), ..known[2].clone() };
    let job = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    let mut again = scan(&fs, 1, &known, &job.transfer);
    again.sort_by(|left, right| left.path.cmp(&right.path));
    assert_eq!((again[2].description.as_str(), again[3].description.as_str()), ("Tide times for the coast", "kept"));
}

#[test]
fn a_program_has_a_folder_of_its_own_only_directly_below_3ds() {
    assert_eq!(folder_of("/3ds/Checkpoint/Checkpoint.3dsx"), Some("/3ds/Checkpoint"));
    assert_eq!(folder_of("/3DS/Checkpoint/Checkpoint.3dsx"), Some("/3DS/Checkpoint"));
    for path in ["/3ds/ftpd.3dsx", "/3DS/ftpd.3dsx", "/3ds/Checkpoint/deeper/far.3dsx", "/other/Tool/Tool.3dsx"] {
        assert_eq!(folder_of(path), None, "{path}");
    }
}

#[test]
fn the_apps_own_program_is_named_as_the_app_is() {
    let own = |folder: &str, name: &str| is_app(&format!("{folder}/{name}.3dsx"));
    let id = crate::ID;
    assert!(own("/3ds", id) && own("/3ds", &id.to_uppercase()) && own("/3ds/Other", id));
    assert!(!own("/3ds", &format!("{id}2")) && !own("/3ds", "ftpd") && !own(&format!("/3ds/{id}"), "ftpd"));
}

#[test]
fn a_programs_side_files_are_the_icon_and_description_files_of_its_name() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/homebrew-side");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("3ds/Tool/Tool.xml.d")).unwrap();
    let files = [
        ("3ds/Tool/Tool.3dsx", 5),
        ("3ds/Tool/TOOL.Smdh", 3),
        ("3ds/Tool/tool.xml", 2),
        ("3ds/Tool/Tool.smdh.bak", 1),
        ("3ds/Tool/Tool2.smdh", 1),
        ("3ds/Tool/Other.xml", 1),
        ("3ds/Tool/Tool", 1),
        ("3ds/Tool.smdh", 4),
        ("3ds/Lone.3dsx", 5),
    ];
    files.iter().for_each(|(path, size)| std::fs::write(root.join(path), vec![0; *size]).unwrap());
    let fs = HostFs::new(&root).unwrap();
    let mut beside = side_files(&fs, "/3ds/Tool/Tool.3dsx");
    beside.sort_by(|left, right| left.path.cmp(&right.path));
    let found: Vec<(&str, u64)> = beside.iter().map(|file| (file.path.as_str(), file.size)).collect();
    assert_eq!(found, [("/3ds/Tool/TOOL.Smdh", 3), ("/3ds/Tool/tool.xml", 2)]);
    // A program straight in /3ds has its own.
    assert_eq!(side_files(&fs, "/3ds/Lone.3dsx"), []);
    assert_eq!(side_files(&fs, "/3ds/Tool.3dsx"), [Removal { path: "/3ds/Tool.smdh".into(), size: 4 }]);
    assert_eq!(side_files(&fs, "/3ds/Missing/Tool.3dsx"), []);
}
