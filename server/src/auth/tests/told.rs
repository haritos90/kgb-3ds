//! Refusal lines: a few a window, whoever sends them.

use super::*;
use crate::message::Level;

/// The log's lines holding `text`.
fn lines(runtime: &Runtime, text: &str) -> usize {
    let has = |line: &&crate::state::Line| line.text(Language::DEFAULT.locale()).contains(text);
    runtime.state.with_log_since(0, |fresh| fresh.lines.filter(has).count())
}

#[test]
fn refusals_of_every_kind_leave_a_guessing_run_in_the_log() {
    // Verbose: links not accepted are written too.
    let settings =
        Settings { retired_pin: Pin::parse("112233"), system_log: Some(Level::Verbose), ..Settings::default() };
    let runtime = runtime(&settings, "told-flood");
    show(&runtime, 0, 111_111);
    show(&runtime, 2, 100_000);
    for guess in ["987650", "987651", "987652"] {
        assert_eq!(status(&runtime, [192, 168, 1, 7], &typed(guess)), 401);
    }
    let ticket = |n: u32| format!("GET /?ticket={n:032x} HTTP/1.1\r\nHost: 192.168.1.20\r\nAccept: text/html\r\n\r\n");
    let foreign = [
        "GET /:api/types HTTP/1.1\r\nHost: some.example\r\n\r\n",
        "GET /:api/types HTTP/1.1\r\nHost: 192.168.1.20\r\nOrigin: http://some.example\r\n\r\n",
    ];
    let peer = [192, 168, 1, 77];
    for n in 0..100 {
        assert_eq!(status(&runtime, peer, &basic(["112233", "111111"][n % 2])), 401);
        assert_eq!(status(&runtime, peer, &ticket(u32::try_from(n).unwrap_or_default())), 401);
        assert_eq!(status(&runtime, peer, foreign[n % 2]), [421, 403][n % 2]);
    }
    let unwritten = Language::DEFAULT.text(Label::LogAuthUnwritten);
    assert_eq!(
        [lines(&runtime, "PIN expired"), lines(&runtime, "link not accepted"), lines(&runtime, "ANSWER")],
        [1; 3]
    );
    (150..160).for_each(|n| assert_eq!(status(&runtime, [192, 168, 1, n], foreign[0]), 421));
    // Eight lines a window, of every kind together.
    assert_eq!((lines(&runtime, "ANSWER"), lines(&runtime, unwritten)), (6, 1));
    assert_eq!(lines(&runtime, "wrong PIN"), 3, "the guessing run's lines");
}

#[test]
fn a_request_let_in_and_a_counted_guess_are_written_past_the_budget() {
    let runtime = runtime(&Settings::default(), "told-past");
    show(&runtime, 0, 100_000);
    let foreign = "GET /:api/types HTTP/1.1\r\nHost: some.example\r\n\r\n";
    (150..159).for_each(|n| assert_eq!(status(&runtime, [192, 168, 1, n], foreign), 421));
    let unwritten = Language::DEFAULT.text(Label::LogAuthUnwritten);
    assert_eq!((lines(&runtime, "ANSWER"), lines(&runtime, unwritten)), (8, 1));
    // Let in by its PIN, its failure is written.
    let missing = basic("100000").replacen("GET /:api/types", "DELETE /nothing.txt", 1);
    assert_eq!(status(&runtime, [192, 168, 1, 41], &missing), 404);
    for n in 0..6 {
        assert_eq!(status(&runtime, [192, 168, 1, 42], &typed(&format!("98765{n}"))), 401);
    }
    for n in 0..5 {
        assert_eq!(status(&runtime, [192, 168, 1, 43], &typed(&format!("98766{n}"))), 401);
    }
    assert_eq!((lines(&runtime, "ANSWER DELETE"), lines(&runtime, ": wrong PIN")), (1, 11));
    assert_eq!((lines(&runtime, "AUTH 192.168.1.42: locked"), lines(&runtime, "AUTH new sign-ins: slowed")), (1, 1));
}
