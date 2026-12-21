use std::path::PathBuf;

use super::search::tests::firm;
use super::*;
use crate::config::Settings;
use crate::homebrew::source::Source;
use crate::host::HostFs;
use crate::state::{Kind, Reach, State};
use crate::time;

fn release(name: &str, version: &str, files: &[&str]) -> Release {
    Release {
        name: name.into(),
        version: version.into(),
        released: "2026-03-31".into(),
        ids: Vec::new(),
        files: files.iter().map(ToString::to_string).collect(),
        ..Release::default()
    }
}

fn placed(release: Release, how: How, places: &[&str], marker: &str) -> Release {
    let places = places.iter().map(ToString::to_string).collect();
    Release { source: Source { how, places, marker: marker.into() }, ..release }
}

/// The three rows the table carries for FIRMs.
fn list() -> Vec<Release> {
    let payloads = ["/luma/payloads/*.firm"];
    vec![
        placed(release("GodMode9", "v2.2.3", &["GodMode9.firm"]), How::Firm, &payloads, "GodMode9 v"),
        placed(release("Luma3DS", "v13.5", &["boot.firm"]), How::Luma, &["/boot.firm"], ""),
        placed(release("open_agb_firm", "beta_2024-12-24", &["open_agb_firm.firm"]), How::Firm, &payloads, ""),
    ]
}

fn file(path: &str, title: &str, version: &str) -> Firm {
    Firm::File(FirmFile { path: path.into(), title: title.into(), version: version.into(), ..FirmFile::default() })
}

fn luma(major: u32, minor: u32, micro: u32) -> Firm {
    Firm::Luma(Luma {
        name: "Luma3DS".into(),
        version: Version { major, minor, micro },
        commit: Some(0x1a2b_3c4d),
        ..Luma::default()
    })
}

#[test]
fn luma_unpacks_its_version_and_commit() {
    let found = Luma::decode(13 << 24 | 5 << 16 | 1 << 8, Some(0x0012_ab34));
    assert_eq!((found.version.to_string(), found.commit_text()), ("13.5.1".to_string(), Some("0012ab34".to_string())));
    assert_eq!(Luma::decode(0xFFFF_FFFF, None).version.to_string(), "255.255.255");
    assert_eq!(Luma::decode(0, None).commit_text(), None);
}

#[test]
fn only_a_file_right_in_the_payloads_folder_is_a_payload() {
    let payload = |path: &str| FirmFile { path: path.into(), ..FirmFile::default() }.is_payload();
    assert!(payload("/luma/payloads/GodMode9.firm") && payload("/LUMA/Payloads/x_gm9.firm"));
    assert!(!payload("/boot.firm") && !payload("/luma/payloads/old/GodMode9.firm") && !payload("/luma/GodMode9.firm"));
}

#[test]
fn each_program_finds_its_row() {
    let releases = list();
    let name = |firm: &Firm| release_of(&releases, firm).map(|at| releases[at].name.as_str());
    assert_eq!(name(&luma(13, 5, 0)), Some("Luma3DS"));
    assert_eq!(name(&file("/luma/payloads/GodMode9.firm", "", "")), Some("GodMode9"));
    assert_eq!(name(&file("/luma/payloads/x_godmode9.FIRM", "", "")), Some("GodMode9"));
    assert_eq!(name(&file("/luma/payloads/gm9.firm", "GodMode9", "v2.2.3")), Some("GodMode9"));
    assert_eq!(name(&file("/boot.firm", "GodMode9", "v2.2.3")), Some("GodMode9"));
    assert_eq!(name(&file("/luma/payloads/start_open_agb_firm.firm", "", "")), Some("open_agb_firm"));
    assert_eq!(name(&file("/luma/payloads/open_agb_firm.firm", "", "")), Some("open_agb_firm"));
    assert_eq!(name(&file("/luma/payloads/Decrypt9.firm", "", "")), None);
    assert_eq!(release_of(&[], &luma(13, 5, 0)), None);
}

#[test]
fn a_build_compares_by_version_and_a_file_by_day() {
    let releases = list();
    let standing = |firm: &Firm| standing(release_of(&releases, firm).map(|at| &releases[at]), firm);
    assert_eq!(standing(&luma(13, 4, 0)), Standing::Outdated);
    assert_eq!(standing(&luma(13, 5, 0)), Standing::Current);
    assert_eq!(standing(&file("/luma/payloads/GodMode9.firm", "GodMode9", "v2.2.1")), Standing::Outdated);
    assert_eq!(standing(&file("/luma/payloads/GodMode9.firm", "GodMode9", "v2.2.3-4-g1234abcd")), Standing::Current);
    assert_eq!(standing(&file("/luma/payloads/Decrypt9.firm", "", "")), Standing::Unknown);
    let day = |text| time::parse_day(text);
    let dated = |written| {
        Firm::File(FirmFile { path: "/luma/payloads/open_agb_firm.firm".into(), written, ..FirmFile::default() })
    };
    let agb = Release { released: "2024-12-24".into(), ..list().remove(2) };
    assert_eq!(standing(&dated(day("2026-03-30"))), Standing::Outdated);
    assert_eq!(super::standing(Some(&agb), &dated(day("2024-07-30"))), Standing::Outdated);
    assert_eq!(super::standing(Some(&agb), &dated(day("2024-12-24"))), Standing::Current);
    assert_eq!(super::standing(Some(&agb), &dated(None)), Standing::Current);
}

#[test]
fn names_and_versions_read_as_shown() {
    let gm9 = file("/luma/payloads/x_gm9.firm", "GodMode9", "v2.2.3");
    assert_eq!((gm9.name(), gm9.version().map(|version| version.to_string())), ("GodMode9", Some("2.2.3".into())));
    let bare = file("/luma/payloads/open_agb_firm.firm", "", "");
    assert_eq!((bare.name(), bare.version()), ("open_agb_firm.firm", None));
    assert_eq!((luma(13, 5, 0).name(), luma(13, 5, 0).size(), luma(13, 5, 0).written()), ("Luma3DS", 0, None));
}

fn card(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("luma/payloads/old")).unwrap();
    let godmode = firm(&[b"code", b"\x80GodMode9 v2.2.3\0data"]);
    let files: [(&str, &[u8]); 5] = [
        ("luma/payloads/x_GodMode9.firm", &godmode),
        ("luma/payloads/open_agb_firm.firm", &firm(&[b"sdmc:/3ds/open_agb_firm\0"])),
        ("luma/payloads/readme.txt", b"GodMode9 v9.9.9"),
        ("luma/payloads/old/GodMode9.firm", &godmode),
        ("boot.firm", &godmode),
    ];
    files.iter().for_each(|(path, bytes)| std::fs::write(root.join(path), bytes).unwrap());
    root
}

fn scanned(fs: &HostFs, luma: Option<Luma>, known: &[Firm]) -> (Vec<Firm>, (u64, u64, u32)) {
    let state = State::new(Settings::default());
    let job = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    let transfer = &job.transfer;
    let mut found = scan(fs, luma, &list(), known, transfer);
    found.sort_by(|left, right| left.file().map(|file| &file.path).cmp(&right.file().map(|file| &file.path)));
    (found, (transfer.done(), transfer.total(), transfer.found()))
}

#[test]
fn the_scan_reads_payloads_and_boot_only_without_luma() {
    let fs = HostFs::new(card("firm-unit")).unwrap();
    let running = Luma { name: "Luma3DS".into(), ..Luma::decode(13 << 24 | 5 << 16, Some(0x1a2b_3c4d)) };
    let (found, counts) = scanned(&fs, Some(running.clone()), &[]);
    let shown = |found: &[Firm]| found.iter().map(|firm| (firm.name().to_string(), firm.version())).collect::<Vec<_>>();
    let gm9 = Version::parse("2.2.3");
    let agb = ("open_agb_firm.firm".to_string(), None);
    assert_eq!(shown(&found), [("Luma3DS".to_string(), Some(running.version)), agb.clone(), ("GodMode9".into(), gm9)]);
    assert_eq!(counts, (2, 2, 2));
    assert!(found.iter().filter_map(Firm::file).all(|file| file.written.is_some() && file.size > 0));
    let (found, counts) = scanned(&fs, None, &[]);
    assert_eq!(shown(&found), [("GodMode9".to_string(), gm9), agb, ("GodMode9".into(), gm9)]);
    assert_eq!(found[0].file().map(|file| file.path.as_str()), Some("/boot.firm"));
    assert_eq!(counts, (3, 3, 3));
}

#[test]
fn boot_without_a_known_build_is_left_out() {
    let root = card("firm-unit-boot");
    let fs = HostFs::new(&root).unwrap();
    let state = State::new(Settings::default());
    let stopped = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    stopped.transfer.cancel();
    let luma = Luma { name: "Luma3DS".into(), ..Luma::default() };
    assert_eq!(scan(&fs, Some(luma.clone()), &list(), &[], &stopped.transfer), [Firm::Luma(luma)]);
    assert_eq!(stopped.transfer.done(), 0);
    std::fs::write(root.join("boot.firm"), firm(&[b"Luma3DS"])).unwrap();
    std::fs::remove_dir_all(root.join("luma")).unwrap();
    let (found, counts) = scanned(&fs, None, &[]);
    assert!(found.is_empty());
    assert_eq!(counts, (1, 1, 0));
}

#[test]
fn an_unchanged_file_keeps_what_was_read() {
    let fs = HostFs::new(card("firm-unit-known")).unwrap();
    let (first, _) = scanned(&fs, Some(Luma { name: "Luma3DS".into(), ..Luma::default() }), &[]);
    let marked = |firm: &Firm| match firm {
        Firm::File(file) => Firm::File(FirmFile { version: "v9.9.9".into(), ..file.clone() }),
        Firm::Luma(_) => firm.clone(),
    };
    let known: Vec<Firm> = first.iter().map(marked).collect();
    let (again, _) = scanned(&fs, Some(Luma { name: "Luma3DS".into(), ..Luma::default() }), &known);
    assert_eq!(again, known);
    let grown: Vec<Firm> = known
        .iter()
        .map(|firm| match firm {
            Firm::File(file) => Firm::File(FirmFile { size: file.size + 1, ..file.clone() }),
            Firm::Luma(_) => firm.clone(),
        })
        .collect();
    assert_eq!(scanned(&fs, Some(Luma { name: "Luma3DS".into(), ..Luma::default() }), &grown).0, first);
}

#[test]
fn the_scan_reads_the_cards_game_patching_value_each_time_it_runs() {
    let root = card("firm-unit-patching");
    let fs = HostFs::new(&root).unwrap();
    let config = root.join("luma/config.ini");
    let value = |uses_sd| {
        let version = Version { major: 13, minor: 5, micro: 0 };
        let running = Luma { name: "Luma3DS".into(), version, uses_sd, ..Luma::default() };
        match scanned(&fs, Some(running), &[]).0.remove(0) {
            Firm::Luma(luma) => luma.game_patching,
            Firm::File(_) => panic!("Luma3DS comes first"),
        }
    };
    std::fs::write(&config, "[boot]\nenable_game_patching = 0\n").unwrap();
    assert_eq!(value(Some(true)).is_on(), Some(false));
    std::fs::write(&config, "[boot]\nenable_game_patching = 1\n").unwrap();
    assert_eq!(value(Some(true)).is_on(), Some(true));
    assert_eq!(value(Some(false)).refusal(), Some(patching::Refusal::InternalMemory));
    assert_eq!(value(None).refusal(), Some(patching::Refusal::LocationUnknown));
}

#[test]
fn luma_before_version_eleven_never_reads_config_ini() {
    let root = card("firm-unit-pre-v11");
    std::fs::write(root.join("luma/config.ini"), "[boot]\nenable_game_patching = 1\n").unwrap();
    let inner = HostFs::new(&root).unwrap();
    let state = State::new(Settings::default());
    let at = Box::new(|op: crate::files::tripwire::Op| {
        matches!(op, crate::files::tripwire::Op::Open(patching::CONFIG_PATH))
            .then_some(crate::files::tripwire::Act::Fail)
    });
    let fs = crate::files::tripwire::Snag { inner, state: state.clone(), at };
    let old = Luma {
        name: "Luma3DS".into(),
        version: Version { major: 10, minor: 2, micro: 1 },
        uses_sd: Some(true),
        ..Luma::default()
    };
    let job = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    let Firm::Luma(found) = scan(&fs, Some(old), &list(), &[], &job.transfer).remove(0) else {
        panic!("Luma3DS comes first");
    };
    assert_eq!(found.game_patching.refusal(), Some(patching::Refusal::LocationUnknown));
    let eleven = Luma {
        name: "Luma3DS".into(),
        version: Version { major: 11, minor: 0, micro: 0 },
        uses_sd: Some(true),
        ..Luma::default()
    };
    let Firm::Luma(found) = scanned(&HostFs::new(&root).unwrap(), Some(eleven), &[]).0.remove(0) else {
        panic!("Luma3DS comes first");
    };
    assert_eq!(found.game_patching.is_on(), Some(true));
}
