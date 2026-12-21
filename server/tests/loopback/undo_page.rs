//! What the page offers undo by: ids, folders, Done.

use std::fs;

use server::state::Finished;

use crate::fixture::Fixture;

const UNDO: &str = "x-undo";

fn console() -> Fixture {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.root.join("games/deep")).unwrap();
    fs::write(fixture.root.join("games/a.txt"), b"alpha").unwrap();
    fs::write(fixture.root.join("games/deep/b.txt"), b"beta").unwrap();
    fixture
}

fn last_undo(fixture: &Fixture) -> Option<u32> {
    match fixture.state.finished().pop() {
        Some(Finished::Job(job)) => job.undo,
        _ => None,
    }
}

#[test]
fn deletes_moves_and_replaces_name_their_undo_entry() {
    let fixture = console();
    let gone = fixture.call("DELETE", "/games/a.txt", &[], b"");
    assert_eq!(gone.headers.get(UNDO).map(|id| id.parse().unwrap()), last_undo(&fixture));
    let moved = fixture.call("MOVE", "/games/deep/b.txt", &[("Destination", "/games/c.txt")], b"");
    assert_eq!(moved.headers.get(UNDO).map(|id| id.parse().unwrap()), last_undo(&fixture));
    let fresh = fixture.call("PUT", "/games/n.txt", &[], b"one");
    assert!(fresh.status == 201 && !fresh.headers.contains_key(UNDO), "{:?}", fresh.headers);
    let replaced = fixture.call("PUT", "/games/n.txt", &[], b"two");
    assert_eq!(replaced.status, 204);
    assert_eq!(replaced.headers.get(UNDO).map(|id| id.parse().unwrap()), last_undo(&fixture));
    assert!(!fixture.call("MKCOL", "/games/new", &[], b"").headers.contains_key(UNDO));
}

#[test]
fn a_folder_undoes_its_newest_change_and_says_when_nothing_is_left() {
    let fixture = console();
    fixture.call("DELETE", "/games/a.txt", &[], b"");
    let back = fixture.call("POST", "/:api/undo/restore?folder=/games", &[], b"");
    assert_eq!(back.status, 200, "{}", back.text());
    assert!(back.text().contains("\"restored\":[{\"path\":\"/games/a.txt\""), "{}", back.text());
    assert_eq!(fs::read(fixture.root.join("games/a.txt")).unwrap(), b"alpha");
    let none = fixture.call("POST", "/:api/undo/restore?folder=/games", &[], b"");
    assert_eq!((none.status, none.text()), (200, "{\"restored\":[]}"));
    assert_eq!(fixture.call("GET", "/:api/undo/restore?folder=/games", &[], b"").status, 405);
    let other = [("Origin", "https://some.example")];
    assert_eq!(fixture.call("POST", "/:api/undo/restore?folder=/games", &other, b"").status, 403);
}

#[test]
fn undoing_a_replace_names_the_entry_that_keeps_the_newer_file() {
    let fixture = console();
    let replaced = fixture.call("PUT", "/games/a.txt", &[], b"newer");
    let id: u32 = replaced.headers[UNDO].parse().unwrap();
    let back = fixture.call("POST", &format!("/:api/undo/restore?id={id}"), &[], b"");
    assert_eq!(back.status, 200, "{}", back.text());
    let kept = last_undo(&fixture).filter(|kept| *kept != id);
    assert!(kept.is_some_and(|kept| back.text().contains(&format!("\"kept\":{kept}"))), "{}", back.text());
    assert_eq!(fs::read(fixture.root.join("games/a.txt")).unwrap(), b"alpha");
}

#[test]
fn the_done_list_carries_every_kind_with_its_state_and_undo_entry() {
    let fixture = console();
    let stamp = |fixture: &Fixture| {
        let info = fixture.call("GET", "/:api/info", &[], b"").text().to_string();
        assert!(info.contains("\"undo\":true"), "{info}");
        let at = info.find("\"ended\":").unwrap() + 8;
        info[at..].split(|character: char| !character.is_ascii_digit()).next().unwrap().parse::<u32>().unwrap()
    };
    let before = stamp(&fixture);
    fixture.call("DELETE", "/games/a.txt", &[], b"");
    let id = last_undo(&fixture).unwrap();
    assert_ne!(stamp(&fixture), before);
    let recent = fixture.call("GET", "/:api/recent", &[], b"").text().to_string();
    let ended_at = fixture.state.finished().last().and_then(Finished::ended_at).unwrap();
    let row = format!(
        "{{\"own\":true,\"kind\":\"delete\",\"name\":\"/games/a.txt\",\"undo\":{id},\"size\":null,\"ok\":true,\"message\":\"OK\",\"state\":\"done\",\"ended_at\":{ended_at}}}"
    );
    assert!(recent.contains(&row), "{recent}");
}
