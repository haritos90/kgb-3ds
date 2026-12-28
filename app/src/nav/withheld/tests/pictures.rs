//! What a saved picture holds, by whose keys took it.

use server::config::{ReaderSize, Screenshots};
use server::pump::BUFFER_SIZE;
use server::time::Formats;
use ui::Canvas;
use ui::model::{Spot, TextPage};

use super::*;
use crate::nav::files::actions::Action;
use crate::nav::files::edit::tests::{in_nand, listed as in_files, pump};
use crate::nav::link::TYPE;
use crate::nav::tests::{answer, choose, typed_line};
use crate::nav::withheld::starred::{Reads, star};
use crate::remote::Source;
use crate::tests::SpyFs;
use crate::tests::glass::file_of;

const FIRST: &str = "246810";
const SECOND: &str = "975313";
const PASSWORD: &str = "kmtprvxehwqabzcn";
const BOTH_WAYS: [Source; 2] = [Source::Console, Source::Page];

/// Settings where Home shows both PINs.
fn pins() -> Settings {
    Settings { is_debug: true, is_nand_on: true, ..answered() }
}

/// Takes the saved pictures off the card.
fn taken(bench: &Bench) -> Vec<Vec<u8>> {
    let folder = bench.app.state.settings().screenshot_folder;
    let mut names = Vec::new();
    let listed = bench.app.sd.list(folder.as_str(), &mut |entry| {
        names.push(paths::join(folder.as_str(), &entry.name));
        true
    });
    assert!(listed.is_ok() || names.is_empty());
    names.sort_unstable();
    let read = |path: &String| {
        let bytes = bench.app.sd.read_all(path).unwrap();
        bench.app.sd.remove_file(path).unwrap();
        bytes
    };
    names.iter().map(read).collect()
}

/// The pictures `by`'s keys save of `top` and `bottom`.
fn shot(bench: &Bench, (top, bottom): (TopScreen, BottomScreen), by: Source) -> Vec<Vec<u8>> {
    let (glass, mut screens) = (Recorder::default(), Screens::default());
    screens.judge(&bench.app.state, bench.nav.judged(&top, &bottom));
    screens.show(&glass, top, bottom);
    screens.shoot(by);
    screens.save_shot(&bench.app);
    taken(bench)
}

/// Both screens drawn plain.
fn drawn(top: &TopScreen, bottom: &BottomScreen) -> [Canvas; 2] {
    let [mut above, mut below] = [TOP, BOTTOM].map(|shape| Canvas::new(shape.w as i32, shape.h as i32));
    [&mut above, &mut below].into_iter().for_each(|canvas| canvas.set_locale(language::locale()));
    screens::draw_top(&mut above, top);
    screens::draw_bottom(&mut below, bottom);
    [above, below]
}

/// Both screens drawn plain, as a merged picture's file.
fn plain(top: &TopScreen, bottom: &BottomScreen) -> Vec<u8> {
    let [above, below] = drawn(top, bottom);
    file_of(&above, &below)
}

/// A picture holding neither screen.
fn nothing() -> Vec<u8> {
    let [above, below] = [TOP, BOTTOM].map(|shape| Canvas::new(shape.w as i32, shape.h as i32));
    file_of(&above, &below)
}

#[test]
fn no_picture_of_home_tells_one_pin_from_another() {
    let mut bench = Bench::new("picture-home", Some(&pins()));
    bench.show_nand_pin(FIRST);
    let (top, bottom) = bench.screens();
    let with = |page: &str, nand: &str| {
        let mut top = top.clone();
        let Top::Home(home) = &mut top.body else { panic!("not Home") };
        assert!(home.pin.is_some() && home.nand_pin.is_some());
        (home.pin, home.nand_pin) = (Some(page.into()), Some(nand.into()));
        (top, bottom.clone())
    };
    let (one, other) = (with("111222", FIRST), with("908172", SECOND));
    let drawn = plain(&one.0, &one.1);
    assert_ne!(drawn, plain(&other.0, &other.1), "the console shows the PINs");
    for layout in [Screenshots::Merged, Screenshots::Apart] {
        bench.app.update_settings(|settings| settings.screenshots = layout);
        for by in BOTH_WAYS {
            let (ones, others) = (shot(&bench, one.clone(), by), shot(&bench, other.clone(), by));
            assert_eq!(ones.len(), if layout == Screenshots::Merged { 1 } else { 2 });
            assert!(ones == others && ones[0] != drawn, "{layout:?}, {by:?}");
        }
    }
}

#[test]
fn a_page_pictures_no_screen_withheld_from_it_and_the_console_pictures_all() {
    let mut nand = in_nand("picture-nand");
    let mut camera = chooser("picture-camera");
    // A camera without pictures is given up in time.
    camera.hold_clock();
    camera.press(Key::A);
    let mut card = in_files("picture-card");
    for (bench, is_withheld) in [(&mut nand, true), (&mut camera, true), (&mut card, false)] {
        let (top, bottom) = bench.screens();
        assert_eq!(bench.nav.withheld(&top, &bottom), if is_withheld { BOTH } else { Withheld::default() });
        let whole = plain(&top, &bottom);
        assert_ne!(whole, nothing());
        let shown = (top, bottom);
        assert!(shot(bench, shown.clone(), Source::Console) == [whole.clone()], "the console's holds its screens");
        let page = shot(bench, shown, Source::Page);
        assert!(page == [if is_withheld { nothing() } else { whole }], "a page's holds what pages see");
    }
}

/// Opens the text file `path` in Files.
fn read(bench: &mut Bench, path: &str) {
    bench.nav.files.show(path);
    assert!((0..100).any(|_| at_cursor(bench) == paths::name(path)), "{path} is listed");
    bench.press(Key::A);
    pump(bench);
}

#[test]
fn a_pin_an_older_version_wrote_is_starred_in_every_picture() {
    let mut bench = in_files("picture-viewer");
    bench.app.sd.write_all(SETTINGS_FILE, format!("nand_pin = {FIRST}\n").as_bytes()).unwrap();
    read(&mut bench, SETTINGS_FILE);
    let (top, bottom) = bench.screens();
    let holds = |top: &TopScreen, bottom: &BottomScreen| format!("{top:?} {bottom:?}").contains(FIRST);
    assert!(holds(&top, &bottom), "it shows the PIN: {top:?}");
    let (mut starred_top, mut starred_bottom) = (top.clone(), bottom.clone());
    star(&mut starred_top.body, &mut starred_bottom.body, bench.nav.judged(&top, &bottom).reads);
    assert!(!holds(&starred_top, &starred_bottom), "{starred_top:?}");
    let console = shot(&bench, (top, bottom), Source::Console);
    assert!(console == [plain(&starred_top, &starred_bottom)], "the rest of it is kept");
}

/// The benches showing the app password, by a name.
fn passwords() -> Vec<(&'static str, Bench)> {
    let settings = Settings { has_app_password: true, app_password: AppPassword::parse(PASSWORD), ..pins() };
    let mut card = Bench::new("picture-password", Some(&settings));
    card.tap(Touch::Tab(Tab::System));
    for key in [Key::Down, Key::A] {
        card.press(key);
    }
    let name = language::text(Label::SettingNewAppPassword);
    let is_shown = |bench: &mut Bench| matches!(&bench.screens().0.body, Top::Setting(help) if help.name == name);
    assert!((0..SETTINGS_ROWS).any(|_| {
        card.press(Key::Down);
        is_shown(&mut card)
    }));
    let file = |name: &str, size: ReaderSize| {
        let mut bench = in_files(name);
        bench.app.update_settings(|kept| *kept = Settings { reader: size, ..settings });
        let text = bench.app.state.settings().serialize(Formats::default());
        bench.app.sd.write_all(SETTINGS_FILE, text.as_bytes()).unwrap();
        read(&mut bench, SETTINGS_FILE);
        bench
    };
    let mut benches = vec![("card", card), ("viewer", file("picture-password-viewer", ReaderSize::default()))];
    for (name, size) in [("reader", ReaderSize::Smallest), ("large reader", ReaderSize::Largest)] {
        let mut reader = file("picture-password-reader", size);
        reader.press(Key::Y);
        assert!(matches!(reader.screens().0.body, Top::Reader(_)));
        benches.push((name, reader));
    }
    benches
}

#[test]
fn the_app_password_is_starred_in_every_picture() {
    let letters: Vec<char> = PASSWORD.chars().collect();
    let parts: Vec<String> = letters.chunks(4).map(|part| part.iter().collect()).collect();
    for (name, mut bench) in passwords() {
        let (top, bottom) = bench.screens();
        let told = |top: &TopScreen, bottom: &BottomScreen| {
            let text = format!("{top:?} {bottom:?}");
            parts.iter().filter(|part| text.contains(part.as_str())).count()
        };
        assert!(told(&top, &bottom) > 2, "{name} shows the password: {top:?}");
        let (mut starred_top, mut starred_bottom) = (top.clone(), bottom.clone());
        star(&mut starred_top.body, &mut starred_bottom.body, bench.nav.judged(&top, &bottom).reads);
        assert_eq!(told(&starred_top, &starred_bottom), 0, "{name}: {starred_top:?}");
        let console = shot(&bench, (top, bottom), Source::Console);
        assert!(console == [plain(&starred_top, &starred_bottom)], "{name}: the rest of it is kept");
    }
}

/// The keys open on `link`, the caret `back` letters in.
fn typing(bench: &mut Bench, link: &str, back: usize) -> (TopScreen, BottomScreen) {
    bench.nav.open(Ask::LinkFrom { last: None });
    answer(bench, TYPE);
    bench.nav.typed(Some(link.into()));
    for _ in 0..back {
        bench.press(Key::Left);
    }
    let shown = bench.screens();
    assert_eq!(typed_line(bench).as_ref().map(|(_, text)| text.as_str()), Some(link));
    shown
}

#[test]
fn a_typed_link_is_starred_at_the_console_and_kept_from_a_page() {
    let mut bench = in_files("picture-link");
    let (top, bottom) = typing(&mut bench, "https://files.example/caf\u{e9}?key=246810", 11);
    let mut starred = bottom.clone();
    let Bottom::Keyboard(board) = &mut starred.body else { panic!("not the keys") };
    let line = board.line.as_mut().expect("the link");
    (line.text, line.caret) = ("*".repeat(37), 26);
    board.pressed = None;
    let whole = plain(&top, &bottom);
    for (tapped, name) in [(None, "at rest"), (Some(Spot::Key { row: 1, index: 3 }), "a finger on a key")] {
        let mut bottom = bottom.clone();
        let Bottom::Keyboard(board) = &mut bottom.body else { panic!("not the keys") };
        board.pressed = tapped;
        let console = shot(&bench, (top.clone(), bottom), Source::Console);
        assert!(console == [plain(&top, &starred)] && console != [whole.clone()], "{name}");
    }
    let [above, _] = drawn(&top, &bottom);
    let page = shot(&bench, (top, bottom), Source::Page);
    assert!(page == [file_of(&above, &Canvas::new(BOTTOM.w as i32, BOTTOM.h as i32))], "a page's holds no key");
}

#[test]
fn a_typed_name_and_a_search_stay_in_a_picture() {
    for is_search in [true, false] {
        let mut bench = in_files(&format!("picture-line-{is_search}"));
        if is_search {
            bench.tap(Touch::Search);
        } else {
            choose(&mut bench, "notes.txt", Action::Rename);
        }
        bench.nav.typed(Some("quarry 246810".into()));
        let (top, bottom) = bench.screens();
        let Bottom::Keyboard(board) = &bottom.body else { panic!("not the keys") };
        assert_eq!(board.line.as_ref().map(|line| line.text.as_str()), Some("quarry 246810"));
        assert_eq!(bench.nav.types_text(), !is_search);
        let whole = plain(&top, &bottom);
        assert!(shot(&bench, (top, bottom), Source::Console) == [whole], "a search: {is_search}");
    }
}

#[test]
fn only_the_secrets_of_the_settings_file_are_starred() {
    let rows = [
        ("port=8080", "port=8080"),
        ("pin=on", "pin=on"),
        ("nand_pin = 246810", "nand_pin = ******"),
        ("app_password=kmtprvx", "app_password=*******"),
        // What a narrow page wraps continues a word.
        ("ehwqabzcn", "*********"),
        ("word=kmtp-rvxe", "word=****-****"),
        // A key unknown now may be a former secret.
        ("pin_code=246810", "pin_code=******"),
        ("#nand_pin=246810", "#nand_pin=******"),
    ];
    let list = List { rows: rows.map(|(row, _)| row.to_string()).to_vec(), cursor: None, first: 0, total: rows.len() };
    let mut top = Top::Text(TextPage { rows: list, shift: 0, empty: String::new() });
    let (_, mut bottom) = on("picture-rows", Tab::Home).screens();
    star(&mut top, &mut bottom.body, Reads::Settings);
    let Top::Text(page) = top else { panic!("not a text") };
    assert_eq!(page.rows.rows, rows.map(|(_, starred)| starred.to_string()));
}

#[test]
fn other_texts_keep_their_digits_in_a_picture() {
    let mut bench = in_files("picture-digits");
    bench.app.sd.write_all("/notes.txt", b"call 246810").unwrap();
    read(&mut bench, "/notes.txt");
    let (top, bottom) = bench.screens();
    assert!(matches!(top.body, Top::Text(_)) && format!("{top:?}").contains(FIRST), "{top:?}");
    let whole = plain(&top, &bottom);
    assert!(shot(&bench, (top, bottom), Source::Console) == [whole], "every digit stays");
}

#[test]
fn a_picture_waits_for_both_screens_and_never_reaches_the_glass_or_a_page() {
    let mut bench = Bench::new("picture-waits", Some(&pins()));
    let (glass, mut screens, state) = (Recorder::default(), Screens::default(), bench.app.state.clone());
    let ask = || Question { watcher: 1, since: 0, until: Instant::now() };
    assert!(matches!(state.watch(ask(), &|| true), Watch::Nothing));
    screens.shoot(Source::Console);
    screens.save_shot(&bench.app);
    assert!(taken(&bench).is_empty(), "nothing is drawn yet");
    let (top, bottom) = bench.screens();
    let noted = TopScreen { held: Some(Key::A), ..top.clone() };
    screens.note(Label::BootStarting);
    screens.judge(&state, bench.nav.judged(&top, &bottom));
    screens.show(&glass, noted, bottom.clone());
    glass.take();
    screens.save_shot(&bench.app);
    let waited = taken(&bench);
    assert!(waited.len() == 1 && waited == shot(&bench, (top, bottom), Source::Console), "no note, no light");
    assert_eq!(glass.take(), [], "the glass keeps the console's own screens");
    assert!(!screens.holds_pictures(), "both screens are drawn again");
    screens.publish(&state, Seen::default(), Instant::now(), false);
    assert!(matches!(state.watch(ask(), &|| true), Watch::Nothing), "nor does a page get it");
    screens.save_shot(&bench.app);
    assert!(taken(&bench).is_empty(), "one press, one picture");
}

#[test]
fn a_picture_reaches_the_card_in_aligned_blocks() {
    let mut bench = Bench::new("picture-aligned", None);
    let spy = SpyFs::new(bench.app.sd.clone());
    bench.app.sd = spy.clone();
    let screens = bench.screens();
    for (layout, files) in [(Screenshots::Merged, 1), (Screenshots::Apart, 2)] {
        bench.app.update_settings(|settings| settings.screenshots = layout);
        let before = spy.starts().len();
        assert_eq!(shot(&bench, screens.clone(), Source::Console).len(), files);
        let starts = spy.starts().split_off(before);
        assert!(starts.iter().all(|start| start % BUFFER_SIZE == 0), "{layout:?}: {starts:?}");
        assert!(starts.len() <= 6, "{layout:?}: {starts:?}");
    }
}
