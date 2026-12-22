//! Play later as the page lists and changes it.

use std::fs;
use std::sync::mpsc;

use server::games::{TitleIds, play_later};
use server::host::HostFs;
use server::platform::{Media, Title};
use server::storage::PLAY_LATER_FILE;

use crate::fixture::{Client, Fixture, Response, spawn};
use crate::games_table;
use crate::store::{console, ids, number, place, refuses, store_turn};

const KEPT: u64 = 0x0004_0000_00AB_C100;
const GONE: u64 = 0x0004_0000_00DE_F200;
const TABLE: &str = "title\tkind\tupdate\tdlc\treleased\tgenres\tfeatures\tlanguages\tplatform\tname\tpublisher\n\
                     0004000000ABC100\tgame\t\t\t16200\tpuzzle|action\t\ten\tcard_download\tMarrowind Tales\tSkiffwright\n";

fn listed(fixture: &Fixture, query: &str) -> String {
    let reply = fixture.call("GET", &format!("/:api/play_later{query}"), &[], b"");
    assert_eq!((reply.status, reply.headers["cache-control"].as_str()), (200, "no-store"), "{query}");
    reply.text().to_string()
}

/// Asks to change title `id`.
fn change(fixture: &Fixture, method: &str, id: u64) -> Response {
    fixture.call(method, &format!("/:api/play_later?id={id:016X}"), &[], b"")
}

fn refused(reply: &Response, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{}", reply.text());
    assert!(reply.text().contains(&format!(r#""code":"{code}""#)), "{}", reply.text());
}

#[test]
fn the_list_answers_newest_first_with_or_without_the_table() {
    let fixture = Fixture::new();
    let head = |state: &str, has_table: bool, counts: [usize; 3]| {
        let [all, installed, rest] = counts;
        format!(
            r#"{{"state":"{state}","table":{has_table},"total":{all},"matched":{all},"counts":{{"all":{all},"installed":{installed},"not_installed":{rest}}},"first":0,"games":"#
        )
    };
    assert_eq!(listed(&fixture, ""), format!("{}[]}}", head("never", false, [0, 0, 0])));
    let card = HostFs::new(&fixture.root).unwrap();
    play_later::add(&card, KEPT, "Marrowind Tales", 1000, &TitleIds::default()).unwrap();
    play_later::add(&card, GONE, "Pellucid Drift", 2000, &TitleIds::default()).unwrap();
    fixture.system.add_title(Title { id: GONE, media: Some(Media::Sd), ..Title::default() });
    let missing = |id: &str, name: &str, added: u32, installed: bool| {
        format!(
            r#"{{"id":"{id}","name":"{name}","publisher":"","released":null,"year":null,"kind":null,"platform":null,"genres":[],"languages":[],"region":null,"product":"","installed":{installed},"listed":true,"added":{added},"found":false}}"#
        )
    };
    let gone = missing("0004000000DEF200", "Pellucid Drift", 2000, true);
    let without = missing("0004000000ABC100", "Marrowind Tales", 1000, false);
    assert_eq!(listed(&fixture, ""), format!("{}[{gone},{without}]}}", head("never", false, [2, 1, 1])));
    place(&fixture, TABLE);
    let kept = r#"{"id":"0004000000ABC100","name":"Marrowind Tales","publisher":"Skiffwright","released":"2014-05-10","year":2014,"kind":"game","platform":"card_download","genres":["action","puzzle"],"languages":["EN"],"region":null,"product":"","installed":false,"listed":true,"added":1000,"found":true}"#;
    assert_eq!(listed(&fixture, ""), format!("{}[{gone},{kept}]}}", head("current", true, [2, 1, 1])));
}

#[test]
fn a_game_is_added_once_and_taken_off_once() {
    let fixture = console();
    let id = games_table::id(6);
    let turn = store_turn(&fixture);
    let added = change(&fixture, "POST", id);
    assert_eq!(added.status, 200);
    let since = number(added.text(), "added");
    assert_eq!(added.text(), format!(r#"{{"listed":true,"added":{since}}}"#));
    assert_ne!(store_turn(&fixture), turn);
    let again = change(&fixture, "POST", id);
    assert_eq!((again.status, again.text()), (200, added.text()));
    let rows = listed(&fixture, "");
    assert_eq!((ids(&rows), number(&rows, "total")), (vec![format!("{id:016X}")], 1));
    let games = fixture.call("GET", "/:api/store/games?copies=all&q=mivvik&count=100", &[], b"");
    let marked = games.text().split(r#"{"id":""#).find(|row| row.starts_with(&format!("{id:016X}")));
    assert!(marked.unwrap().contains(r#""listed":true"#));
    let turn = store_turn(&fixture);
    for _ in 0..2 {
        let removed = change(&fixture, "DELETE", id);
        assert_eq!((removed.status, removed.text()), (200, r#"{"listed":false}"#));
    }
    assert_ne!(store_turn(&fixture), turn);
    assert!(ids(&listed(&fixture, "")).is_empty());
}

#[test]
fn installed_unknown_and_broken_titles_and_a_full_list_are_refused() {
    let fixture = console();
    fixture.system.add_title(Title { id: games_table::id(3), media: Some(Media::Sd), ..Title::default() });
    refused(&change(&fixture, "POST", games_table::id(3)), 409, "play_later_installed");
    refused(&change(&fixture, "POST", GONE), 404, "not_in_games_table");
    refused(&change(&fixture, "POST", games_table::id(9)), 404, "not_in_games_table");
    for method in ["POST", "DELETE"] {
        for query in ["", "?id=", "?id=12", "?id=0004000000ABCG00"] {
            let reply = fixture.call(method, &format!("/:api/play_later{query}"), &[], b"");
            refused(&reply, 400, "invalid_title_id");
        }
    }
    let line = |at: usize| format!("{:016X}\t{at}\tFiller {at}\n", GONE + at as u64 * 0x100);
    let full: String = (0..play_later::ENTRIES_MAX).map(line).collect();
    fs::write(fixture.root.join(PLAY_LATER_FILE.trim_start_matches('/')), full).unwrap();
    refused(&change(&fixture, "POST", games_table::id(6)), 409, "play_later_full");
    assert_eq!(change(&fixture, "DELETE", GONE).status, 200);
    assert_eq!(change(&fixture, "POST", games_table::id(6)).status, 200);
}

#[test]
fn games_added_at_once_from_two_pages_are_both_kept() {
    let fixture = console();
    let port = fixture.server.port();
    let (send, answers) = mpsc::channel();
    for rows in [[0, 1, 2, 3], [10, 11, 12, 3]] {
        let send = send.clone();
        spawn(move || {
            let mut client = Client::new(port);
            for row in rows {
                let path = format!("/:api/play_later?id={:016X}", games_table::id(row));
                send.send(client.request("POST", &path, &[], b"").status).unwrap();
            }
        });
    }
    drop(send);
    assert_eq!(answers.iter().collect::<Vec<_>>(), [200; 8]);
    let mut kept = ids(&listed(&fixture, ""));
    kept.sort_unstable();
    let mut wanted: Vec<String> = [0, 1, 2, 3, 10, 11, 12].map(|row| format!("{:016X}", games_table::id(row))).to_vec();
    wanted.sort_unstable();
    assert_eq!(kept, wanted);
}

#[test]
fn the_list_is_narrowed_ordered_and_windowed_as_asked() {
    let fixture = console();
    for row in [0, 5, 14, 20, 33] {
        assert_eq!(change(&fixture, "POST", games_table::id(row)).status, 200);
    }
    let all = ids(&listed(&fixture, ""));
    assert_eq!(all[0], format!("{:016X}", games_table::id(33)));
    assert_eq!(ids(&listed(&fixture, "?first=1&count=2")), all[1..3]);
    assert!(ids(&listed(&fixture, "?first=5")).is_empty());
    let mut oldest = ids(&listed(&fixture, "?sort=added&desc=0"));
    oldest.reverse();
    assert_eq!(oldest, all);
    let dsiware = listed(&fixture, "?kind=dsiware");
    assert_eq!((number(&dsiware, "matched"), number(&dsiware, "total")), (1, 5));
    assert_eq!(number(&listed(&fixture, "?filter=installed"), "matched"), 0);
    let bad = [("sort", "stars"), ("filter", "new"), ("kind", "addon"), ("genre", "x"), ("desc", "2"), ("count", "0")];
    for (key, value) in bad {
        refuses(&fixture, &format!("/:api/play_later?{key}={value}"), key);
    }
    refuses(&fixture, "/:api/play_later?first=x", "first");
}
