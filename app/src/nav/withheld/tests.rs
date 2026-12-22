mod pictures;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use server::card::dirs;
use server::config::registry::{ENTRIES, HEADINGS, Kind, LIST, Spot};
use server::config::{AppPassword, PIN_DIGITS, Settings};
use server::mirror::{BOTTOM, Header, TOP, Target, decode};
use server::state::{Ask as Question, Watch};
use server::storage::{Change, RESUME_FILE, SETTINGS_FILE};
use ui::Canvas;
use ui::model::{Key, List, TicketFact, TicketList, TicketPanel, Tone, Touch, controls};
use ui::screens::{self, Cover};

use super::*;
use crate::mirror::Seen;
use crate::nav::code::tests::{pinned, serving};
use crate::nav::scan::tests::{chooser, scanning};
use crate::nav::tests::{at_cursor, on};
use crate::nav::unlock::Gate;
use crate::screen::{Screens, Side};
use crate::tests::glass::{Recorder, Shown, digest};
use crate::tests::{Bench, answered};
use crate::whole::FsExt;

fn judged(bench: &mut Bench) -> Withheld {
    let (top, bottom) = bench.screens();
    bench.nav.withheld(&top, &bottom)
}

const BOTH: Withheld = Withheld { top: true, bottom: true };
const APP_PASSWORD: &str = "kmtprvxehwqabzcn";

#[test]
fn every_shown_secret_setting_has_a_verdict_and_only_secrets_match() {
    let made = Settings { app_password: AppPassword::parse(APP_PASSWORD), ..answered() };
    for entry in &ENTRIES {
        let Some(row) = entry.row else { continue };
        let (is_secret_row, is_secret_card) = (SECRET_ROWS.contains(&row.label), SECRET_CARDS.contains(&row.label));
        match entry.kind() {
            // A PIN being chosen is never a page's to see.
            Kind::Pin => assert!(is_secret_row && is_secret_card, "{} is withheld", entry.key),
            // Its row and list show nothing; its card the letters.
            Kind::Password => {
                assert!(!is_secret_row && is_secret_card, "{} is withheld", entry.key);
                let value = entry.value(&made);
                for spot in [Spot::Row, Spot::List] {
                    assert_eq!(entry.text(value, spot, language::locale()), "", "{spot:?}");
                }
                let card = entry.text(value, Spot::Card { now: 0 }, language::locale());
                assert_eq!(card.replace('-', ""), APP_PASSWORD);
            }
            Kind::Switch | Kind::Choice | Kind::Number | Kind::Folder | Kind::Zone | Kind::SignOut => {}
        }
        assert!(!is_secret_row || is_secret_card, "{}", entry.key);
        assert_eq!(is_named(&SECRET_ROWS, language::text(row.label)), is_secret_row, "{}", entry.key);
        assert_eq!(is_named(&SECRET_CARDS, language::text(row.label)), is_secret_card, "{}", entry.key);
    }
}

#[test]
fn the_nand_pin_row_withholds_the_menu_and_its_card_the_top() {
    let mut settings = answered();
    settings.is_debug = true;
    let mut bench = Bench::new("withheld-settings", Some(&settings));
    bench.tap(Touch::Tab(Tab::System));
    // Settings sits below Updates.
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(judged(&mut bench), Withheld::default(), "the first rows are sent");
    let mut walked = Vec::new();
    // Up wraps to the last row, which stays in view.
    for _ in 0..LIST.len() - HEADINGS.len() {
        bench.press(Key::Up);
        let (top, bottom) = bench.screens();
        let Top::Setting(help) = &top.body else { panic!("not a setting's card") };
        let Bottom::Menu(menu) = &bottom.body else { panic!("not the settings list") };
        let judged = bench.nav.withheld(&top, &bottom);
        assert_eq!(judged.bottom, lists_secret(menu), "{}", help.name);
        walked.push((is_named(&SECRET_CARDS, &help.name), judged));
    }
    let carded = walked.iter().filter(|(is_card, _)| *is_card).count();
    assert!(carded == SECRET_CARDS.len() && walked[0] == (true, BOTH), "{walked:?}");
    let listed = walked.iter().take_while(|(_, withheld)| withheld.bottom).count();
    assert!(listed > 1 && listed < walked.len(), "listed above the cursor, then scrolled away");
    assert!(walked.iter().all(|(is_card, withheld)| withheld.top == *is_card), "{walked:?}");
}

#[test]
fn the_nand_pin_pad_is_withheld_and_keeps_presses_on_the_console() {
    let mut bench = on("withheld-pad", Tab::Activity);
    let change = Change::NewFolder { path: "/:ctrnand/a".into() };
    let Gate::Shut(unlock) = Gate::of(&bench.app, change) else { panic!("locked NAND asks its PIN") };
    bench.nav.ask = Some(Ask::Unlock(unlock));
    let (top, bottom) = bench.screens();
    assert!(matches!(bottom.body, Bottom::Unlock(Unlock::Pin(_))));
    assert_eq!(bench.nav.withheld(&top, &bottom), Withheld { top: false, bottom: true });
    assert_eq!(bench.nav.console_only(), ConsoleOnly::NandPin);
    bench.press(Key::B);
    assert_eq!((judged(&mut bench), bench.nav.console_only()), (Withheld::default(), ConsoleOnly::None));
}

#[test]
fn the_camera_screens_are_withheld_and_keep_presses_on_the_console_while_scanning() {
    let mut bench = chooser("withheld-camera-chooser");
    assert_eq!((judged(&mut bench), bench.nav.console_only()), (Withheld::default(), ConsoleOnly::None));
    let mut bench = scanning("withheld-camera");
    assert_eq!(judged(&mut bench), BOTH, "the picture and the card under it");
    assert_eq!(bench.nav.console_only(), ConsoleOnly::Scanning);
    bench.press(Key::B);
    assert_eq!((judged(&mut bench), bench.nav.console_only()), (Withheld::default(), ConsoleOnly::None));
}

#[test]
fn a_page_sees_no_pixel_of_the_camera_or_the_card_under_it() {
    let mut bench = scanning("withheld-camera-pixels");
    bench.fake.lens.show(vec![0xFFFF; crate::platform::PIXELS].into());
    let (header, [top, bottom], shown) = decoded(&mut bench);
    assert_eq!(header.flags.marks.withheld, BOTH);
    assert!(top.iter().chain(&bottom).all(|pixel| *pixel == 0), "no pixel reached the page");
    let console_top = shown.iter().find(|shown| shown.side == Side::Top).map(|shown| shown.digest);
    assert_ne!(console_top, Some(digest(&[(0, &top)])), "the console's top is the picture");
    assert!(bench.fake.lens.is_open(), "the camera runs on");
}

#[test]
fn the_button_test_keeps_presses_on_the_console() {
    let mut settings = answered();
    settings.is_debug = true;
    let mut bench = Bench::new("withheld-buttons", Some(&settings));
    bench.tap(Touch::Tab(Tab::System));
    // From Settings, up wraps round to Debug.
    bench.press(Key::Up);
    bench.press(Key::A);
    assert_eq!(bench.nav.console_only(), ConsoleOnly::None);
    // Monitor, Diagnostics, then the button test.
    bench.press(Key::Down);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert!(bench.nav.is_testing());
    assert_eq!(bench.nav.console_only(), ConsoleOnly::ButtonTest);
}

#[test]
fn files_withholds_nand_folders_and_the_settings_file_read() {
    let places =
        |dir, next, read: &[&'static str]| files_secret(&Places { dir, next, read: read.to_vec(), picked: vec![] });
    assert!(!places("/", None, &[]));
    assert!(places("/:ctrnand/rw/sys", None, &[]) && places("/:twlnand", None, &[]));
    assert!(places("/", Some("/:ctrnand"), &[]), "while it opens");
    assert!(!places("/:saves/Dash Karts", None, &[]) && !places("/:gamecard", Some("/3ds"), &[]));
    assert!(places("/", None, &[SETTINGS_FILE]) && !places("/", None, &[RESUME_FILE]));
    assert!(places(dirs::UNDO, None, &[]) && places(dirs::APP, Some(dirs::UNDO), &[]) && !places(dirs::APP, None, &[]));
    let picked = |name| files_secret(&Places { dir: dirs::APP, next: None, read: vec![], picked: vec![name] });
    assert!(picked("undo") && !picked("settings.ini"), "the undo folder's properties, as the web refuses them");
    let note = paths::join(dirs::UNDO, "notes.txt");
    assert!(files_secret(&Places { dir: "/", next: None, read: vec![&note], picked: vec![] }), "a file of it read");
}

#[test]
fn the_undo_space_is_withheld_while_shown_and_its_name_alone_is_sent() {
    let mut bench = on("withheld-undo", Tab::Home);
    let kept = paths::join(dirs::UNDO, "notes.txt");
    bench.app.sd.mkdirs(dirs::UNDO).unwrap();
    bench.app.sd.write_all(&kept, b"words").unwrap();
    bench.tap(Touch::Tab(Tab::Files));
    bench.nav.files.show(dirs::UNDO);
    assert!((0..100).any(|_| at_cursor(&mut bench) == "undo"), "undo is listed");
    assert_eq!(judged(&mut bench), Withheld::default(), "its name in the list is sent");
    bench.press(controls::files::OPTIONS.key);
    bench.press(Key::A);
    assert_eq!(judged(&mut bench), BOTH, "its properties");
    bench.press(Key::B);
    assert_eq!(judged(&mut bench), Withheld::default());
    bench.press(Key::A);
    assert!((0..100).any(|_| at_cursor(&mut bench) == "notes.txt"), "opened");
    assert_eq!(judged(&mut bench), BOTH, "inside it");
    bench.press(Key::A);
    assert_eq!(judged(&mut bench), BOTH, "a file read there");
    bench.press(Key::B);
    bench.press(Key::B);
    assert!((0..100).any(|_| at_cursor(&mut bench) == "undo"), "back out");
    assert_eq!(judged(&mut bench), Withheld::default());
}

#[test]
fn the_settings_file_is_withheld_while_read_and_other_texts_are_sent() {
    let mut bench = on("withheld-files", Tab::Home);
    bench.app.sd.write_all("/notes.txt", b"words").unwrap();
    bench.tap(Touch::Tab(Tab::Files));
    for (path, withheld) in [("/notes.txt", Withheld::default()), (SETTINGS_FILE, BOTH)] {
        bench.nav.files.show(path);
        let name = paths::name(path);
        assert!((0..100).any(|_| at_cursor(&mut bench) == name), "{name} is listed");
        assert_eq!(judged(&mut bench), Withheld::default(), "its name in the list is sent");
        bench.press(Key::A);
        assert_eq!(judged(&mut bench), withheld, "{path}");
        bench.press(Key::B);
        assert_eq!(judged(&mut bench), Withheld::default());
    }
}

#[test]
fn console_identifiers_are_withheld_while_diagnostics_shows_them() {
    let mut settings = answered();
    settings.is_debug = true;
    let mut bench = Bench::new("withheld-identifiers", Some(&settings));
    bench.tap(Touch::Tab(Tab::System));
    bench.press(Key::Up);
    bench.press(Key::A);
    // Monitor, then Diagnostics.
    bench.press(Key::Down);
    bench.press(Key::A);
    let (top, _) = bench.screens();
    assert!(matches!(top.body, Top::Facts(_)), "{:?}", top.body);
    assert_eq!(judged(&mut bench), Withheld::default(), "identifiers hidden: sent");
    bench.press(Key::X);
    let (_, bottom) = bench.screens();
    assert!(format!("{bottom:?}").contains(language::text(Label::ControlHideIds)), "X showed them");
    assert_eq!(judged(&mut bench), Withheld { top: true, bottom: false });
    bench.press(Key::X);
    assert_eq!(judged(&mut bench), Withheld::default(), "hidden again: sent");
}

#[test]
fn a_ticket_panel_naming_the_console_and_account_is_withheld() {
    let fact = |label: Label, value: &str| TicketFact {
        label: language::string(label),
        value: value.into(),
        verdict: String::new(),
        tone: Tone::Plain,
    };
    let panel = TicketPanel {
        name: "Dash Karts".into(),
        part: None,
        position: "1 of 1".into(),
        left: vec![fact(Label::FactConsole, "0A1B2C3D"), fact(Label::FactAccount, "11223344")],
        right: Vec::new(),
    };
    assert_eq!(bottom_verdict(&Bottom::TicketPanel(panel)), Verdict::Withheld);
}

#[test]
fn the_ticket_list_naming_each_ticket_is_withheld() {
    let rows = List { total: 0, rows: Vec::new(), cursor: None, first: 0 };
    let list = TicketList { title: "Dash Karts".into(), summary: String::new(), empty: String::new(), rows };
    assert_eq!(top_verdict(&Top::Tickets(list)), Verdict::Withheld);
}

/// A page's decoded screens now, and the console's shown pictures.
fn decoded(bench: &mut Bench) -> (Header, [Vec<u16>; 2], Vec<Shown>) {
    let (glass, mut screens, state) = (Recorder::default(), Screens::default(), bench.app.state.clone());
    let ask = || Question { watcher: 1, since: 0, until: Instant::now() };
    assert!(matches!(state.watch(ask(), &|| true), Watch::Nothing), "the page waits for a keyframe");
    let (top, bottom) = bench.screens();
    screens.withhold(Some(bench.nav.withheld(&top, &bottom)));
    screens.show(&glass, top, bottom);
    screens.publish(&state, Seen::default(), Instant::now(), false);
    let Watch::Answer(answer) = state.watch(ask(), &|| true) else { panic!("no picture") };
    let mut pixels = [vec![0; TOP.pixels()], vec![0; BOTTOM.pixels()]];
    let [top, bottom] = &mut pixels;
    let header = decode(&answer.to_vec(), Target { shape: TOP, pixels: top }, Target { shape: BOTTOM, pixels: bottom });
    (header.unwrap(), pixels, glass.take())
}

/// Home's top as the console draws it, and its cover.
fn drawn_top(bench: &mut Bench) -> (Canvas, Option<Cover>) {
    let (top, _) = bench.screens();
    assert!(matches!(top.body, Top::Home(_)), "{:?}", top.body);
    let mut canvas = Canvas::new(TOP.w as i32, TOP.h as i32);
    canvas.set_locale(language::locale());
    screens::draw_top(&mut canvas, &top);
    let cover = screens::pin_cover(&canvas, &top);
    (canvas, cover)
}

/// The columns where two screens' pixels differ.
fn differing(one: &[u16], other: &[u16]) -> Vec<usize> {
    let (ones, others) = (one.as_chunks::<{ TOP.h }>().0, other.as_chunks::<{ TOP.h }>().0);
    ones.iter().zip(others).enumerate().filter(|(_, (one, other))| one != other).map(|(x, _)| x).collect()
}

/// The rows where two screens' pixels differ.
fn differing_rows(one: &[u16], other: &[u16]) -> Vec<usize> {
    let pairs = one.iter().zip(other).enumerate().filter(|(_, (one, other))| one != other);
    // Columns run upwards from the bottom row.
    let mut rows: Vec<usize> = pairs.map(|(at, _)| TOP.h - 1 - at % TOP.h).collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

#[test]
fn a_page_sees_no_pixel_of_the_qr_code_and_the_top_as_shown() {
    for (name, is_pin_enabled, is_nand_on) in
        [("withheld-qr-ticket", true, true), ("withheld-qr-plain", false, false), ("withheld-qr-nand", false, true)]
    {
        let pin = "135791";
        let (mut bench, url) = serving(name, &Settings { is_pin_enabled, is_nand_on, ..pinned() });
        if is_pin_enabled {
            bench.show_pin(pin);
        }
        bench.press(Key::X);
        let (top, bottom) = bench.screens();
        let Bottom::Qr(code) = &bottom.body else { panic!("not the QR code screen") };
        assert_eq!(code.link.starts_with(&format!("{url}/?ticket=")), is_pin_enabled, "{}", code.link);
        // The ticket's time left, else Home with its cover.
        assert_eq!(matches!(top.body, Top::Code(_)), is_pin_enabled, "{:?}", top.body);
        assert!(!format!("{top:?}").contains(pin), "{name}: {top:?}");
        let (header, [top, bottom], shown) = decoded(&mut bench);
        assert_eq!(header.flags.marks.withheld, Withheld { top: false, bottom: true }, "{name}");
        assert!(bottom.iter().all(|pixel| *pixel == 0), "no pixel of the code reached the page");
        let console_top = shown.iter().find(|shown| shown.side == Side::Top).map(|shown| shown.digest);
        if is_nand_on && !is_pin_enabled {
            assert_ne!(console_top, Some(digest(&[(0, &top)])), "{name}: Home NAND PIN is covered");
        } else {
            assert_eq!(console_top, Some(digest(&[(0, &top)])), "{name}: the page's top is the console's");
        }
    }
}

#[test]
fn a_page_sees_home_alike_whatever_the_page_pin() {
    // Every digit in every place, then mixed.
    let pins = ('0'..='9').map(|digit| digit.to_string().repeat(PIN_DIGITS)).chain(["123456".into(), "908172".into()]);
    let mut seen = Vec::new();
    for pin in pins {
        let mut bench = Bench::new(&format!("withheld-home-{pin}"), Some(&answered()));
        bench.show_pin(&pin);
        let (console, cover) = drawn_top(&mut bench);
        let (header, [top, _], shown) = decoded(&mut bench);
        assert_eq!(header.flags.marks.withheld, Withheld::default(), "Home is sent, its PIN covered");
        let console_top = shown.iter().find(|shown| shown.side == Side::Top).map(|shown| shown.digest);
        assert_eq!(console_top, Some(digest(&[(0, console.pixels())])), "the console shows the PIN as before");
        let covered = differing(&top, console.pixels());
        assert!(!covered.is_empty() && covered.iter().all(|x| cover.as_ref().is_some_and(|cover| cover.crosses(*x))));
        seen.push((pin, top, console));
    }
    let (first_pin, first, console) = &seen[0];
    // A clock turning over meanwhile changes its own rows alone.
    let mut later = Bench::new("withheld-home-later", Some(&answered()));
    later.show_pin(first_pin);
    let (_, [later, _], _) = decoded(&mut later);
    let ticked = differing_rows(first, &later);
    for (pin, top, _) in &seen {
        let rows = differing_rows(top, first);
        assert!(rows.iter().all(|y| ticked.contains(y)), "{pin}: no pixel tells one PIN from another");
    }
    let mut bench = Bench::new("withheld-home-off", Some(&Settings { is_pin_enabled: false, ..answered() }));
    let (console_off, cover) = drawn_top(&mut bench);
    let (_, [off, _], _) = decoded(&mut bench);
    assert!(cover.is_none() && off == console_off.pixels(), "with the PIN off, Home is sent as drawn");
    // Only the PIN's line differs, where the console's own does.
    let expected = (differing(console.pixels(), &off), differing_rows(console.pixels(), &off));
    let (columns, rows) = (differing(first, &off), differing_rows(first, &off));
    assert!(!columns.is_empty() && columns.iter().all(|x| expected.0.contains(x)), "{columns:?}");
    assert!(rows.iter().all(|y| expected.1.contains(y)), "{rows:?} in {:?}", expected.1);
}

const DIAGNOSTICS: &str = "src/plat/diag.rs";
const TICKETS: &str = "src/nav/titles/tickets.rs";

/// What identifies this console or its account, and where.
const IDENTITIES: [(Label, &str); 10] = [
    (Label::DiagSdCid, DIAGNOSTICS),
    (Label::DiagNandCid, DIAGNOSTICS),
    (Label::DiagDeviceId, DIAGNOSTICS),
    (Label::DiagMacAddress, DIAGNOSTICS),
    (Label::DiagSerialNumber, DIAGNOSTICS),
    (Label::DiagEcsDeviceId, DIAGNOSTICS),
    (Label::DiagFriendCodeSeed, DIAGNOSTICS),
    (Label::FactConsole, TICKETS),
    (Label::FactAccount, TICKETS),
    (Label::FactTicketId, TICKETS),
];

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// Whether `text` names `label` itself, not a longer one.
fn names(text: &str, label: Label) -> bool {
    let name = format!("Label::{label:?}");
    text.match_indices(&name).any(|(at, _)| !text[at + name.len()..].starts_with(char::is_alphanumeric))
}

#[test]
fn identifiers_are_hidden_and_shown_only_where_withheld() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    sources(&root.join("src"), &mut found);
    for path in found.iter().filter(|path| !path.ends_with("nav/withheld/tests.rs")) {
        let text = fs::read_to_string(path).unwrap();
        for (label, home) in IDENTITIES {
            // A new screen showing one needs its verdict first.
            assert!(!names(&text, label) || path.ends_with(home), "{label:?} in {}", path.display());
        }
    }
    let diagnostics = fs::read_to_string(root.join(DIAGNOSTICS)).unwrap();
    let mut marked: Vec<&str> = diagnostics.split("identifier_fact(Label::").skip(1).collect();
    marked = marked
        .iter()
        .map(|rest| rest.split(|letter: char| !letter.is_alphanumeric()).next().unwrap_or_default())
        .collect();
    marked.sort_unstable();
    let mut listed: Vec<String> =
        IDENTITIES.iter().filter(|(_, home)| *home == DIAGNOSTICS).map(|(label, _)| format!("{label:?}")).collect();
    listed.sort_unstable();
    // Each is hidden until X, which withholds the screen.
    assert_eq!(marked, listed);
}

#[test]
fn console_only_log_withholds_log_and_reader_and_covers_home_nand_pin() {
    use server::config::Pin;
    use server::state::Note;

    let mut bench = on("withheld-log-plain", Tab::System);
    bench.app.state.log(Note::nand_access_on());
    bench.press(Key::Down);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(judged(&mut bench), Withheld::default(), "public log is sent");
    bench.press(controls::log::READER.key);
    assert_eq!(judged(&mut bench), Withheld::default(), "public log reader is sent");
    bench.press(Key::B);

    bench.app.state.log(Note::nand_pin("246 810"));
    assert_eq!(judged(&mut bench), Withheld { top: true, bottom: false }, "console-only log withholds top");
    let (header, [top, _], _) = decoded(&mut bench);
    assert_eq!(header.flags.marks.withheld, Withheld { top: true, bottom: false });
    assert!(top.iter().all(|pixel| *pixel == 0), "no pixel of console-only log reached page");

    let mut reader = on("withheld-log-reader", Tab::System);
    reader.app.state.log(Note::nand_pin("246 810"));
    reader.press(Key::Down);
    reader.press(Key::Down);
    reader.press(Key::A);
    reader.press(controls::log::READER.key);
    assert_eq!(judged(&mut reader), BOTH, "console-only log reader withholds both screens");
    let (header, [top, bottom], _) = decoded(&mut reader);
    assert_eq!(header.flags.marks.withheld, BOTH);
    assert!(top.iter().chain(&bottom).all(|pixel| *pixel == 0));

    // Home covers the NAND PIN with page PIN off.
    let mut seen = Vec::new();
    for digits in ["000000", "246810", "975310", "999999"] {
        let cfg = Settings {
            is_pin_enabled: false,
            is_debug: true,
            is_nand_on: true,
            nand_pin: Pin::parse(digits),
            ..answered()
        };
        let mut bench = Bench::new(&format!("withheld-home-nand-{digits}"), Some(&cfg));
        bench.app.state.log(Note::nand_pin(&Pin::parse(digits).unwrap().spaced()));
        let (console, cover) = drawn_top(&mut bench);
        let (header, [top, _], _) = decoded(&mut bench);
        assert_eq!(header.flags.marks.withheld, Withheld::default());
        let changed = differing(&top, console.pixels());
        assert!(!changed.is_empty() && changed.iter().all(|x| cover.as_ref().is_some_and(|cover| cover.crosses(*x))));
        seen.push(top);
    }
    let first = &seen[0];
    for other in &seen[1..] {
        assert_eq!(differing_rows(other, first), Vec::<usize>::new());
    }
}
