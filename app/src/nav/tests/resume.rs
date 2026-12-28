//! An update's restart reopens the tab it was left on.

use server::state::UpdateNote;
use ui::model::Tab;

use super::on;
use crate::tests::Bench;
use crate::update;

/// The tab `note` opens, the same from every tab.
fn reopened(bench: &mut Bench, note: &UpdateNote) -> Tab {
    let opened: Vec<Tab> = Tab::ALL
        .into_iter()
        .map(|from| {
            bench.nav.tab = from;
            bench.nav.restore(note);
            bench.nav.tab
        })
        .collect();
    assert!(opened.iter().all(|tab| *tab == opened[0]), "{opened:?}");
    opened[0]
}

#[test]
fn a_note_of_a_five_tab_version_reopens_the_tab_at_its_place() {
    let mut bench = on("resume-placed", Tab::Home);
    // The second was Activity, now part of the first.
    let five = [Tab::Home, Tab::Home, Tab::Titles, Tab::Files, Tab::System];
    for (at, tab) in five.into_iter().enumerate() {
        let note = UpdateNote::parse(&format!("{at}\n0.34.10\n2048\n1500\n192.168.1.20\n"));
        assert_eq!(reopened(&mut bench, &note), tab, "place {at}");
    }
}

#[test]
fn a_note_this_version_leaves_reopens_each_tab() {
    let mut bench = on("resume-named", Tab::Home);
    for tab in Tab::ALL {
        bench.nav.tab = tab;
        update::leave_note(bench.app.sd.as_ref(), &UpdateNote::leaving(bench.nav.tab_name(), None));
        let note = update::take_note(bench.app.sd.as_ref()).unwrap();
        assert_eq!(reopened(&mut bench, &note), tab);
    }
}

#[test]
fn every_tab_keeps_the_name_a_note_gives_it() {
    let names = ["home", "titles", "files", "music", "homebrew", "store", "system"];
    assert_eq!(Tab::ALL.map(update::tab_name), names);
}

#[test]
fn an_unknown_name_or_a_place_past_five_opens_the_first_tab() {
    let mut bench = on("resume-unknown", Tab::Home);
    // "activity" is what a version with seven tabs left.
    for line in ["activity", "radio", "Music", "5", "17", "-1", ""] {
        let note = UpdateNote::parse(&format!("{line}\n0.34.10\n"));
        assert_eq!(reopened(&mut bench, &note), Tab::Home, "{line:?}");
    }
}
