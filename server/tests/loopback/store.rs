//! The Store's games as the page asks for them.

use std::collections::HashSet;
use std::fs;

use server::config::Settings;
use server::games;
use server::host::{HostFs, HostSystem};
use server::platform::{Media, Title};
use server::storage::GAMES_FILE;
use server::store::CheckState;
use server::store::shelf::Share;

use crate::fixture::Fixture;
use crate::games_table;

/// Puts `table` on the fixture's card and indexes it.
pub fn place(fixture: &Fixture, table: &str) {
    fs::write(fixture.root.join(GAMES_FILE.trim_start_matches('/')), table).unwrap();
    games::build(&HostFs::new(&fixture.root).unwrap()).unwrap();
}

/// A server whose card holds the made-up table.
pub fn console() -> Fixture {
    let fixture = Fixture::new();
    place(&fixture, &games_table::table());
    fixture
}

/// The IDs of an answer's rows, in order.
pub fn ids(answer: &str) -> Vec<String> {
    answer.split(r#"{"id":""#).skip(1).map(|row| row[..16].to_string()).collect()
}

/// The first number an answer names `key`.
pub fn number(answer: &str, key: &str) -> u64 {
    let (_, rest) = answer.split_once(&format!("\"{key}\":")).unwrap();
    rest.split([',', '}']).next().unwrap().parse().unwrap()
}

/// The answer to a window of the games.
pub fn asked(fixture: &Fixture, query: &str) -> String {
    let reply = fixture.call("GET", &format!("/:api/store/games?{query}"), &[], b"");
    assert_eq!((reply.status, reply.headers["cache-control"].as_str()), (200, "no-store"), "{query}");
    reply.text().to_string()
}

pub fn store_turn(fixture: &Fixture) -> u64 {
    number(fixture.call("GET", "/:api/info", &[], b"").text(), "store")
}

/// Refuses `path` naming the parameter `key`.
pub fn refuses(fixture: &Fixture, path: &str, key: &str) {
    let reply = fixture.call("GET", path, &[], b"");
    assert_eq!(reply.status, 400, "{path}");
    let text = reply.text();
    assert!(text.contains(r#""code":"invalid_request""#), "{path}: {text}");
    assert!(text.contains(&format!(r#""detail":"{key}""#)), "{path}: {text}");
}

fn hex(row: usize) -> String {
    format!("{:016X}", games_table::id(row))
}

#[test]
fn windows_join_into_the_whole_list() {
    let fixture = console();
    let window = |first: usize, count: usize| asked(&fixture, &format!("copies=all&first={first}&count={count}"));
    let start = window(0, 100);
    let matched = number(&start, "matched") as usize;
    assert_eq!(number(&start, "total"), games_table::ROWS as u64);
    let mut all = ids(&start);
    while all.len() < matched {
        let next = window(all.len(), 100);
        assert_eq!((number(&next, "matched") as usize, number(&next, "first") as usize), (matched, all.len()));
        all.extend(ids(&next));
    }
    assert_eq!((all.len(), all.iter().collect::<HashSet<_>>().len()), (matched, matched));
    assert_eq!(ids(&window(150, 7)), all[150..157]);
    assert_eq!(ids(&window(matched - 3, 50)), all[matched - 3..]);
    for past in [matched, matched + 1000] {
        let empty = window(past, 50);
        assert!(ids(&empty).is_empty() && number(&empty, "matched") as usize == matched, "{empty}");
    }
    assert_eq!(ids(&asked(&fixture, "copies=all")), all[..50], "the count when none is named");
}

#[test]
fn a_row_carries_what_the_page_shows() {
    let fixture = console();
    fixture.system.add_title(Title { id: games_table::id(0), media: Some(Media::Sd), ..Title::default() });
    let answer = asked(&fixture, "q=%E3%81%BB%E3%81%97+brindle&filter=installed");
    let row = r#"{"id":"0004000000100000","name":"ほしのかけら 0","publisher":"Brindle Works","released":"2011-01-26","year":2011,"kind":"game","platform":"card_download","genres":["action"],"languages":["EN","JA"],"region":"JPN","product":"CTR-P-AAAJ","installed":true,"listed":false}"#;
    let (head, rows) = answer.split_once(r#""first":0,"games":"#).unwrap();
    assert_eq!(rows, format!("[{row}]}}"));
    assert!(head.starts_with(r#"{"state":"current","table":true,"total":360,"matched":1,"counts":{"all":"#), "{head}");
}

#[test]
fn a_search_finds_two_words_in_either_order_and_counts_follow_it() {
    let fixture = console();
    fixture.system.add_title(Title { id: games_table::id(2), media: Some(Media::Sd), ..Title::default() });
    let forward = asked(&fixture, "copies=all&count=100&q=works+fennick");
    let backward = asked(&fixture, "copies=all&count=100&q=FENNICK++works");
    assert!(!ids(&forward).is_empty() && ids(&forward) == ids(&backward));
    assert!(number(&forward, "matched") < number(&asked(&fixture, "copies=all&q=fennick"), "matched"));
    let counts = |answer: &str| ["all", "installed", "not_installed"].map(|key| number(answer, key));
    let [all, installed, not_installed] = counts(&asked(&fixture, "copies=all&kind=game&q=zorbel"));
    assert!(all == installed + not_installed && installed == 1, "{all} {installed}");
    let rest = asked(&fixture, "copies=all&kind=game&q=zorbel&filter=not_installed");
    assert_eq!((counts(&rest), number(&rest, "matched")), ([all, installed, not_installed], not_installed));
}

#[test]
fn one_copy_of_a_game_is_the_consoles_unless_all_are_asked_for() {
    let fixture = console();
    let share = Share { region: Some("EUR"), ..Share::default() };
    fixture.state.shelf().publish(share);
    let one = asked(&fixture, "count=100");
    assert_eq!(number(&one, "matched") as usize, games_table::ROWS / 3);
    for same in ["copies=one&count=100", "region=console&count=100", "region=EUR&count=100"] {
        assert_eq!(asked(&fixture, same), one, "{same}");
    }
    assert!(!one.contains(r#""region":"JPN""#));
    assert_eq!(asked(&fixture, "copies=all&region=JPN"), asked(&fixture, "copies=all"));
    for region in ["USA", "JPN"] {
        let chosen = asked(&fixture, &format!("region={region}&count=100"));
        assert!(chosen.contains(&format!(r#""region":"{region}""#)) && chosen != one, "{region}");
        assert_eq!(number(&chosen, "matched"), number(&one, "matched"));
        fixture.state.shelf().publish(Share { region: Some(region), ..Share::default() });
        assert_eq!(asked(&fixture, "count=100"), chosen, "a console of {region}");
    }
    let every = asked(&fixture, "copies=all&q=brindle&count=100");
    assert!(every.contains(r#""region":"JPN""#) && !every.contains(r#""kind":"addon""#));
}

#[test]
fn orders_and_kinds_are_the_requests() {
    let fixture = console();
    let days = |query: &str| -> Vec<String> {
        let answer = asked(&fixture, query);
        answer.split(r#""released":""#).skip(1).map(|row| row[..10].to_string()).collect()
    };
    let (newest, oldest) = (days("sort=released&count=100"), days("sort=released&desc=0&count=100"));
    assert!(newest.is_sorted_by(|newer, older| newer >= older) && oldest.is_sorted());
    assert!(newest.len() > 10 && newest[0] > oldest[0]);
    let demos = asked(&fixture, "kind=demo&genre=&copies=all&count=100");
    assert_eq!(ids(&demos).len(), demos.matches(r#""kind":"demo""#).count());
    let puzzles = asked(&fixture, "genre=puzzle&copies=all&count=100");
    assert!(ids(&puzzles).len() > 9 && !puzzles.contains(r#""genres":["action"]"#));
}

#[test]
fn without_a_table_the_answer_is_empty_and_says_how_checking_went() {
    let fixture = Fixture::new();
    let empty = |state: &str| {
        format!(
            r#"{{"state":"{state}","table":false,"total":0,"matched":0,"counts":{{"all":0,"installed":0,"not_installed":0,"play_later":0}},"first":0,"games":[]}}"#
        )
    };
    assert_eq!(asked(&fixture, ""), empty("never"));
    for (check, state) in [(CheckState::Checking, "checking"), (CheckState::Failed, "failed")] {
        let turn = store_turn(&fixture);
        fixture.state.shelf().publish(Share { games: check, ..Share::default() });
        assert_ne!(store_turn(&fixture), turn);
        assert_eq!(asked(&fixture, "first=0"), empty(state));
    }
    place(&fixture, &games_table::table());
    fixture.state.shelf().publish(Share { games: CheckState::Current, ..Share::default() });
    assert!(asked(&fixture, "count=1").starts_with(r#"{"state":"current","table":true"#));
}

#[test]
fn a_new_table_answers_the_next_request() {
    let fixture = console();
    let before = asked(&fixture, "q=zorbel&copies=all");
    let whole = games_table::table();
    let shorter: String = whole.split_inclusive('\n').take(40).collect();
    let turn = store_turn(&fixture);
    place(&fixture, &shorter);
    let after = asked(&fixture, "q=zorbel&copies=all");
    assert_eq!(number(&after, "total"), 39);
    assert!(number(&after, "matched") < number(&before, "matched") && ids(&after).contains(&hex(2)));
    assert_ne!(store_turn(&fixture), turn);
}

#[test]
fn every_bad_parameter_is_refused_by_name() {
    let fixture = console();
    let bad = [
        ("filter", "updates"),
        ("filter", "ALL"),
        ("kind", "addon"),
        ("kind", "boardgame"),
        ("genre", "none"),
        ("copies", "two"),
        ("region", "KOR"),
        ("region", "usa"),
        ("sort", "added"),
        ("sort", "stars"),
        ("desc", "yes"),
        ("first", "-1"),
        ("first", "99999999999999999999999"),
        ("count", "0"),
        ("count", "101"),
        ("count", "ten"),
    ];
    for (key, value) in bad {
        refuses(&fixture, &format!("/:api/store/games?{key}={value}"), key);
    }
    for (method, path) in [("POST", "store/games"), ("GET", "play_later")] {
        assert_eq!(fixture.call(method, &format!("/:api/{path}"), &[], b"").status, 405, "{method} {path}");
    }
}

#[test]
fn the_store_asks_for_the_pin_like_every_other_route() {
    let settings = Settings { is_pin_enabled: true, ..Settings::default() };
    let fixture = Fixture::configured(&settings, HostSystem::default(), None);
    for (method, path) in
        [("GET", "store/homebrew"), ("GET", "store/games"), ("POST", "play_later"), ("DELETE", "play_later")]
    {
        assert_eq!(fixture.call(method, &format!("/:api/{path}"), &[], b"").status, 401, "{method} {path}");
    }
}
