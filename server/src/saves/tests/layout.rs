//! A version's place, and what its `backup.ini` holds.

use std::sync::atomic::Ordering;

use super::bench::{bench, files, first_save};
use crate::card::dirs;
use crate::saves::{Hash, Info, Origin, SaveKind, backups, folder};
use crate::storage::saves::tests::GAME;
use crate::storage::saves::{Game, games};
use crate::title_id;

fn ini(bench: &super::bench::Bench, version: &str) -> String {
    std::fs::read_to_string(bench.on_disk(&format!("{version}/backup.ini"))).unwrap()
}

fn game_named(name: &str) -> Game {
    games(&[crate::storage::saves::tests::game(GAME, name)]).remove(0)
}

#[test]
fn a_backup_goes_to_the_games_folder_by_id_with_its_notes_beside_the_save() {
    let bench = bench("layout");
    let made = bench.back_up().unwrap();
    let folder = format!("{}/3ds/{} Skyglider Resort", dirs::SAVES, title_id::hex(GAME));
    assert_eq!(crate::paths::parent(&made.path), folder);
    assert_eq!(files(&bench.on_disk(&made.path).join("save")), first_save());
    let mut names: Vec<String> = files(&bench.on_disk(&made.path))
        .into_iter()
        .map(|(name, _)| name.split('/').next().unwrap().to_string())
        .collect();
    names.dedup();
    assert_eq!(names, ["backup.ini", "save"]);
    assert_eq!(made.bytes, 11);
    assert_eq!(backups(&bench.sd, &bench.game), [made]);
    assert_eq!(bench.shelf.knobs.commits.load(Ordering::Relaxed), 0);
}

#[test]
fn the_notes_hold_the_games_facts_and_read_back() {
    let bench = bench("layout-notes");
    let made = bench.back_up().unwrap();
    let text = ini(&bench, &made.path);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[..3], ["id=0004000000126300", "name=Skyglider: Resort", "kind=3ds"]);
    assert!(lines.contains(&"seq=1") && lines.contains(&"origin=manual"), "{text}");
    assert!(lines.iter().any(|line| line.starts_with("content=sha256:")), "{text}");
    for absent in ["fingerprint", "parent", "device", "keep", "cloud"] {
        assert!(!lines.iter().any(|line| line.starts_with(&format!("{absent}="))), "{absent} in {text}");
    }
    let info = made.info.clone().unwrap();
    assert_eq!(Info::parse(&text), Some(*info.clone()));
    assert_eq!((info.id, info.kind, info.origin, info.seq), (GAME, SaveKind::Game3ds, Origin::Manual, 1));
}

#[test]
fn the_sequence_orders_versions_and_each_names_its_parent() {
    let bench = bench("layout-seq");
    let (first, second) = (bench.back_up().unwrap(), bench.back_up().unwrap());
    let (one, two) = (first.info.unwrap(), second.info.unwrap());
    assert_eq!((one.seq, two.seq), (1, 2));
    assert_eq!((one.parent, two.parent), (None, Some(one.content)));
    let listed: Vec<u64> =
        backups(&bench.sd, &bench.game).iter().map(|found| found.info.as_ref().unwrap().seq).collect();
    assert_eq!(listed, [2, 1]);
}

#[test]
fn a_game_keeps_its_folder_when_its_name_changes() {
    let bench = bench("layout-renamed");
    let first = bench.back_up().unwrap();
    let renamed = game_named("Skyglider: Strand");
    assert_ne!(folder(&renamed), folder(&bench.game));
    let second = crate::saves::back_up(bench.shelf.as_ref(), &bench.sd, &bench.state, &renamed).unwrap();
    assert_eq!(crate::paths::parent(&second.path), crate::paths::parent(&first.path));
    assert_eq!(backups(&bench.sd, &renamed).len(), 2);
}

#[test]
fn a_name_the_card_refuses_leaves_the_id_alone() {
    let hex = title_id::hex(GAME).to_string();
    assert_eq!(folder(&game_named("")), format!("{}/3ds/{hex}", dirs::SAVES));
    assert_eq!(folder(&game_named(" ?")), format!("{}/3ds/{hex}", dirs::SAVES));
    let long = "x".repeat(300);
    assert_eq!(folder(&game_named(&long)), format!("{}/3ds/{hex}", dirs::SAVES));
    for letter in ["x", "\u{6f22}"] {
        assert_eq!(folder(&game_named(&letter.repeat(255))), format!("{}/3ds/{hex}", dirs::SAVES));
        // The ID, a space and 238 units fill a name.
        let fits = letter.repeat(238);
        assert_eq!(folder(&game_named(&fits)), format!("{}/3ds/{hex} {fits}", dirs::SAVES));
    }
    assert_eq!(folder(&game_named("A/B: C")), format!("{}/3ds/{hex} A B C", dirs::SAVES));
}

#[test]
fn notes_missing_a_key_every_version_has_are_refused() {
    let whole = "id=0004000000126300\nname=Game\nkind=3ds\nseq=3\ncontent=sha256:".to_string()
        + &"a".repeat(64)
        + "\norigin=auto\n";
    let info = Info::parse(&whole).unwrap();
    assert_eq!((info.seq, info.origin, info.name.as_str(), info.is_kept), (3, Origin::Auto, "Game", false));
    for key in ["id", "kind", "seq", "content", "origin"] {
        let kept: Vec<&str> = whole.lines().filter(|line| !line.starts_with(&format!("{key}="))).collect();
        let without = kept.join("\n");
        assert_eq!(Info::parse(&without), None, "without {key}");
    }
    assert_eq!(Info::parse(&whole.replace("seq=3", "seq=x")), None);
    assert_eq!(Info::parse(&whole.replace("kind=3ds", "kind=wii")), None);
    assert_eq!(Info::parse(&whole.replace("origin=auto", "origin=sometimes")), None);
    assert_eq!(Info::parse(&whole.replace("0004000000126300", "126300")), None);
    let short = whole.replace(&"a".repeat(64), "abc");
    assert_eq!(Info::parse(&short), None);
}

#[test]
fn notes_with_extra_keys_comments_and_every_optional_key_read_and_write_back() {
    let hash = |digit: &str| format!("sha256:{}", digit.repeat(64));
    let text = format!(
        "# written by hand\nid=0004000000126300\nname=Game\nkind=gba\nversion=1.5.0\nseq=17\ncontent={}\nfingerprint={}\nparent={}\norigin=before-restore\ndevice=New 3DS LL\nkeep=forever\ncloud=0017.zip\n",
        hash("1"),
        hash("2"),
        hash("3")
    );
    let info = Info::parse(&text).unwrap();
    assert_eq!(info.kind, SaveKind::Gba);
    assert_eq!((info.version.as_deref(), info.device.as_deref()), (Some("1.5.0"), Some("New 3DS LL")));
    assert_eq!((info.fingerprint, info.parent), (Hash::parse(&hash("2")), Hash::parse(&hash("3"))));
    assert!(info.is_kept && info.origin == Origin::BeforeRestore);
    let written = Info::parse(&text).unwrap().text();
    assert_eq!(Info::parse(&written), Info::parse(&text));
    assert!(written.ends_with("keep=forever\n") && !written.contains("cloud"));
}

#[test]
fn a_name_with_line_breaks_is_written_on_one_line() {
    let hash = Hash::of(&[1; 32]);
    let info = Info {
        id: GAME,
        name: "Two\nlines\u{0}here".into(),
        kind: SaveKind::Game3ds,
        version: None,
        seq: 1,
        content: hash,
        fingerprint: None,
        parent: None,
        origin: Origin::Manual,
        device: None,
        is_kept: false,
    };
    assert_eq!(Info::parse(&info.text()).unwrap().name, "Two lines here");
}

#[test]
fn hashes_are_sha256_words_in_lower_case() {
    let hash = Hash::of(&[0xAB; 32]);
    assert_eq!(hash.as_str(), format!("sha256:{}", "ab".repeat(32)));
    assert_eq!(Hash::parse(hash.as_str()), Some(hash));
    assert_eq!(Hash::parse(&format!("sha256:{}", "AB".repeat(32))), None);
    assert_eq!(Hash::parse(&"ab".repeat(32)), None);
    assert_eq!(Hash::parse("sha256:ab"), None);
}
