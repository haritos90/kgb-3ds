use server::host::Site;
use server::store::Order;
use server::store::follow::Held;
use server::store::note::{Holder, Origin};
use server::store::script::{Plan, Step};
use ui::model::Key;

use super::*;
use crate::buttons::Buttons;
use crate::nav::Keys;
use crate::nav::store::orders::Placing;
use crate::nav::tests::answer;
use crate::remote::Source;
use crate::tests::{Bench, Fake, OWN, Served, answered, card, package};

/// Two files of another store's app; undo cannot keep `lost`.
fn theirs(lost: usize) -> Theirs {
    let holder = Some(Holder { origin: Origin::Added("1".into()), app: "Cedar Chat".into() });
    let held = |path: &str| Held { path: path.into(), holder: holder.clone() };
    Theirs { first: vec![held("/cedar/textures.bin"), held("/cedar/levels.bin")], count: 2, lost }
}

#[test]
fn what_undo_cannot_bring_back_of_others_files_is_told() {
    let told = |lost| {
        let lines = changing(&theirs(lost)).lines;
        lines.into_iter().filter(|line| line.tone == Tone::Bad).map(|line| line.text).collect::<Vec<_>>()
    };
    assert!(told(0).is_empty());
    assert_eq!(told(1), ["No way back for 1 item"]);
    assert_eq!(told(2), ["Undo cannot keep them: no way back"]);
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
        ids: Vec::new(),
        called: Vec::new(),
        is_step_back: false,
    };
    bench.nav.store.work.install(&bench.app, vec![Placing { order, is_plain: true }]);
    let words = |bench: &mut Bench| bench.screens().1.prompt.map(|prompt| prompt.lines[0].text.clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_mins(1);
    while words(&mut bench).is_none() {
        assert!(std::time::Instant::now() < deadline, "no question came");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let phase = |bench: &Bench| bench.app.store_runs()[0].look().phase;
    let open = phase(&bench);
    for key in [Key::Y, Key::B] {
        std::thread::sleep(crate::period::CONFIRM_GUARD);
        let bit = Buttons::from(key);
        bench.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page));
        assert_eq!(words(&mut bench).as_deref(), Some("Changes the game 0004000000055D00"), "{key:?}");
        assert_eq!(phase(&bench), open, "{key:?}");
    }
    answer(&mut bench, Key::B);
    assert_ne!(phase(&bench), open);
}
