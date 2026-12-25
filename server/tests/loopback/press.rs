//! Pressing from the page: the header, watchers, limits, refusals.

use std::time::{Duration, Instant};

use server::config::Settings;
use server::host::HostSystem;
use server::mirror::ConsoleOnly;
use server::state::{Ask, MOST_PRESS_BYTES, MOST_PRESS_LINES, PageKey, Press, State, Watch};

use crate::fixture::{Fixture, Response};

const PAGE: (&str, &str) = ("X-Requested-With", "XMLHttpRequest");
const RIGHT: (&str, &str) = ("Authorization", "Basic dXNlcjoxMjM0NTY=");

fn press(fixture: &Fixture, watcher: u32, body: &str, headers: &[(&str, &str)]) -> Response {
    fixture.call("POST", &format!("/:api/remote/input?w={watcher}"), headers, body.as_bytes())
}

/// Every press the app would take by `now`.
fn taken(state: &State, now: Instant) -> Vec<Press> {
    let mut presses = Vec::new();
    state.take_presses(now, &mut |press| {
        presses.push(press);
        true
    });
    presses
}

/// A fixture whose page `1` watches.
fn watched() -> Fixture {
    let fixture = Fixture::new();
    let ask = Ask { watcher: 1, since: 0, until: Instant::now() };
    assert!(matches!(fixture.state.watch(ask, &|| true), Watch::Nothing));
    fixture
}

#[test]
fn a_press_needs_the_page_header_and_a_watching_page() {
    let fixture = watched();
    let refused = press(&fixture, 1, "1 d A 0", &[]);
    assert!(refused.status == 403 && refused.text().contains("cross_site"), "{}", refused.text());
    let foreign = press(&fixture, 1, "1 d A 0", &[PAGE, ("Origin", "http://some.example")]);
    assert_eq!(foreign.status, 403);
    for asked in ["/:api/remote/input", "/:api/remote/input?w=0", "/:api/remote/input?w=x"] {
        assert_eq!(fixture.call("POST", asked, &[PAGE], b"1 d A 0").status, 400, "{asked}");
    }
    let stranger = press(&fixture, 2, "1 d A 0", &[PAGE]);
    assert!(stranger.status == 409 && stranger.text().contains("remote_not_watching"), "{}", stranger.text());
    assert_eq!(taken(&fixture.state, fixture.state.now()), []);
    assert_eq!(press(&fixture, 1, "1 d A 0\n2 u A 80\n", &[PAGE]).status, 204);
    assert_eq!(press(&fixture, 1, "1 d A 0\n2 u A 80\n", &[PAGE]).status, 204, "sent again");
    let after = fixture.state.now() + Duration::from_millis(80);
    assert_eq!(taken(&fixture.state, after), [Press::Down(PageKey::A), Press::Up(PageKey::A)], "once");
    assert_eq!(press(&fixture, 1, "3 d HOME 0", &[PAGE]).status, 400);
}

#[test]
fn a_batch_over_1_kib_or_64_lines_is_refused_whole() {
    let fixture = watched();
    let lines = |count: usize| -> String { (1..=count).map(|seq| seq.to_string() + " k 0\n").collect() };
    assert_eq!(press(&fixture, 1, &lines(MOST_PRESS_LINES), &[PAGE]).status, 204);
    let long = press(&fixture, 1, &lines(MOST_PRESS_LINES + 1), &[PAGE]);
    assert!(long.status == 413 && long.text().contains("too_large"), "{}", long.text());
    let padded = format!("1 k 0\n{}", "\n".repeat(MOST_PRESS_BYTES));
    assert_eq!(press(&fixture, 1, &padded, &[PAGE]).status, 413);
    assert_eq!(taken(&fixture.state, fixture.state.now()), []);
}

#[test]
fn a_console_only_moment_answers_409_with_its_reason() {
    let fixture = watched();
    fixture.state.show_console_only(ConsoleOnly::NandKeys);
    let refused = press(&fixture, 1, "1 d A 0", &[PAGE]);
    assert!(refused.status == 409 && refused.text().contains("console_only"), "{}", refused.text());
    assert!(refused.text().contains("\"detail\":\"nand_keys\""), "{}", refused.text());
    fixture.state.show_console_only(ConsoleOnly::None);
    assert_eq!(press(&fixture, 1, "2 d A 0", &[PAGE]).status, 204);
    assert_eq!(taken(&fixture.state, fixture.state.now()), [Press::Down(PageKey::A)]);
}

#[test]
fn pressing_is_guarded_like_watching() {
    // The page PIN shown is the one `RIGHT` carries.
    let settings = Settings { is_pin_enabled: true, ..Settings::default() };
    let fixture = Fixture::configured(&settings, HostSystem::default(), None);
    let ask = Ask { watcher: 1, since: 0, until: Instant::now() };
    assert!(matches!(fixture.state.watch(ask, &|| true), Watch::Nothing));
    assert_eq!(press(&fixture, 1, "1 d A 0", &[PAGE]).status, 401);
    assert_eq!(press(&fixture, 1, "1 d A 0", &[PAGE, RIGHT]).status, 204);
}
