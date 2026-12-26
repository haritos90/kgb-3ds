//! Titles while those in system memory will not list.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use server::failure::Failure;
use server::loader::LAUNCHER_TITLE;
use server::lock::LockExt;
use server::platform::{Media, Power};
use ui::Label;
use ui::model::{Key, Tab, Top, Touch};

use super::ds::{GAME, NAME, header};
use super::{SOME_GAME, TOOL, menu, pick, powered, program, refused, shown};
use crate::language;
use crate::nav::files::edit::tests::type_by_touch;
use crate::nav::tests::shoulders::together;
use crate::nav::tests::{confirm, on, prompt};
use crate::nav::titles::page::Page;
use crate::nav::typing::Searches;
use crate::tests::{Bench, Installed, name};
use crate::whole::FsExt;

const SYSTEM_TITLE: u64 = 0x0004_0010_0002_1800;
const UNREAD: &str = "System memory not read";

fn held(id: u64, media: Media) -> Installed {
    Installed { id, media, version: 0, product: "CTR-P-CTAP" }
}

/// Titles with `TOOL`, a DS game and `ids` on SD.
fn partly(test: &str, ids: &[u64]) -> Bench {
    let mut bench = on(test, Tab::Home);
    let sd = bench.app.sd.as_ref();
    sd.write_all(TOOL, &program()).unwrap();
    sd.mkdirs("/roms/nds").unwrap();
    sd.write_all(GAME, &header()).unwrap();
    bench.fake.loader.locked().answers = true;
    let titles: Vec<Installed> = ids.iter().map(|id| held(*id, Media::Sd)).collect();
    bench.relist_without_nand(&titles);
    bench.tap(Touch::Tab(Tab::Titles));
    // One frame reads the files, the next takes them.
    bench.screens();
    bench
}

/// The strip's note, and what an empty list says.
fn told(bench: &mut Bench) -> (String, String) {
    let Top::Titles(list) = bench.screens().0.body else { panic!("not the Titles list") };
    (list.summary, list.empty)
}

/// Launch chosen for the row `name`.
fn launch(bench: &mut Bench, name: &str) {
    pick(bench, name);
    bench.press(Key::A);
    assert!(menu(bench)[0].1, "Launch is offered");
    bench.press(Key::A);
}

#[test]
fn what_was_read_is_listed_beside_the_word_on_what_was_not() {
    let mut bench = partly("partly-listed", &[SOME_GAME]);
    let rows = shown(&mut bench);
    let read = [&name(SOME_GAME), "Tool.3dsx", NAME];
    assert!(read.iter().all(|name| rows.iter().any(|row| row == name)), "{rows:?}");
    assert_eq!(told(&mut bench).0, UNREAD);
    // Asked again, a pause after the last time.
    bench.nav.titles.list_pause = None;
    let asked = bench.fake.title_loads.load(Ordering::Relaxed);
    bench.screens();
    assert_eq!(bench.fake.title_loads.load(Ordering::Relaxed), asked + 1);
    bench.read_titles(&[held(SOME_GAME, Media::Sd), held(SYSTEM_TITLE, Media::Nand)]);
    assert!(shown(&mut bench).contains(&name(SYSTEM_TITLE)));
    assert!(told(&mut bench).0.ends_with(" MB"), "the size of all");
}

#[test]
fn a_key_narrows_what_was_read_and_what_comes_later() {
    let mut bench = partly("partly-search", &[SOME_GAME]);
    assert_eq!(shown(&mut bench).len(), 3);
    let every = bench.nav.titles.every_look.clone();
    together(&mut bench);
    type_by_touch(&mut bench, "tool");
    assert_eq!((shown(&mut bench), told(&mut bench).0), (vec!["Tool.3dsx".to_string()], UNREAD.into()));
    let looks = &bench.nav.titles.every_look;
    assert!(looks.len() == every.len() && looks.iter().zip(&every).all(|(now, first)| Arc::ptr_eq(now, first)));
    // Asked again while the keys are open.
    bench.nav.titles.list_pause = None;
    let asked = bench.fake.title_loads.load(Ordering::Relaxed);
    bench.screens();
    assert_eq!(bench.fake.title_loads.load(Ordering::Relaxed), asked + 1);
    bench.read_titles(&[held(SOME_GAME, Media::Sd), held(SYSTEM_TITLE, Media::Nand)]);
    assert_eq!(shown(&mut bench), ["Tool.3dsx"], "still narrowed");
    assert_ne!(told(&mut bench).0, UNREAD);
    bench.press(Key::B);
    let rows = shown(&mut bench);
    let all = [&name(SOME_GAME), &name(SYSTEM_TITLE), "Tool.3dsx", NAME];
    assert!(all.iter().all(|name| rows.iter().any(|row| row == name)), "{rows:?}");
}

#[test]
fn an_empty_list_says_what_was_not_read() {
    let mut bench = on("partly-empty", Tab::Home);
    bench.relist_without_nand(&[]);
    bench.tap(Touch::Tab(Tab::Titles));
    assert_eq!((shown(&mut bench).len(), told(&mut bench).1), (0, UNREAD.to_string()));
    bench.nav.titles.search_for("quarry");
    assert_eq!(told(&mut bench).1, UNREAD, "what is missing may match");
    bench.nav.titles.search_for("");
    bench.read_titles(&[]);
    assert_eq!(told(&mut bench), (String::new(), "No titles".into()));
}

#[test]
fn a_listed_games_menu_is_whole_and_opens_its_save_data() {
    let mut bench = partly("partly-menu", &[SOME_GAME]);
    pick(&mut bench, &name(SOME_GAME));
    bench.press(Key::A);
    let rows = menu(&mut bench);
    let lit = |label| rows.iter().find(|row| row.0 == language::string(label)).map(|row| row.1);
    let labels = [Label::TitleLaunch, Label::TitleSaveData, Label::TitleUninstall];
    assert_eq!(labels.map(lit), [Some(true); 3], "{rows:?}");
    let at = rows.iter().position(|row| row.0 == language::string(Label::TitleSaveData)).unwrap();
    bench.tap(Touch::Row(at));
    bench.screens();
    assert!(bench.nav.titles.page == Page::SaveData);
}

#[test]
fn what_was_read_starts_and_what_was_not_is_not_told_as_missing() {
    let mut bench = partly("partly-launch", &[SOME_GAME]);
    launch(&mut bench, &name(SOME_GAME));
    prompt(&mut bench);
    confirm(&mut bench);
    assert_eq!(powered(&bench), [Power::Launch(SOME_GAME, Media::Sd)]);
    let mut bench = partly("partly-launch-3dsx", &[LAUNCHER_TITLE]);
    launch(&mut bench, "Tool.3dsx");
    prompt(&mut bench);
    confirm(&mut bench);
    assert_eq!(powered(&bench), [Power::Launch(LAUNCHER_TITLE, Media::Sd)]);
    // What starts these two may be in system memory.
    let unread = Failure::TitlesUnread;
    let unread = (language::cause(&unread.into()), language::advice(unread));
    let mut bench = partly("partly-launch-unread", &[SOME_GAME]);
    for name in ["Tool.3dsx", NAME] {
        launch(&mut bench, name);
        assert_eq!(refused(&mut bench), unread, "{name}");
        bench.press(Key::B);
    }
}
