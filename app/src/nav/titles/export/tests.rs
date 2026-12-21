//! Exporting a title's icon and ExeFS files from Titles.

use server::lock::LockExt;
use server::paths;
use server::platform::{ExefsPart, Title};
use server::state::{Finished, JobEnd, Kind};
use server::titles::export;
use ui::model::{Bottom, Key, Tab, Touch};

use crate::nav::Flow;
use crate::nav::tests::{confirm, on, prompt, words};
use crate::nav::titles::launch::tests::{installed, pick};
use crate::platform::Platform;
use crate::tests::Bench;

const GAME: u64 = 0x0004_0000_0012_6300;
const NAME: &str = "Harbor Lights 3D";
const ICON: &[u8] = b"SMDH icon bytes";
const CODE: &[u8] = b"code segment";
/// Export's place in the game card's menu.
const EXPORT_ROW: usize = 2;

/// Titles on the card's game, with an icon and code.
fn on_card(name: &str) -> Bench {
    let mut bench = on(name, Tab::Home);
    installed(&bench, &[]);
    bench.fake.listing().set_card(Some(Title { id: GAME, name: NAME.into(), ..Title::default() }));
    *bench.fake.exefs.locked() = vec![(ExefsPart::Icon, ICON.to_vec()), (ExefsPart::Code, CODE.to_vec())];
    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens();
    pick(&mut bench, NAME);
    bench
}

/// Export chosen from the card's menu.
fn ask_export(bench: &mut Bench) {
    bench.press(Key::A);
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("not a menu") };
    let row = &menu.rows.rows[EXPORT_ROW];
    assert_eq!((row.name.as_str(), row.is_enabled), ("Export", true));
    bench.tap(Touch::Row(EXPORT_ROW));
}

/// The files in the title's export folder, by name.
fn exported(bench: &Bench) -> Vec<(String, Vec<u8>)> {
    let folder = export::folder(GAME);
    let mut names = Vec::new();
    let listed = bench.app.sd.list(&folder, &mut |entry| {
        names.push(entry.name);
        true
    });
    let read = |name: String| {
        let mut file = bench.app.sd.open(&paths::join(&folder, &name)).unwrap();
        let mut bytes = vec![0; file.size() as usize];
        file.read_at(0, &mut bytes).unwrap();
        (name, bytes)
    };
    names.sort();
    listed.map_or_else(|_| Vec::new(), |()| names.into_iter().map(read).collect())
}

fn export_ends(bench: &Bench) -> Vec<JobEnd> {
    let ended = |finished: Finished| match finished {
        Finished::Job(job) if job.job.kind == Kind::Export => Some(job.end),
        _ => None,
    };
    bench.app.state.finished().into_iter().filter_map(ended).collect()
}

#[test]
fn the_card_game_exports_its_icon_into_its_id_folder() {
    let mut bench = on_card("export-card");
    ask_export(&mut bench);
    let asked = prompt(&mut bench);
    let (title, name, lines) = words(&asked);
    assert_eq!((title.as_str(), name.as_str()), ("Export?", NAME));
    assert_eq!(lines.concat(), export::folder(GAME));
    let ticks: Vec<(&str, &str, bool)> =
        asked.choices.iter().map(|tick| (tick.label.as_str(), tick.value.as_str(), tick.is_on)).collect();
    assert_eq!(ticks, [("Icon", "icon.smdh", true), ("ExeFS files", "", false)]);
    assert!(matches!(confirm(&mut bench), Flow::Stay));
    assert_eq!(exported(&bench), [("icon.smdh".to_string(), ICON.to_vec())]);
    assert_eq!(export_ends(&bench), [JobEnd::Done]);
    assert_eq!(bench.logged(), format!("EXPORT {NAME} 15B"));
}

#[test]
fn the_exefs_tick_adds_each_file_the_title_has() {
    let mut bench = on_card("export-exefs");
    ask_export(&mut bench);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert!(prompt(&mut bench).choices[1].is_on, "A ticks the row under the cursor");
    confirm(&mut bench);
    let names: Vec<String> = exported(&bench).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, [".code", "icon", "icon.smdh"], "a file the title lacks is left out");
}

#[test]
fn with_nothing_ticked_the_question_stays() {
    let mut bench = on_card("export-nothing");
    ask_export(&mut bench);
    bench.press(Key::A);
    confirm(&mut bench);
    assert!(bench.nav.ask.is_some(), "the question stays open");
    assert!(exported(&bench).is_empty() && export_ends(&bench).is_empty());
}
