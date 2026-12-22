//! What a saved picture holds, by whose keys took it.

use server::config::{Pin, ReaderSize, Screenshots};
use server::state::Note;
use server::time::Formats;
use ui::model::TextPage;
use ui::palette::MATTE;
use ui::picture::Picture;
use ui::{Canvas, bmp};

use super::*;
use crate::nav::files::edit::tests::{in_nand, listed as in_files, pump};
use crate::nav::withheld::starred::{Reads, star};
use crate::remote::Source;

const FIRST: &str = "246810";
const SECOND: &str = "975313";
const PASSWORD: &str = "kmtprvxehwqabzcn";
const BOTH_WAYS: [Source; 2] = [Source::Console, Source::Page];

/// Settings where Home shows both PINs, NAND's `pin`.
fn pins(pin: &str) -> Settings {
    Settings { is_debug: true, is_nand_on: true, nand_pin: Pin::parse(pin), ..answered() }
}

/// `pin` as a card and the log write it.
fn spaced(pin: &str) -> String {
    Pin::parse(pin).unwrap().spaced()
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

/// Both screens drawn plain, as a merged picture's file.
fn plain(top: &TopScreen, bottom: &BottomScreen) -> Vec<u8> {
    let [mut above, mut below] = [TOP, BOTTOM].map(|shape| Canvas::new(shape.w as i32, shape.h as i32));
    [&mut above, &mut below].into_iter().for_each(|canvas| canvas.set_locale(language::locale()));
    screens::draw_top(&mut above, top);
    screens::draw_bottom(&mut below, bottom);
    bmp::encode(&Picture::from_screens(&above, &below, MATTE))
}

/// A picture holding neither screen.
fn nothing() -> Vec<u8> {
    let [above, below] = [TOP, BOTTOM].map(|shape| Canvas::new(shape.w as i32, shape.h as i32));
    bmp::encode(&Picture::from_screens(&above, &below, MATTE))
}

#[test]
fn no_picture_of_home_tells_one_pin_from_another() {
    let mut bench = Bench::new("picture-home", Some(&pins(FIRST)));
    bench.app.state.log(Note::nand_pin(&spaced(FIRST)));
    bench.view.log.pull(&bench.app.state.clone());
    let (top, bottom) = bench.screens();
    let with = |page: &str, nand: &str| {
        let mut top = top.clone();
        let Top::Home(home) = &mut top.body else { panic!("not Home") };
        assert!(home.pin.is_some() && home.nand_pin.is_some() && home.log.iter().any(|line| line.is_console_only));
        (home.pin, home.nand_pin) = (Some(page.into()), Some(nand.into()));
        let mut log = home.log.to_vec();
        log.iter_mut().filter(|line| line.is_console_only).for_each(|line| line.values = vec![spaced(nand)]);
        home.log = log.into();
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
    let mut camera = scanning("picture-camera");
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

/// The benches showing `pin` in a text, by a name.
fn texts(pin: &str) -> Vec<(&'static str, Bench)> {
    let log = |name: &str| {
        let mut bench = on(name, Tab::System);
        bench.app.state.log(Note::nand_pin(&spaced(pin)));
        // Updates, Settings, then Log.
        for key in [Key::Down, Key::Down, Key::A] {
            bench.press(key);
        }
        bench
    };
    let mut reader = log("picture-log-reader");
    reader.press(controls::log::READER.key);
    let mut setting = Bench::new("picture-setting", Some(&pins(pin)));
    setting.tap(Touch::Tab(Tab::System));
    // Settings, then up to its last row.
    for key in [Key::Down, Key::A, Key::Up] {
        setting.press(key);
    }
    let mut viewer = in_files("picture-viewer");
    viewer.app.update_settings(|settings| *settings = pins(pin));
    viewer.app.sd.write_all(SETTINGS_FILE, format!("nand_pin = {pin}\n").as_bytes()).unwrap();
    read(&mut viewer, SETTINGS_FILE);
    vec![("log", log("picture-log")), ("log reader", reader), ("setting", setting), ("viewer", viewer)]
}

/// Opens the text file `path` in Files.
fn read(bench: &mut Bench, path: &str) {
    bench.nav.files.show(path);
    assert!((0..100).any(|_| at_cursor(bench) == paths::name(path)), "{path} is listed");
    bench.press(Key::A);
    pump(bench);
}

#[test]
fn a_pin_in_a_text_is_starred_in_every_picture() {
    for (name, mut bench) in texts(FIRST) {
        let (top, bottom) = bench.screens();
        let holds = |top: &TopScreen, bottom: &BottomScreen| {
            let text = format!("{top:?} {bottom:?}");
            text.contains(FIRST) || text.contains(&spaced(FIRST))
        };
        assert!(holds(&top, &bottom), "{name} shows the PIN: {top:?}");
        let judged = bench.nav.judged(&top, &bottom);
        let (mut starred_top, mut starred_bottom) = (top.clone(), bottom.clone());
        star(&mut starred_top.body, &mut starred_bottom.body, judged.reads);
        assert!(!holds(&starred_top, &starred_bottom), "{name}: {starred_top:?}");
        let console = shot(&bench, (top, bottom), Source::Console);
        assert!(console == [plain(&starred_top, &starred_bottom)], "{name}: the rest of it is kept");
    }
}

/// The benches showing the app password, by a name.
fn passwords() -> Vec<(&'static str, Bench)> {
    let settings = Settings { has_app_password: true, app_password: AppPassword::parse(PASSWORD), ..pins(FIRST) };
    let mut card = Bench::new("picture-password", Some(&settings));
    card.tap(Touch::Tab(Tab::System));
    for key in [Key::Down, Key::A] {
        card.press(key);
    }
    let name = language::text(Label::SettingNewAppPassword);
    let is_shown = |bench: &mut Bench| matches!(&bench.screens().0.body, Top::Setting(help) if help.name == name);
    assert!((0..LIST.len()).any(|_| {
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
    let (_, mut bottom) = on("picture-rows", Tab::Activity).screens();
    star(&mut top, &mut bottom.body, Reads::Settings);
    let Top::Text(page) = top else { panic!("not a text") };
    assert_eq!(page.rows.rows, rows.map(|(_, starred)| starred.to_string()));
}

#[test]
fn a_picture_of_the_pin_pad_tells_no_digit_typed() {
    let pad = |digit: usize| {
        let mut bench = on("picture-pad", Tab::Activity);
        let change = Change::NewFolder { path: "/:ctrnand/a".into() };
        let Gate::Shut(unlock) = Gate::of(&bench.app, change) else { panic!("locked NAND asks its PIN") };
        bench.nav.ask = Some(Ask::Unlock(unlock));
        bench.tap(Touch::Row(digit));
        let (top, bottom) = bench.screens();
        assert!(
            matches!(&bottom.body, Bottom::Unlock(Unlock::Pin(pad)) if pad.typed.len() == 1 && pad.cursor == digit)
        );
        // One top for both: its clock may turn over.
        (bench, (TopScreen { body: Top::FontTest, ..top }, bottom))
    };
    let ((bench, one), (_, other)) = (pad(0), pad(4));
    let other = (one.0.clone(), other.1);
    assert!(plain(&one.0, &one.1) != plain(&other.0, &other.1), "the console's ring follows the finger");
    assert!(shot(&bench, one, Source::Console) == shot(&bench, other, Source::Console), "the picture has no ring");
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
    let mut bench = Bench::new("picture-waits", Some(&pins(FIRST)));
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
