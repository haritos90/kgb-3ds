use server::config::{ScreenshotKeys, Settings};
use server::state::{Job, Kind, Reach, Subject};
use ui::model::controls::screenshot;
use ui::model::{Bottom, Held, Key, MenuRow, Tab, Top};

use super::light;
use crate::nav::files::actions::Action;
use crate::nav::tests::{choose, files, on};
use crate::tests::{Bench, answered};

/// The keys row's name on the Settings page.
const KEYS_ROW: &str = "Screenshot keys";
/// Enough steps to pass every Settings row.
const MOST_STEPS: usize = 40;

/// Answered settings with `keys` chosen.
fn shooting_with(keys: ScreenshotKeys) -> Settings {
    Settings { screenshot_keys: keys, ..answered() }
}

/// The keys the top screen names for a screenshot.
fn named(bench: &mut Bench) -> Option<[Key; 2]> {
    bench.screens().0.screenshot
}

/// The Settings row under the cursor.
fn current(bench: &mut Bench) -> MenuRow {
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("not a menu") };
    menu.rows.cursor.map(|at| menu.rows.rows[at].clone()).expect("a cursor")
}

/// Opens Settings and moves to the keys row.
fn keys_row(bench: &mut Bench) -> MenuRow {
    bench.press(Key::Down);
    bench.press(Key::A);
    for _ in 0..MOST_STEPS {
        let row = current(bench);
        if row.name == KEYS_ROW {
            return row;
        }
        bench.press(Key::Down);
    }
    panic!("no {KEYS_ROW} row")
}

#[test]
fn the_screenshot_keys_follow_the_setting_and_the_console() {
    let mut chosen = Bench::new("keys-chosen", Some(&shooting_with(ScreenshotKeys::ZlAndZr)));
    assert_eq!(named(&mut chosen), Some(screenshot::ZL_ZR));
    let mut plain = Bench::new("keys-default", Some(&answered()));
    assert_eq!(named(&mut plain), Some(screenshot::X_Y));
    // An old 3DS shoots with X and Y.
    let mut old = Bench::old_3ds("keys-old", &shooting_with(ScreenshotKeys::ZlAndZr));
    assert_eq!(named(&mut old), Some(screenshot::X_Y));
}

#[test]
fn an_old_3ds_greys_the_keys_row_and_names_why() {
    let mut new = on("keys-row-new", Tab::System);
    let row = keys_row(&mut new);
    assert!(row.is_enabled && row.note.is_empty(), "{row:?}");
    assert_eq!(row.value, "X + Y");
    let mut old = Bench::old_3ds("keys-row-old", &answered());
    old.press(Key::L);
    assert_eq!(old.nav.tab, Tab::System);
    let row = keys_row(&mut old);
    assert_eq!((row.is_enabled, row.note.as_str(), row.value.as_str()), (false, "(requires New 3DS)", ""));
    // A on the greyed row opens no list.
    old.press(Key::A);
    let (top, bottom) = old.screens();
    assert!(matches!(bottom.body, Bottom::Menu(menu) if menu.picker.is_none()));
    assert!(!top.names(Key::A), "only Back is offered");
}

#[test]
fn a_held_key_lights_where_the_page_names_it() {
    let lit = |bench: &mut Bench, key: Key| {
        let (top, bottom) = light(Some(Held::Key(key)), bench.screens());
        assert_eq!(top.held.map(Held::Key), bottom.held, "{key:?}");
        top.held
    };
    let mut listed = files("light-files", &["notes.txt"]);
    assert_eq!(lit(&mut listed, Key::A), Some(Key::A), "A opens the file");
    assert_eq!(lit(&mut listed, Key::L), Some(Key::L), "L R switch tabs");
    // Activity names no A; its rows do not light.
    let mut activity = on("light-activity", Tab::Activity);
    assert!(!activity.screens().0.names(Key::A));
    assert_eq!(lit(&mut activity, Key::A), None);
    // X and Y are named by their own buttons.
    assert_eq!(lit(&mut activity, Key::X), Some(Key::X));
    let mut settings = on("light-settings", Tab::System);
    assert_eq!(lit(&mut settings, Key::A), Some(Key::A), "A opens a System row");
    settings.press(Key::Down);
    settings.press(Key::A);
    assert_eq!(lit(&mut settings, Key::A), Some(Key::A), "A changes a Settings row");
    assert_eq!(lit(&mut settings, Key::B), Some(Key::B), "B goes back");
    assert_eq!(light(None, settings.screens()).0.held, None);
    // A touched tab lights below alone.
    let (top, bottom) = light(Some(Held::Tab(Tab::Files)), settings.screens());
    assert_eq!((top.held, bottom.held), (None, Some(Held::Tab(Tab::Files))));
}

#[test]
fn under_options_or_a_question_the_list_above_stays_dark() {
    let mut activity = on("light-activity-options", Tab::Activity);
    let job = activity.app.state.begin(Job::new(Kind::Upload, Subject::Name("game.cia".into())), 1, Reach::Anywhere);
    activity.press(Key::X);
    let (top, bottom) = light(Some(Held::Key(Key::A)), activity.screens());
    assert!(matches!((&top.body, &bottom.body), (Top::Jobs(_), Bottom::Grid(_))), "Options over the jobs");
    assert_eq!((top.held, bottom.held), (None, Some(Held::Key(Key::A))), "the cell lights, not the job row");
    drop(job);
    let mut listed = files("light-files-question", &["notes.txt"]);
    choose(&mut listed, "notes.txt", Action::Delete);
    let (top, bottom) = light(Some(Held::Key(Key::B)), listed.screens());
    assert!(bottom.prompt.is_some(), "the question is open");
    assert_eq!((top.held, bottom.held), (None, Some(Held::Key(Key::B))), "its answer lights, not the list");
}

#[test]
fn a_held_dpad_direction_reaches_the_pages_arrows() {
    let mut listed = files("light-files-pad", &["a.txt", "b.txt"]);
    let mut activity = on("light-activity-pad", Tab::Activity);
    let job = activity.app.state.begin(Job::new(Kind::Upload, Subject::Name("game.cia".into())), 1, Reach::Anywhere);
    let mut titles = on("light-titles-pad", Tab::Titles);
    for bench in [&mut listed, &mut activity, &mut titles] {
        for key in [Key::Up, Key::Down, Key::Left, Key::Right] {
            let (top, bottom) = light(Some(Held::Key(key)), bench.screens());
            let is_panel = matches!(bottom.body, Bottom::FilePanel(_) | Bottom::JobPanel(_) | Bottom::TitlePanel(_));
            assert!(is_panel, "{key:?}: the arrows' panel is shown");
            assert_eq!((top.held, bottom.held), (Some(key), Some(Held::Key(key))), "{key:?}");
        }
    }
    drop(job);
}
