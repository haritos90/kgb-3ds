use server::host::Site;
use server::store::follow::Held;
use server::store::note::{Holder, Origin};
use server::store::script::{Plan, Step};
use server::store::{Agreed, Order};
use ui::model::Key;

use super::*;
use crate::buttons::Buttons;
use crate::nav::Keys;
use crate::nav::store::orders::Placing;
use crate::nav::tests::{answer, pass_guard};
use crate::remote::Source;
use crate::tests::{Bench, Fake, OWN, Served, answered, card, package, wait_until};

/// Two files of another app, the first `lost` past undo.
fn theirs(lost: usize) -> Theirs {
    let holder = Some(Holder { origin: Origin::Added("1".into()), app: "Cedar Chat".into() });
    let held = |(at, path): (usize, &str)| Held { path: path.into(), holder: holder.clone(), is_lost: at < lost };
    let first = ["/cedar/textures.bin", "/cedar/levels.bin"].into_iter().enumerate().map(held).collect();
    Theirs { first, count: 2, placed: 2, lost, has_undo: lost == 0, is_replaced: true }
}

/// Files that nobody's note has, under `paths`.
fn unplaced(paths: &[&str], is_replaced: bool) -> Theirs {
    let first = paths.iter().map(|path| Held { path: (*path).into(), holder: None, is_lost: false }).collect();
    Theirs { first, count: paths.len(), placed: 0, lost: 0, has_undo: true, is_replaced }
}

/// The question's title, button and lines.
fn told(theirs: &Theirs) -> (&'static str, &'static str, Vec<String>) {
    let Wording { title, yes, lines, .. } = changing(theirs, "Lantern Sync");
    (language::text(title), language::text(yes), lines.into_iter().map(|line| line.text).collect())
}

#[test]
fn files_that_kgb_did_not_place_are_counted_and_the_button_names_the_act() {
    let files = ["/lantern/a.bin", "/lantern/b.bin"];
    assert_eq!(
        told(&unplaced(&files, true)),
        (
            "Replace files?",
            "Replace",
            [
                "2 files are on the card already. KGB did not put them there.",
                "Lantern Sync writes its own over them",
                "Undo puts them back",
                "Cancel ends the install",
            ]
            .map(Into::into)
            .to_vec()
        )
    );
    let (title, yes, lines) = told(&unplaced(&files[..1], false));
    assert_eq!((title, yes, lines[1].as_str()), ("Change files?", "Continue", "Lantern Sync replaces or deletes it"));
    assert_eq!(lines[0], "1 file is on the card already. KGB did not put it there.");
    assert_eq!(told(&theirs(0)).2[0], "2 files belong to other apps");
}

#[test]
fn a_file_that_goes_for_good_is_red_above_and_comes_first() {
    let FactGroup { facts, toned, .. } = changing(&theirs(1), "Lantern Sync").facts;
    assert_eq!(facts[0].value, "Cedar Chat · /cedar/textures.bin");
    assert_eq!((facts.len(), toned), (2, vec![(0, Tone::Bad)]));
}

#[test]
fn what_undo_cannot_bring_back_of_others_files_is_told() {
    let told = |lost| {
        let lines = changing(&theirs(lost), "Lantern Sync").lines;
        lines.into_iter().filter(|line| line.tone == Tone::Bad).map(|line| line.text).collect::<Vec<_>>()
    };
    assert!(told(0).is_empty());
    assert_eq!(told(1), ["No way back for 1 item"]);
    assert_eq!(told(2), ["Undo cannot keep them: no way back"]);
}

#[test]
fn a_moved_file_is_told_neither_lost_nor_brought_back_without_undo() {
    let moved = Theirs { has_undo: false, ..unplaced(&["/lantern/a.bin"], false) };
    let (_, _, lines) = told(&moved);
    assert_eq!(lines[1..], ["Lantern Sync replaces or deletes it", "Cancel ends the install"]);
}

#[test]
fn a_package_for_another_game_names_it_or_its_id() {
    let words = |name: Option<&str>| {
        let Wording { lines, facts, .. } =
            joining(&Changed { game: 0x0004_0000_0005_5D00, name: name.map(Into::into) });
        (lines[0].text.clone(), facts.facts.iter().map(|fact| fact.value.clone()).collect::<Vec<_>>())
    };
    let id = "0004000000055D00";
    assert_eq!(
        words(Some("Lantern Bay")),
        ("Changes the game Lantern Bay".into(), vec!["Lantern Bay".into(), id.into()])
    );
    assert_eq!(words(None), (format!("Changes the game {id}"), vec![id.into()]));
}

#[test]
fn a_page_neither_agrees_to_nor_declines_a_change_to_a_game() {
    let (link, path) = ("https://example.com/part.cia", "/part.cia");
    let mut part = package();
    part[0x21CC..][..8].copy_from_slice(&0x0004_000E_0005_5D00u64.to_be_bytes());
    let mut bench = Bench::on_card(card("store-game-page"), &answered(), Fake::installed(OWN, Served::new()));
    let length = Some(part.len() as u64);
    bench.fake.host.sites.serve(link, Site::Body { bytes: part, length });
    let steps = vec![
        Step::Download { link: link.into(), to: path.into() },
        Step::Install { package: path.into() },
        Step::Delete { path: path.into() },
    ];
    let order = Order {
        origin: Origin::Table,
        app: "Lantern Sync".into(),
        script: "part.cia".into(),
        version: "1.0".into(),
        released: "2026-05-01".into(),
        plan: Plan { steps, ..Plan::default() },
        named: Vec::new(),
        gone: Vec::new(),
        ids: Vec::new(),
        installed: String::new(),
        called: Vec::new(),
        titles: Vec::new(),
        agreed: Agreed::default(),
        is_step_back: false,
    };
    bench.nav.store.work.install(&bench.app, vec![Placing { order, is_plain: true }]);
    let words = |bench: &mut Bench| bench.screens().1.prompt.map(|prompt| prompt.lines[0].text.clone());
    wait_until(|| words(&mut bench).is_some(), "no question came");
    let phase = |bench: &Bench| bench.app.store_runs()[0].look().phase;
    let open = phase(&bench);
    for key in [Key::Y, Key::B] {
        pass_guard(&mut bench);
        let bit = Buttons::from(key);
        bench.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page));
        assert_eq!(words(&mut bench).as_deref(), Some("Changes the game 0004000000055D00"), "{key:?}");
        assert_eq!(phase(&bench), open, "{key:?}");
    }
    answer(&mut bench, Key::B);
    assert_ne!(phase(&bench), open);
}
