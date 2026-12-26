//! A question's words keep a file's ending in sight.

use server::failure::Failure;
use server::files::Weight;
use server::storage::{Change, OnClash, Unpack};
use ui::Canvas;
use ui::canvas::record;
use ui::font::BODY;
use ui::screens::{BOTTOM, NAMES_ROOM, TOP, draw_bottom, draw_top};

use super::Ask;
use crate::nav::files::clash::Clash;
use crate::nav::files::counting::Counting;
use crate::nav::files::edit::{Changed, Entering, Then, Unsaved};
use crate::nav::files::prompts::{Blocked, Undone};
use crate::nav::unlock::Gate;
use crate::tests::{Bench, answered};

const START: &str = "Harbor";
const NAME: &str = "Harbor Lights - The Keeper of the Northern Road (Europe) (En,Fr,De) (Rev 12).sav";
const ENDING: &str = ".sav";

/// The texts drawn for `ask` that name the file.
fn named(bench: &mut Bench, ask: Ask) -> Vec<String> {
    bench.nav.open(ask);
    drawn(bench, START)
}

/// The touch screen's texts that hold `part`.
pub(in crate::nav) fn drawn(bench: &mut Bench, part: &str) -> Vec<String> {
    let (_, bottom) = bench.screens();
    texts(part, || draw_bottom(&mut Canvas::new(BOTTOM.0, BOTTOM.1), &bottom))
}

/// The top screen's texts that hold `part`.
pub(in crate::nav) fn drawn_above(bench: &mut Bench, part: &str) -> Vec<String> {
    let (top, _) = bench.screens();
    texts(part, || draw_top(&mut Canvas::new(TOP.0, TOP.1), &top))
}

fn texts(part: &str, draw: impl FnOnce()) -> Vec<String> {
    record::start();
    draw();
    let (_, drawn) = record::finish_with_texts();
    drawn.into_iter().map(|drawn| drawn.text).filter(|text| text.contains(part)).collect()
}

#[test]
fn a_question_about_a_file_shows_how_its_long_name_ends() {
    let mut bench = Bench::new("asks-file-names", Some(&answered()));
    let path = format!("/saves/{NAME}");
    let one = || vec![path.clone()];
    let (weight, undone) = (Weight::default(), Undone::Off);
    let change = || Change::Move { sources: one(), target: "/to".into(), on_clash: OnClash::Fail };
    let rename = Change::Rename { from: path.clone(), to: format!("/saves/{START} Lights (2){ENDING}") };
    let Gate::Shut(unlock) = Gate::of(&bench.app, change()) else { panic!("the change needs no keys") };
    let blocked = |why| Ask::Blocked { name: NAME.into(), why };
    let asks = vec![
        ("delete", Ask::Delete { paths: one(), folders: 0, weight, undone, unweighed: None, icons: Some(0) }),
        ("long delete", Ask::DeleteLong { paths: one(), weight, undone }),
        ("forget", Ask::ForgetUndo { id: 0, paths: one(), folders: 0, weight, tickets: 0 }),
        (
            "install",
            Ask::Install {
                paths: one(),
                deletes_source: false,
                charge: None,
                skipped: vec![NAME.into()],
                older: None,
                counts: Counting::default(),
            },
        ),
        ("clash", Ask::Clash(Clash::for_test(NAME))),
        ("unreadable", blocked(Blocked::Unreadable)),
        ("not installed", blocked(Blocked::Install(Failure::NoThread))),
        ("download", Ask::DeleteDownload { id: "A1".into(), name: NAME.into(), size: 1 }),
        ("save", Ask::SaveChanges(Unsaved::new(&bench.app, &path, Then::Close))),
        ("replace", Ask::ReplaceChanged(Changed::for_test(&path))),
        ("edit", Ask::EditNand(Entering::for_test(&path))),
        ("title data", Ask::ChangeTitleData(change())),
        ("icons", Ask::BreakIcons { change: rename, icons: 1 }),
        ("keys", Ask::Unlock(unlock)),
        ("link", Ask::InstallLinks { links: vec![format!("http://192.168.1.20/{}", NAME.replace(' ', "_"))] }),
    ];
    let shown: Vec<_> = asks.into_iter().map(|(which, ask)| (which, named(&mut bench, ask))).collect();
    let is_told = |texts: &[String]| !texts.is_empty() && texts.iter().all(|text| text.ends_with(ENDING));
    let hidden: Vec<_> = shown.iter().filter(|(_, texts)| !is_told(texts)).collect();
    assert!(hidden.is_empty(), "{hidden:#?}");
    let extract = Ask::Extract { path, contents: None, free: None, how: Unpack::default() };
    let named = named(&mut bench, extract);
    let [name, folder] = named.as_slice() else { panic!("{named:?}") };
    assert!(name.ends_with(ENDING) && folder.ends_with("(Rev 12)"), "{named:?}");
}

/// Names as long as `NAME`, with the parts that differ.
pub(in crate::nav) fn renames() -> Vec<([String; 2], [&'static str; 2])> {
    let parts = [["12", "13"], [ENDING, ".bak"], ["Keeper", "Baker"], ["En", "It"], ["Lights", "Nights"]];
    parts.into_iter().map(|[old, new]| ([NAME.into(), NAME.replace(old, new)], [old, new])).collect()
}

/// Whether a question shows how each part starts.
pub(in crate::nav) fn is_told(bench: &mut Bench, parts: [&str; 2]) -> bool {
    let texts = drawn(bench, "").join(" ");
    parts.iter().all(|part| texts.contains(&part[..2]))
}

#[test]
fn a_rename_is_asked_as_one_sentence_while_its_row_holds_it() {
    let mut bench = Bench::new("asks-short-renames", Some(&answered()));
    let mut held = [0, 0];
    for longer in 0..20 {
        let old = format!("{START}{}{ENDING}", "s".repeat(longer));
        let change = || Change::Rename { from: format!("/saves/{old}"), to: "/saves/Quay.sav".into() };
        let sentence = format!("Rename {old} to Quay.sav");
        let is_held = BODY.width(&sentence) <= NAMES_ROOM;
        let shown = if is_held { vec![sentence] } else { vec![old.clone(), "New name: Quay.sav".into()] };
        for ask in [Ask::BreakIcons { change: change(), icons: 1 }, Ask::ChangeTitleData(change())] {
            bench.nav.open(ask);
            let mut texts = drawn(&mut bench, START);
            texts.extend(drawn(&mut bench, "New name"));
            assert_eq!(texts, shown);
        }
        held[usize::from(is_held)] += 1;
    }
    assert!(held.iter().all(|count| *count > 0), "{held:?}");
}

#[test]
fn a_question_about_a_rename_shows_what_it_changes() {
    let mut bench = Bench::new("asks-renames", Some(&answered()));
    let mut hidden = Vec::new();
    for (names, parts) in renames() {
        let change = || {
            let [from, to] = names.each_ref().map(|name| format!("/saves/{name}"));
            Change::Rename { from, to }
        };
        let Gate::Shut(unlock) = Gate::of(&bench.app, change()) else { panic!("the change needs no keys") };
        let asks = [
            ("icons", Ask::BreakIcons { change: change(), icons: 1 }),
            ("title data", Ask::ChangeTitleData(change())),
            ("keys", Ask::Unlock(unlock)),
        ];
        for (which, ask) in asks {
            bench.nav.open(ask);
            if !is_told(&mut bench, parts) {
                hidden.push((which, parts, drawn(&mut bench, START)));
            }
        }
    }
    assert!(hidden.is_empty(), "{hidden:#?}");
}
