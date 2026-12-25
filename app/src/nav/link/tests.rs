use server::install::link::MOST_LINKS_BODY;
use server::storage::LAST_LINKS_FILE;
use ui::Language;
use ui::model::{Bottom, Key, Line, Prompt, Tab, Tone};

use super::entry;
use crate::nav::Flow;
use crate::nav::confirm::Ask;
use crate::nav::tests::{confirm, on, pass_guard, prompt, words};
use crate::tests::Bench;
use crate::whole::FsExt;

const LINK: &str = "https://files.example.com/games/puzzle/lantern-quest.cia";

/// Remote install's Y, then the chooser's Y: the keyboard.
fn keyboard(bench: &mut Bench) -> (String, String) {
    bench.press(Key::Y);
    let Flow::Type(input) = confirm(bench) else { panic!("no keyboard") };
    (input.hint.to_string(), input.initial)
}

/// The links kept for next time, as written.
fn kept(bench: &Bench) -> Option<String> {
    bench.app.sd.read_all(LAST_LINKS_FILE).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Every line logged so far.
fn log(bench: &Bench) -> Vec<String> {
    let locale = Language::DEFAULT.locale();
    bench.app.state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(locale)).collect())
}

/// As if the open prompt had shown for a while.
fn unguarded(bench: &mut Bench) {
    pass_guard(bench);
}

/// The chooser's buttons: key, label, whether open.
fn buttons(asked: &Prompt) -> Vec<(Option<Key>, &str, bool)> {
    asked.choices.iter().map(|own| (own.key, own.label.as_str(), own.is_enabled)).collect()
}

#[test]
fn remote_install_on_home_opens_its_chooser() {
    let mut bench = on("link-entry", Tab::Home);
    let Bottom::Home(home) = bench.screens().1.body else { panic!("not Home") };
    assert!(home.is_online);
    bench.press(Key::Y);
    let asked = prompt(&mut bench);
    assert_eq!(words(&asked), ("Remote install".into(), String::new(), Vec::new()));
    let wanted =
        [(Some(Key::A), "Scan QR code", true), (Some(Key::Y), "Type a link", true), (Some(Key::X), "Last link", false)];
    assert_eq!(buttons(&asked), wanted, "no link kept yet");
    assert_eq!((asked.confirm.as_ref(), asked.alternative.as_ref(), asked.cancel.key), (None, None, Key::B));
}

#[test]
fn without_wifi_remote_install_is_dimmed_and_says_why() {
    let mut bench = on("link-offline", Tab::Home);
    bench.view.status.has_wifi = false;
    let Bottom::Home(home) = bench.screens().1.body else { panic!("not Home") };
    assert!(!home.is_online);
    bench.press(Key::Y);
    assert!(bench.nav.ask.is_none());
    assert_eq!(bench.toast().as_deref(), Some("Not started: no Wi-Fi"));
}

#[test]
fn a_link_installs_while_the_server_is_stopped() {
    let mut bench = on("link-stopped", Tab::Home);
    bench.app.should_serve = false;
    keyboard(&mut bench);
    bench.nav.typed(&bench.app, Some(LINK.into()));
    confirm(&mut bench);
    assert!(bench.app.server.is_none());
    let lines = log(&bench);
    assert!(lines.contains(&format!("QUEUE {LINK}")), "queued without the server: {lines:?}");
    assert_eq!(kept(&bench).as_deref(), Some(format!("{LINK}\n").as_str()));
}

#[test]
fn the_pad_and_a_reach_every_button_of_the_chooser() {
    let mut bench = on("link-pad", Tab::Home);
    bench.app.sd.mkdirs(server::paths::parent(LAST_LINKS_FILE)).unwrap();
    bench.app.sd.write_all(LAST_LINKS_FILE, format!("{LINK}\n").as_bytes()).unwrap();
    bench.press(Key::Y);
    assert_eq!(prompt(&mut bench).cursor, 0, "Scan QR code first");
    for wanted in [1, 2, 3, 0] {
        bench.press(Key::Down);
        assert_eq!(prompt(&mut bench).cursor, wanted, "Type a link, Last link, Cancel, then round");
    }
    bench.press(Key::Up);
    unguarded(&mut bench);
    bench.press(Key::A);
    assert!(bench.nav.ask.is_none(), "A on Cancel cancels");
    bench.press(Key::Y);
    bench.press(Key::Down);
    bench.press(Key::Down);
    unguarded(&mut bench);
    bench.press(Key::A);
    assert_eq!(prompt(&mut bench).title, "Install?", "A on Last link asks about it");
}

#[test]
fn a_typed_link_is_asked_about_by_host_and_path_end_then_queued_and_kept() {
    let mut bench = on("link-typed", Tab::Home);
    assert_eq!(keyboard(&mut bench), ("Link".into(), "https://".into()));
    bench.nav.typed(&bench.app, Some(LINK.into()));
    let asked = prompt(&mut bench);
    assert_eq!((asked.title.as_str(), asked.name.as_str()), ("Install?", ""));
    assert_eq!(asked.lines, [Line::link("files.example.com", ""), Line::new("lantern-quest.cia", Tone::Plain)]);
    assert_eq!(asked.confirm.map(|own| (own.key, own.label)), Some((Key::Y, "Install".into())));
    confirm(&mut bench);
    assert!(bench.nav.ask.is_none(), "nothing more to ask");
    assert_eq!(kept(&bench).as_deref(), Some(format!("{LINK}\n").as_str()));
}

#[test]
fn a_refused_link_says_why_and_is_not_kept() {
    let mut bench = on("link-refused", Tab::Home);
    keyboard(&mut bench);
    bench.nav.typed(&bench.app, Some("ftp://files.example.com/lantern-quest.cia".into()));
    let lines = vec!["Link is not http or https".to_string(), "Check the link".to_string()];
    let expected = ("Cannot install".to_string(), "ftp://files.example.com/lantern-quest.cia".to_string(), lines);
    assert_eq!(words(&prompt(&mut bench)), expected);
    bench.press(Key::B);
    assert!(bench.nav.ask.is_none() && kept(&bench).is_none());
    keyboard(&mut bench);
    bench.nav.typed(&bench.app, Some("ftp://files.example.com/a.cia?token=SECRET".into()));
    let logged = bench.logged();
    assert!(logged.contains("ftp://files.example.com/a.cia") && !logged.contains("SECRET"), "{logged}");
}

#[test]
fn a_refused_link_with_credentials_hides_them_from_prompt_and_log() {
    let mut bench = on("link-credentials", Tab::Home);
    keyboard(&mut bench);
    let link = "https://secret-user:secret-pass@files.example.com/lantern-quest.cia?token=secret-query";
    bench.nav.typed(&bench.app, Some(link.into()));
    let asked = prompt(&mut bench);
    let lines = vec!["Links with a user name or password are not supported".to_string(), "Check the link".to_string()];
    let name = "https://files.example.com/lantern-quest.cia".to_string();
    assert_eq!(words(&asked), ("Cannot install".to_string(), name, lines));
    let logged = bench.logged();
    assert!(logged.contains("INSTALL https://files.example.com/lantern-quest.cia: links with a user name"), "{logged}");
    for secret in ["secret-user", "secret-pass", "secret-query"] {
        assert!(!format!("{asked:?}").contains(secret) && !logged.contains(secret), "{secret}");
    }
}

#[test]
fn a_typed_link_without_a_scheme_hides_credentials_from_prompt_and_log() {
    let mut bench = on("link-credentials-no-scheme", Tab::Home);
    keyboard(&mut bench);
    bench.nav.typed(&bench.app, Some("user:pass@host/file".into()));
    let asked = prompt(&mut bench);
    assert_eq!(asked.title, "Cannot install");
    assert_eq!(asked.name, "http://host/file");
    let logged = bench.logged();
    assert_eq!(logged, "INSTALL http://host/file: links with a user name or password are not supported");
    assert!(!asked.name.contains("user") && !asked.name.contains("pass"), "{}", asked.name);
    let object = logged.split(": links with").next().unwrap_or_default();
    assert!(!object.contains("user") && !object.contains("pass"), "{object}");
}

#[test]
fn a_mistyped_link_hides_its_password_from_prompt_and_log() {
    let links = [
        ("https://user:left/right@files.example.com/a.cia", "https://***@files.example.com/a.cia"),
        ("https:/user:leftright@files.example.com/a.cia", "http://***@files.example.com/a.cia"),
        ("https://https://user:leftright@files.example.com/a.cia", "https://***@files.example.com/a.cia"),
        ("https://user:left?right@files.example.com/a.cia", "https://***"),
        ("https://user:left#right@files.example.com/a.cia", "https://***"),
        ("https://user:leftright", "https://user:***"),
        ("https://user\u{ff1a}left/right\u{ff20}files.example.com/a.cia", "https://***@files.example.com/a.cia"),
        ("https://user\u{ff1a}leftright", "https://user\u{ff1a}***"),
    ];
    for (at, (link, name)) in links.into_iter().enumerate() {
        let mut bench = on(&format!("link-mistyped-{at}"), Tab::Home);
        keyboard(&mut bench);
        bench.nav.typed(&bench.app, Some(link.into()));
        let (asked, logged) = (prompt(&mut bench), bench.logged());
        assert_eq!((asked.title.as_str(), asked.name.as_str()), ("Cannot install", name), "{link}");
        assert_eq!(logged, format!("INSTALL {name}: unreadable link"), "{link}");
        for part in ["left", "right"] {
            assert!(!format!("{asked:?}").contains(part) && !logged.contains(part), "{link}: {asked:?} {logged}");
        }
    }
}

#[test]
fn a_mistyped_link_that_reads_as_another_hides_its_password() {
    let links = [
        ("https//user:left/right@files.example.com", "https", ""),
        ("https//user:leftright@files.example.com/a.cia", "https", "a.cia"),
        ("https://user:80/right@files.example.com", "user", ""),
        ("https://user:80/right@files.example.com/", "user", ""),
        ("https://left/right@files.example.com/a.cia", "***@files.example.com", "a.cia"),
        ("https://left/right@files.example.com", "***@files.example.com", ""),
    ];
    for (at, (link, host, file)) in links.into_iter().enumerate() {
        let mut bench = on(&format!("link-misread-{at}"), Tab::Home);
        keyboard(&mut bench);
        bench.nav.typed(&bench.app, Some(link.into()));
        let one = prompt(&mut bench);
        let name = (!file.is_empty()).then(|| Line::new(file, Tone::Plain));
        assert_eq!(one.lines, [Line::link(host, "")].into_iter().chain(name).collect::<Vec<_>>(), "{link}");
        confirm(&mut bench);
        let Ask::InstallLinks { links } = entry(&bench.app, &format!("{link}\n{LINK}")) else { panic!("refused") };
        let both = super::question(&links);
        assert_eq!(both.lines[0], Line::link(host, file), "{link}");
        // The job may already have logged its end.
        let (last, logged) = (super::chooser(kept(&bench).as_deref()), log(&bench).join("\n"));
        assert!(logged.contains("QUEUE ") && logged.contains("***@files.example.com"), "{logged}");
        for part in ["left", "right"] {
            assert!(!format!("{one:?}{both:?}{last:?}{logged}").contains(part), "{link}: {logged}");
        }
    }
}

#[test]
fn a_planted_last_link_with_credentials_shows_only_its_public_part() {
    let mut bench = on("link-planted-credentials", Tab::Home);
    bench.app.sd.mkdirs(server::paths::parent(LAST_LINKS_FILE)).unwrap();
    let link = b"http://secret-user:secret-pass@files.example.com/a.cia?token=secret-query\n";
    bench.app.sd.write_all(LAST_LINKS_FILE, link).unwrap();
    bench.press(Key::Y);
    let asked = prompt(&mut bench);
    assert_eq!(asked.lines, [Line::new("http://files.example.com/a.cia", Tone::Plain)]);
    assert!(!format!("{asked:?}").contains("secret"));
}

#[test]
fn a_right_link_with_an_at_sign_is_known_in_the_question() {
    let links = [
        ("http://nas/a@b.cia", "***@b.cia", ""),
        ("http://nas/b@c/a.cia", "***@c", "a.cia"),
        ("http://nas/a.cia?mail=x@y", "nas", ""),
        ("http://nas/a.cia", "nas", "a.cia"),
    ];
    for (link, site, file) in links {
        let name = (!file.is_empty()).then(|| Line::new(file, Tone::Plain));
        let one: Vec<Line> = [Line::link(site, "")].into_iter().chain(name).collect();
        assert_eq!(super::question(&[link.into()]).lines, one, "{link}");
        assert_eq!(super::chooser(Some(link)).lines, one, "{link}");
        let both = format!("{link}\n{LINK}");
        assert_eq!(super::chooser(Some(&both)).lines[0], Line::link(site, file), "{link}");
    }
}

#[test]
fn a_query_without_its_question_mark_is_not_shown() {
    for (at, query) in ["%3Ftoken=secret", "&token=secret"].into_iter().enumerate() {
        let mut bench = on(&format!("link-query-{at}"), Tab::Home);
        keyboard(&mut bench);
        bench.nav.typed(&bench.app, Some(format!("{LINK}{query}")));
        let asked = prompt(&mut bench);
        assert_eq!(asked.lines, [Line::link("files.example.com", ""), Line::new("lantern-quest.cia", Tone::Plain)]);
        confirm(&mut bench);
        let (last, logged) = (super::chooser(kept(&bench).as_deref()), log(&bench));
        assert!(logged.contains(&format!("QUEUE {LINK}")), "{logged:?}");
        assert!(!format!("{asked:?}{last:?}{logged:?}").contains("secret"), "{logged:?}");
    }
}

#[test]
fn cancelling_the_keyboard_or_the_question_installs_nothing() {
    let mut bench = on("link-cancel", Tab::Home);
    keyboard(&mut bench);
    bench.nav.typed(&bench.app, None);
    assert!(bench.nav.ask.is_none() && !bench.nav.is_typing_link);
    keyboard(&mut bench);
    bench.nav.typed(&bench.app, Some(LINK.into()));
    assert!(matches!(bench.nav.ask, Some(Ask::InstallLinks { .. })));
    bench.press(Key::B);
    assert!(bench.nav.ask.is_none() && kept(&bench).is_none());
    assert!(bench.app.state.transfers().is_empty());
}

#[test]
fn last_link_again_asks_about_the_kept_links_and_x_does_nothing_without() {
    let mut bench = on("link-last", Tab::Home);
    bench.press(Key::Y);
    unguarded(&mut bench);
    bench.press(Key::X);
    assert!(matches!(bench.nav.ask, Some(Ask::LinkFrom { last: None })), "the chooser stays");
    bench.press(Key::B);
    let links = format!("{LINK}\nhttp://192.168.1.20/tool.3dsx\n");
    bench.app.sd.mkdirs(server::paths::parent(LAST_LINKS_FILE)).unwrap();
    bench.app.sd.write_all(LAST_LINKS_FILE, links.as_bytes()).unwrap();
    bench.press(Key::Y);
    let asked = prompt(&mut bench);
    let rows = [Line::link("files.example.com", "lantern-quest.cia"), Line::link("192.168.1.20", "tool.3dsx")];
    assert_eq!(asked.lines, rows, "a row for each");
    assert_eq!(buttons(&asked)[2], (Some(Key::X), "Last link", true));
    unguarded(&mut bench);
    bench.press(Key::X);
    let asked = prompt(&mut bench);
    assert_eq!(asked.title, "Install 2 packages?");
    assert_eq!(asked.lines, rows, "the question shows them alike");
}

#[test]
fn many_links_show_the_rows_that_fit_then_how_many_more() {
    let bench = on("link-many", Tab::Home);
    let typed =
        |count: usize| (0..count).map(|i| format!("http://192.168.1.{}/app{i}.cia", i + 10)).collect::<Vec<_>>();
    let asked = |count: usize| {
        let Ask::InstallLinks { links } = entry(&bench.app, &typed(count).join("\n")) else { panic!("refused") };
        super::question(&links).lines
    };
    let five = asked(5);
    assert!(five.len() == 5 && five.iter().all(|line| line.host.is_some()), "five fit whole");
    let six = asked(6);
    assert_eq!(six.len(), 5);
    assert_eq!(six[3], Line::link("192.168.1.13", "app3.cia"));
    assert_eq!(six[4], Line::new("… and 2 more", Tone::Muted));
}

#[test]
fn a_planted_list_of_many_lines_is_refused_on_last_link() {
    let mut bench = on("link-planted", Tab::Home);
    bench.app.sd.mkdirs(server::paths::parent(LAST_LINKS_FILE)).unwrap();
    bench.app.sd.write_all(LAST_LINKS_FILE, "a\n".repeat(MOST_LINKS_BODY / 2).as_bytes()).unwrap();
    bench.press(Key::Y);
    assert_eq!(prompt(&mut bench).lines.len(), 2, "one row, then how many more");
    unguarded(&mut bench);
    bench.press(Key::X);
    assert_eq!(prompt(&mut bench).title, "Cannot install");
}

#[test]
fn scanned_text_goes_in_as_it_is() {
    let bench = on("link-scanned", Tab::Home);
    let scanned = format!("{LINK}\r\nfiles.example.com/tool.3dsx\n");
    let Ask::InstallLinks { links } = entry(&bench.app, &scanned) else { panic!("refused") };
    assert_eq!(links, [LINK, "http://files.example.com/tool.3dsx"]);
}
