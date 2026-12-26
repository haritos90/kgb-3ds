//! Apps and games named by their file keep its ending.

use std::sync::Arc;

use server::ds::twilight::rename::Rename;
use server::loader::LAUNCHER_TITLE;
use server::lock::LockExt;
use ui::model::{Key, Tab, Touch};

use super::{HOMEBREW_CHIP, installed, launch, menu, pick, program};
use crate::nav::Ask;
use crate::nav::confirm::tests::{drawn, is_told, renames};
use crate::nav::tests::on;
use crate::nav::titles::launch::{Launch, Start};
use crate::tests::Bench;
use crate::whole::FsExt;

const START: &str = "Harbor";
const FILE: &str = "Harbor Lights - The Keeper of the Northern Road (Homebrew) (Rev 12).3dsx";

/// A card with only the long-named program, holding `bytes`.
fn on_file(name: &str, bytes: &[u8]) -> Bench {
    let mut bench = on(name, Tab::Home);
    bench.app.sd.write_all(&format!("/3ds/{FILE}"), bytes).unwrap();
    bench.fake.loader.locked().answers = true;
    installed(&bench, &[LAUNCHER_TITLE]);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(HOMEBREW_CHIP));
    bench.screens();
    pick(&mut bench, FILE);
    bench
}

/// The file as the question over the page names it.
fn asked(bench: &mut Bench) -> String {
    drawn(bench, START).pop().unwrap()
}

#[test]
fn an_app_without_a_title_is_asked_about_by_how_its_file_ends() {
    let mut bench = on_file("launch-long-name", &program());
    launch(&mut bench);
    let starts = asked(&mut bench);
    bench.press(Key::B);
    bench.press(Key::A);
    let delete = menu(&mut bench).iter().position(|(row, _)| row == "Delete").unwrap();
    bench.tap(Touch::Row(delete));
    let goes = asked(&mut bench);
    let mut broken = on_file("launch-long-broken", b"3DS");
    launch(&mut broken);
    let texts = [starts, goes, asked(&mut broken)];
    assert!(texts.iter().all(|text| text.contains("12).3dsx")), "{texts:?}");
}

#[test]
fn a_game_files_name_ends_in_sight_beside_an_icon_and_a_title_ends_as_before() {
    let mut bench = on("launch-long-game", Tab::Titles);
    let mut asked = |name: &str, file: &str| {
        let icon = Some(Arc::from(vec![0; 48 * 48]));
        let start = Start::DsGame { path: format!("/roms/nds/{file}") };
        bench.nav.open(Ask::Launch(Launch { name: name.into(), start, icon, jobs: 0 }));
        drawn(&mut bench, START).remove(0)
    };
    let file = "Harbor Lights - The Keeper of the Northern Road (Europe).nds";
    assert!(asked(file, file).ends_with("(Europe).nds"));
    assert!(asked("Harbor Lights: The Keeper of the Northern Road", file).ends_with('…'));
}

#[test]
fn a_rename_to_launch_shows_what_it_changes() {
    let mut bench = on("launch-long-rename", Tab::Titles);
    let mut hidden = Vec::new();
    for (names, parts) in renames() {
        // A name without spaces has no place to break.
        for [name, new] in [names.clone(), names.map(|name| name.replace(' ', "_"))] {
            for folder in [None, Some("/roms/nds".to_string())] {
                let moves = vec![(format!("/roms/{name}"), format!("/roms/nds/{new}"))];
                let start = Start::Rename { rename: Rename { moves, folder, kinds: Vec::new() } };
                let icon = Some(Arc::from(vec![0; 48 * 48]));
                bench.nav.open(Ask::Launch(Launch { name: name.clone(), start, icon, jobs: 0 }));
                if !is_told(&mut bench, parts) {
                    hidden.push((parts, drawn(&mut bench, "ar")));
                }
            }
        }
    }
    assert!(hidden.is_empty(), "{hidden:#?}");
}

#[test]
fn a_programs_options_head_it_by_how_its_file_ends() {
    let mut bench = on_file("program-long-name", &program());
    bench.press(Key::A);
    let head = drawn(&mut bench, START);
    assert!(head[0].ends_with("12).3dsx"), "{head:?}");
}
