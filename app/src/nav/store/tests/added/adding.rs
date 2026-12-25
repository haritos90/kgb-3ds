//! Adding a store: the chooser, the question and the refusals.

use server::store::sources::MOST_STORES;
use ui::model::Line;

use super::*;
use crate::nav::confirm::Ask;
use crate::nav::store::adding::{self, Adding};

/// The rows of a link's address in `prompt`.
fn address(prompt: &ui::model::Prompt) -> Vec<&str> {
    prompt.lines.iter().filter_map(|line| line.host.as_deref()).collect()
}

fn words(prompt: &ui::model::Prompt) -> (&str, &str, Vec<&str>) {
    (prompt.title.as_str(), prompt.name.as_str(), lines(prompt))
}

/// Why `text` is refused: the name, any address, then why.
fn refused(bench: &mut Bench, text: &str) -> (String, Vec<String>) {
    type_link(bench, text);
    let prompt = prompt(bench);
    assert_eq!((prompt.title.as_str(), prompt.confirm.is_none()), ("Cannot add this store", true), "{text}");
    assert_eq!((prompt.cancel.key, prompt.cancel.label.as_str()), (Key::B, "Back"));
    let said = address(&prompt).into_iter().chain(lines(&prompt)).filter(|line| !line.is_empty());
    let said = said.map(Into::into).collect();
    answer(bench, Key::B);
    assert_eq!(asked(bench), None);
    bench.press(Key::B);
    bench.press(Key::B);
    (prompt.name, said)
}

#[test]
fn the_last_section_row_asks_where_the_link_comes_from() {
    let mut bench = stocked("added-chooser");
    choose_add(&mut bench);
    let asked_for = prompt(&mut bench);
    let author = "An added store's apps come from its author. KGB does not vouch for them.";
    assert_eq!(words(&asked_for), ("Add a store", "", vec![author]));
    let buttons: Vec<_> = asked_for.choices.iter().map(|own| (own.key, own.label.as_str())).collect();
    assert_eq!(buttons, [(Some(Key::A), "Scan QR code"), (Some(Key::Y), "Type a link")]);
    assert_eq!(asked_for.cancel.label, "Cancel");
    answer(&mut bench, Key::B);
    assert_eq!(asked(&mut bench), None);
    assert_eq!(at_cursor(&mut bench), "Add a store", "the page stays as it was");
}

#[test]
fn a_typed_link_is_asked_about_then_its_section_opens() {
    let mut bench = stocked("added-typed");
    serve(&bench, LINK, shelf(SHELF, 1, &[sold("Moth Radio"), sold("Glass Tides")]));
    type_link(&mut bench, LINK);
    let question = prompt(&mut bench);
    assert_eq!((question.title.as_str(), question.name.as_str()), ("Add this store?", ""));
    assert_eq!(question.lines, [Line::link("apps.example.com/shelf.unistore", "")]);
    let confirm = question.confirm.map(|own| (own.key, own.label));
    assert_eq!((confirm, question.cancel.label.as_str()), (Some((Key::Y, "Add".into())), "Cancel"));
    assert!(bench.app.stores.list().is_empty(), "nothing joins before Y");
    answer(&mut bench, Key::Y);
    settle(&mut bench);
    let shown = added(&mut bench);
    assert_eq!((shown.store.as_str(), shown.list.rows.total, shown.list.has_table), (SHELF, 2, true));
    assert_eq!(names_of(&shown), ["Glass Tides", "Moth Radio"]);
}

fn names_of(shown: &AddedList) -> Vec<&str> {
    shown.list.rows.rows.iter().map(|row| row.name.as_str()).collect()
}

#[test]
fn the_question_shows_whose_file_it_is_and_the_port() {
    let mut bench = stocked("added-whose");
    for (link, wanted) in [
        ("raw.example.com/someone/db/main/shelf.unistore", "raw.example.com/someone/db/main/shelf.unistore"),
        ("https://apps.example.com:443/shelf.unistore", "apps.example.com/shelf.unistore"),
        ("https://apps.example.com:8443/shelf.unistore", "apps.example.com:8443/shelf.unistore"),
    ] {
        type_link(&mut bench, link);
        assert_eq!(address(&prompt(&mut bench)).concat(), wanted);
        answer(&mut bench, Key::B);
        bench.press(Key::B);
        bench.press(Key::B);
    }
}

#[test]
fn a_mistyped_store_link_hides_its_password() {
    let mut bench = stocked("added-mistyped");
    for (link, name) in [
        ("https://user:left/right@apps.example.com/shelf.unistore", "***@apps.example.com/shelf.unistore"),
        ("https:/user:left/right@apps.example.com/shelf.unistore", "***@apps.example.com/shelf.unistore"),
        ("http://user:80/right@apps.example.com/shelf.unistore", "http://***@apps.example.com/shelf.unistore"),
        ("https://user:left?right@apps.example.com/shelf.unistore", "***"),
    ] {
        let (named, said) = refused(&mut bench, link);
        assert_eq!(named, name);
        assert!(!said.concat().contains("right"), "{said:?}");
    }
    for marks in [[":", "@"], ["\u{ff1a}", "\u{ff20}"]] {
        let [colon, at] = marks;
        type_link(&mut bench, &format!("https//user{colon}left/right{at}apps.example.com/shelf.unistore"));
        assert_eq!(address(&prompt(&mut bench)).concat(), "***@apps.example.com/shelf.unistore");
        answer(&mut bench, Key::B);
        bench.press(Key::B);
        bench.press(Key::B);
    }
    assert!(!bench.logged().contains("right"));
}

#[test]
fn a_scanned_code_leads_to_the_same_question() {
    let mut bench = stocked("added-scanned");
    serve(&bench, LINK, shelf(SHELF, 1, &[sold("Moth Radio")]));
    let Ask::AddStore(Adding::This(link)) = adding::entry(&bench.app, LINK) else { panic!("refused") };
    assert_eq!(link, LINK);
    bench.nav.open(Ask::AddStore(Adding::This(link)));
    answer(&mut bench, Key::Y);
    settle(&mut bench);
    assert_eq!(added(&mut bench).store, SHELF);
}

#[test]
fn a_refused_link_says_why_and_adds_nothing() {
    let mut bench = stocked("added-refused");
    let http = refused(&mut bench, "http://apps.example.com/shelf.unistore");
    assert_eq!(http.0, "http://apps.example.com/shelf.unistore");
    assert_eq!(http.1, ["Address not encrypted", "Use a link that starts with https://"]);
    let covered = refused(&mut bench, "https://db.universal-team.net/unistore/universal-db.unistore");
    assert_eq!(covered.1, ["Its apps are under Homebrew already"]);
    let broken = refused(&mut bench, "https://");
    assert_eq!(broken.1.len(), 1, "{broken:?}");
    assert!(bench.app.stores.list().is_empty() && !bench.app.stores.is_waiting());
}

#[test]
fn a_store_listed_already_is_named_not_its_link() {
    let mut bench = shop("added-twice", &[sold("Moth Radio")]);
    let (name, said) = refused(&mut bench, "https://APPS.example.com:443/shelf.unistore");
    assert_eq!(said, ["apps.example.com/shelf.unistore", "Store already added"]);
    assert_eq!(name, SHELF);
    assert_eq!(bench.app.stores.list().len(), 1);
}

#[test]
fn a_link_with_a_query_is_shown_without_it() {
    let mut bench = stocked("added-secret");
    type_link(&mut bench, "https://apps.example.com/shelf.unistore?token=sesame");
    let asked_for = prompt(&mut bench);
    assert_eq!(address(&asked_for), ["apps.example.com/shelf.unistore?…"]);
    let shown = format!("{asked_for:?}");
    assert!(!shown.contains("sesame"), "{shown}");
    answer(&mut bench, Key::Y);
    settle(&mut bench);
    let shown = format!("{:?}", bench.screens());
    assert!(shown.contains("apps.example.com") && !shown.contains("sesame"), "{shown}");
}

#[test]
fn a_ninth_store_is_not_offered_and_the_row_says_why() {
    let mut bench = stocked("added-full");
    for at in 0..MOST_STORES {
        let link = format!("https://apps.example.com/{at}.unistore");
        serve(&bench, &link, shelf(&format!("Store {at}"), 1, &[sold("Moth Radio")]));
        add(&mut bench, &link);
        assert_eq!(added(&mut bench).store, format!("Store {at}"));
    }
    choose_add(&mut bench);
    assert_eq!(asked(&mut bench), None);
    let page = menu(&mut bench);
    let last = page.rows.rows.last().unwrap();
    assert_eq!((last.name.as_str(), last.value.as_str()), ("Add a store", "Remove a store first"));
    assert_eq!((last.opens, last.is_enabled, page.rows.total), (Opens::Nothing, false, MOST_STORES + 3));
    bench.press(Key::B);
    bench.press(Key::B);
    let mut seen = Vec::new();
    for _ in 0..MOST_STORES + 2 {
        bench.press(Key::Select);
        bench.screens();
        seen.push(match bench.screens().0.body {
            Top::Store(list) => format!("{:?}", list.section),
            Top::AddedStore(shown) => shown.store,
            _ => panic!("not the Store"),
        });
    }
    let own = (0..MOST_STORES - 1).map(|at| format!("Store {at}")).chain(["Store 7".into()]);
    let wanted: Vec<String> = ["Homebrew".into(), "Games".into()].into_iter().chain(own).collect();
    assert_eq!(seen, wanted, "SELECT goes round all of them");
}
