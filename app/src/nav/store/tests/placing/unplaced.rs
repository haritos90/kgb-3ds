//! An archive over an app's folder that no store placed.

use server::store::follow::Phase;
use server::store::note::{Noted, Origin};
use server::store::script::Effect;
use server::titles::found::Proof;
use server::undo::Allowance;

use super::deeds::red as red_facts;
use super::every::{BOTH, put, stood, trio};
use super::*;
use crate::nav::store::orders::{Wanted, source};
use crate::nav::store::placing::{Claims, Source};
use crate::nav::store::sheet::{Found, Need};

const PROGRAM: &str = "/_ds/LanternSync/main.srldr";
const OWN: &str = "/_ds/LanternSync/theme/own.bin";
/// Beside the app's folder, in the one that apps share.
const NEAR: &str = "/_ds/loader.nds";
const TOLD: &str = "Replaces files KGB did not put in LanternSync";

/// Lantern's archive, known by a file that is no program.
fn archived() -> Made {
    let steps = [
        download("a", "/lantern.zip"),
        step("extractFile", &["file", "/lantern.zip", "input", "^_ds/", "output", "/_ds/"]),
        step("extractFile", &["file", "/lantern.zip", "input", "^extra/", "output", "/extra/"]),
        step("deleteFile", &["file", "/lantern.zip"]),
    ];
    Made { name: "Lantern Sync", version: "1.2", ids: "", files: PROGRAM, details: script("Lantern", &steps) }
}

/// Lantern copied by hand, its archive holding `members`.
fn by_hand(test: &str, members: &[&str], settings: &Settings) -> Bench {
    let archive = zip_of(&members.iter().map(|name| (*name, &b"new"[..])).collect::<Vec<_>>());
    let mut bench = placed_on(test, &[archived()], &[("a", &archive)], settings);
    for folder in ["/_ds/LanternSync/theme", "/extra"] {
        bench.app.sd.mkdirs(folder).unwrap();
    }
    put(&mut bench, &[PROGRAM, OWN, NEAR, "/extra/list.txt"]);
    bench
}

/// Opens the sheet that installs over the copy.
fn sheet_of(bench: &mut Bench) -> Prompt {
    let label = pairs(&menu_of(bench))[1].0.to_string();
    option(bench, &label);
    prompt(bench)
}

fn menu_of(bench: &mut Bench) -> Menu {
    bench.press(Key::A);
    let open = menu(bench);
    bench.press(Key::B);
    open
}

const MEMBERS: [&str; 4] =
    ["_ds/LanternSync/main.srldr", "_ds/LanternSync/theme/own.bin", "_ds/LanternSync/new.bin", "extra/new.txt"];

#[test]
fn files_kgb_did_not_place_are_asked_about_once_and_before_the_download() {
    let mut bench = by_hand("store-unplaced", &MEMBERS, &unchecked());
    let sheet = sheet_of(&mut bench);
    assert_eq!(lines(&sheet)[..2], [TOLD, "Undo puts them back"]);
    assert_eq!((sheet.lines[0].tone, sheet.confirm.as_ref().unwrap().label.as_str()), (Tone::Warn, "Replace"));
    assert_eq!(value(&every_fact(&mut bench), "Not put there by KGB"), Some("/_ds/LanternSync"));
    answer_from_page(&mut bench, Key::Y);
    assert!(asked(&mut bench).is_some() && bench.app.store_runs().is_empty(), "no page may agree to it");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!((asked(&mut bench), bench.app.store_runs()[0].look().phase), (None, Phase::Ended(Ok(()))));
    for path in [PROGRAM, OWN, "/_ds/LanternSync/new.bin"] {
        assert_eq!(on_card(&bench, path).as_deref(), Some(&b"new"[..]), "{path}");
    }
    // Now placed by a store: nothing to tell next time.
    let sheet = sheet_of(&mut bench);
    assert!(!lines(&sheet).contains(&TOLD) && sheet.confirm.unwrap().label != "Replace", "{:?}", sheet.lines);
}

#[test]
fn a_file_outside_the_named_folder_is_asked_about_in_the_run() {
    let mut bench = by_hand("store-unplaced-more", &[&MEMBERS[..], &["extra/list.txt"]].concat(), &unchecked());
    sheet_of(&mut bench);
    answer(&mut bench, Key::Y);
    let sheet = question(&mut bench);
    assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Replace files?", "Lantern Sync"));
    assert_eq!(
        lines(&sheet),
        [
            "1 file is on the card already. KGB did not put it there.",
            "Lantern Sync writes its own over it",
            "Undo puts it back",
            "Cancel ends the install",
        ]
    );
    assert_eq!(sheet.confirm.unwrap().label, "Replace");
    let facts = every_fact(&mut bench);
    assert_eq!(value(&facts, "Replaces"), Some("/extra/list.txt"));
    assert!(!facts.iter().any(|(_, value)| value == OWN), "the first question told of it: {facts:?}");
    answer(&mut bench, Key::B);
    finish(&mut bench);
    assert_eq!(on_card(&bench, "/extra/list.txt").as_deref(), Some(&b"old"[..]));
}

#[test]
fn a_file_beside_the_apps_folder_is_asked_about_though_the_archive_fills_both() {
    let mut bench = by_hand("store-unplaced-near", &[&MEMBERS[..], &["_ds/loader.nds"]].concat(), &unchecked());
    assert_eq!(lines(&sheet_of(&mut bench))[0], TOLD);
    answer(&mut bench, Key::Y);
    assert_eq!(question(&mut bench).title, "Replace files?");
    assert_eq!(value(&every_fact(&mut bench), "Replaces"), Some(NEAR));
    answer(&mut bench, Key::B);
    finish(&mut bench);
    assert_eq!(on_card(&bench, NEAR).as_deref(), Some(&b"old"[..]));
}

#[test]
fn another_known_apps_files_in_the_named_folder_are_asked_about() {
    const MOTH: &str = "/_ds/LanternSync/moth/moth.srldr";
    let members = [&MEMBERS[..], &["_ds/LanternSync/moth/moth.srldr", "_ds/LanternSync/moth/list.bin"]].concat();
    let archive = zip_of(&members.iter().map(|name| (*name, &b"new"[..])).collect::<Vec<_>>());
    let moth = Made { name: "Moth Radio", version: "2.0", ids: "", files: MOTH, details: String::new() };
    let mut bench = placed("store-unplaced-beside", &[archived(), moth], &[("a", &archive)]);
    bench.app.sd.mkdirs("/_ds/LanternSync/moth").unwrap();
    bench.app.sd.mkdirs("/_ds/LanternSync/theme").unwrap();
    let list = "/_ds/LanternSync/moth/list.bin";
    put(&mut bench, &[PROGRAM, OWN, MOTH, list]);
    move_to(&mut bench, "Lantern Sync");
    assert_eq!(lines(&sheet_of(&mut bench))[0], TOLD);
    answer(&mut bench, Key::Y);
    let sheet = question(&mut bench);
    assert_eq!(lines(&sheet)[0], "2 files are on the card already. KGB did not put them there.");
    let facts = every_fact(&mut bench);
    assert!([MOTH, list].iter().all(|path| facts.iter().any(|(_, value)| value == path)), "{facts:?}");
    assert!(!facts.iter().any(|(_, value)| value == OWN), "the first question told of it: {facts:?}");
    answer(&mut bench, Key::B);
    finish(&mut bench);
    assert_eq!(on_card(&bench, MOTH).as_deref(), Some(&b"old"[..]));
}

#[test]
fn no_folder_is_told_of_before_the_apps_here_are_known() {
    let bench = by_hand("store-unplaced-unknown", &MEMBERS, &unchecked());
    let shown = wanted(bench.nav.store.homebrew.app(0).unwrap(), Running::of(&bench.app));
    let folders = |apps| {
        let source = Source { apps, ..source(&bench.app, Arc::default()) };
        let Found::Offer(Ok(offer)) = source.read(Need::Offer(Box::new(shown.clone()))) else { panic!("no offer") };
        offer.scripts[0].agreed.folders.clone()
    };
    assert_eq!((folders(None).len(), folders(Some(Arc::default())).len()), (0, 1));
}

#[test]
fn what_becomes_of_the_files_stays_with_its_warning() {
    let mut bench = by_hand("store-unplaced-extra", &MEMBERS, &unchecked());
    let shown = wanted(bench.nav.store.homebrew.app(0).unwrap(), Running::of(&bench.app));
    let extra = Line::alone("Not checked by this app", Tone::Plain);
    let sheet = bench.nav.store.work.sheet(Kind::Run(Run::new(shown, Some(extra))));
    bench.nav.open(Ask::Store(sheet));
    assert_eq!(lines(&prompt(&mut bench))[..2], [TOLD, "Undo puts them back"]);
}

#[test]
fn without_undo_the_first_question_is_red_and_the_run_asks_for_the_loss() {
    let settings = Settings { undo_space: no_undo(), ..unchecked() };
    let mut bench = by_hand("store-unplaced-lost", &MEMBERS, &settings);
    let sheet = sheet_of(&mut bench);
    let red = |sheet: &Prompt| {
        let bad = sheet.lines.iter().filter(|line| line.tone == Tone::Bad);
        bad.map(|line| line.text.clone()).collect::<Vec<_>>()
    };
    assert_eq!(red(&sheet), [TOLD, "Undo cannot keep them: no way back"]);
    assert_eq!(red_facts(&mut bench), [("Not put there by KGB".into(), "/_ds/LanternSync".into())]);
    answer(&mut bench, Key::Y);
    let sheet = question(&mut bench);
    assert_eq!(sheet.title, "Continue without undo?");
    assert_eq!(red(&sheet), ["main.srldr, own.bin", "Undo cannot keep them: no way back"]);
    answer(&mut bench, Key::B);
    finish(&mut bench);
    assert_eq!(on_card(&bench, OWN).as_deref(), Some(&b"old"[..]));
}

#[test]
fn only_the_apps_own_folder_is_named_and_only_for_a_signed_app() {
    let bench = placed("store-unplaced-folders", &[archived()], &[]);
    let (lamp, alone, firm) = ("/3ds/lamp/lamp.3dsx", "/3ds/alone.3dsx", "/luma/payloads/lamp.firm");
    let (rom, sound) = ("/roms/nds/lantern.nds", "/lantern-sync/sound/ctr/a.png");
    for path in [PROGRAM, lamp, alone, firm, rom, sound] {
        bench.app.sd.mkdirs(server::paths::parent(path)).unwrap();
        bench.app.sd.write_all(path, b"old").unwrap();
    }
    let shown = wanted(bench.nav.store.homebrew.app(0).unwrap(), Running::of(&bench.app));
    let noted = Noted::default();
    let named = |origin: Origin, into: &str, proof: &str| {
        let wanted = Wanted { origin, proofs: vec![Proof::Path(proof.into())], ..shown.clone() };
        let claims = Claims::new(bench.app.sd.as_ref(), &noted, &wanted, Allowance::default());
        claims.unplaced(&wanted, &[Effect::Fills(into), Effect::Fills(into)])
    };
    let cases = [
        ("/_ds", PROGRAM, Some("/_ds/LanternSync")),
        ("/", PROGRAM, Some("/_ds/LanternSync")),
        ("/_ds/LanternSync", PROGRAM, Some("/_ds/LanternSync")),
        ("/lantern-sync/sound", sound, Some("/lantern-sync/sound")),
        ("/", lamp, Some("/3ds/lamp")),
        ("/3ds", lamp, Some("/3ds/lamp")),
        // A folder without the app's name may be shared.
        ("/roms/nds", rom, None),
        ("/3ds", alone, None),
        ("/other", PROGRAM, None),
        ("/lantern-sync/video", sound, None),
        ("/_ds", "/_ds/LanternSync/gone.srldr", None),
        ("/luma/payloads", firm, None),
    ];
    for (into, proof, folder) in cases {
        assert_eq!(named(Origin::Table, into, proof), Vec::from_iter(folder), "{into} {proof}");
        assert!(named(Origin::Added("1".into()), into, proof).is_empty(), "{into} {proof}");
    }
}

#[test]
fn update_all_names_the_folder_too() {
    let mut bench = stood("store-unplaced-every", &trio(archived()), &BOTH);
    bench.app.sd.mkdirs("/_ds/LanternSync").unwrap();
    put(&mut bench, &[PROGRAM]);
    option(&mut bench, "Update all");
    let sheet = prompt(&mut bench);
    let button = sheet.confirm.as_ref().map(|yes| yes.label.as_str());
    assert_eq!((sheet.title.as_str(), button), ("Update 3 apps?", Some("Replace")));
    assert_eq!(lines(&sheet)[..2], [TOLD, "Undo puts them back"]);
    assert_eq!(value(&every_fact(&mut bench), "Not put there by KGB"), Some("/_ds/LanternSync"));
}
