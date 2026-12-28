//! An app that comes as a DS-type title, in parts.

use std::fs::{Permissions, set_permissions};
use std::os::unix::fs::PermissionsExt;

use server::homebrew::known::TWILIGHT_TITLE;
use ui::model::TitleDetail;

use super::super::games::first_option;
use super::*;

const PROGRAM: &str = "/_nds/TWiLightMenu/main.srldr";

/// The menu's row; its first script places its program.
fn menu_app() -> Made {
    let details = script("Menu", &[download("main.srldr", PROGRAM)]);
    Made { name: "TWiLight Menu++", version: "v27.25.1", ids: "", files: PROGRAM, details }
}

/// The console with the title, the program, both or none.
fn change(bench: &mut Bench, has_title: bool, has_program: bool) {
    if has_program {
        bench.app.sd.mkdirs("/_nds/TWiLightMenu").unwrap();
        bench.app.sd.write_all(PROGRAM, &vec![0; 20 << 10]).unwrap();
    } else {
        bench.app.sd.remove_file(PROGRAM).ok();
    }
    let title = Installed { id: TWILIGHT_TITLE, media: Media::Nand, version: 0, product: "SRLA" };
    relist(bench, if has_title { std::slice::from_ref(&title) } else { &[] });
    bench.nav.titles.reload_homebrew();
    settle(bench);
}

/// The one title's card in Titles.
fn title_card(bench: &mut Bench) -> TitleDetail {
    bench.tap(Touch::Tab(Tab::Titles));
    let Bottom::TitlePanel(panel) = bench.screens().1.body else { panic!("not the title's card") };
    bench.tap(Touch::Tab(Tab::Homebrew));
    panel.item.expect("a title")
}

#[test]
fn an_app_in_parts_says_which_is_missing_and_install_mends_it() {
    let mut bench = placed("store-broken", &[menu_app()], &[("main.srldr", &vec![0; 20 << 10])]);
    assert_eq!(standing(&mut bench), Standing::Absent);
    change(&mut bench, false, true);
    assert_eq!(standing(&mut bench), Standing::NoTitle, "its files alone");
    assert_eq!(first_option(&mut bench).0, "Install");
    let StoreItem::App(app) = card(&mut bench) else { panic!("not an app") };
    assert_eq!(app.standing, Standing::NoTitle);
    assert_eq!(value(&details(&mut bench), "Status"), Some("App missing"));

    change(&mut bench, true, true);
    assert_eq!((standing(&mut bench), title_card(&mut bench).state), (Standing::Installed, None));
    assert_ne!(first_option(&mut bench).0, "Install");

    change(&mut bench, true, false);
    assert_eq!(standing(&mut bench), Standing::NoFiles, "its title alone");
    assert_eq!(title_card(&mut bench).state, Some(Line::new("Files missing", Tone::Warn)));
    let shown = wanted(bench.nav.store.homebrew.app(0).unwrap(), Running::of(&bench.app));
    assert_eq!(shown.standing, server::store::Standing::Absent, "nothing asks to install it again");
    run(&mut bench, "Install");
    finish(&mut bench);
    assert_eq!((standing(&mut bench), title_card(&mut bench).state), (Standing::Installed, None), "mended");

    change(&mut bench, false, false);
    assert_eq!(standing(&mut bench), Standing::Absent, "nothing of it is left");
}

#[test]
fn an_app_keeps_its_state_while_the_titles_in_nand_will_not_list() {
    let mut bench = placed("store-broken-nand", &[menu_app()], &[]);
    change(&mut bench, true, true);
    bench.relist_without_nand(&[]);
    bench.nav.titles.reload_homebrew();
    settle(&mut bench);
    assert_eq!(standing(&mut bench), Standing::Installed, "as last read");
    change(&mut bench, false, true);
    assert_eq!(standing(&mut bench), Standing::NoTitle, "once all are listed again");
}

#[test]
fn files_the_card_does_not_tell_of_are_neither_there_nor_missing() {
    let mut bench = placed("store-broken-unread", &[menu_app()], &[]);
    change(&mut bench, true, true);
    let folder = root("store-broken-unread").join("_nds/TWiLightMenu");
    set_permissions(&folder, Permissions::from_mode(0o000)).unwrap();
    bench.nav.titles.reload_homebrew();
    settle(&mut bench);
    let told = (standing(&mut bench), title_card(&mut bench).state);
    set_permissions(&folder, Permissions::from_mode(0o755)).unwrap();
    assert_eq!(told, (Standing::Installed, Some(Line::new("Files not read", Tone::Muted))));
    change(&mut bench, true, true);
    assert_eq!(title_card(&mut bench).state, None, "read again");
}
