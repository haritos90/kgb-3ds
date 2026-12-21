//! Comments: short, alone on their lines, naming no task.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

#[expect(dead_code, reason = "the comment rules read only comments")]
mod lexer;
#[expect(dead_code, reason = "the rule tests use the rest")]
mod source;

use std::fs;
use std::path::Path;

use lexer::lexed;
use source::{Source, THIRD_PARTY, root, sources, tracked};

const MAX_COMMENT_WORDS: usize = 10;

/// This test names the words it bans.
const THIS: &str = "server/tests/comments.rs";
/// Words of a task note, matched whole, in any case.
const TASK_WORDS: [&str; 9] =
    ["todo", "fixme", "xxx", "hack", "workaround", "for now", "rename pass", "decided", "to remove"];
/// Starts of such words, as in `temporary` and `temporarily`.
const TASK_STEMS: [&str; 1] = ["temporar"];
/// An issue number follows it.
const ISSUE_MARK: char = '#';
/// Opening a comment, it waits on work; elsewhere, a state.
const WAITING: &str = "pending";
/// After `pending`, the console's name for unfinished installs.
const PENDING_TITLES: &str = "title";
/// Files whose comments open with `#`, by extension or name.
const HASH_COMMENTED: [&str; 6] = ["toml", "yml", "py", "sh", "Makefile", "pre-push"];
/// Files whose comments open with `//`, `/*` or `<!--`.
const SLASH_COMMENTED: [&str; 4] = ["rs", "js", "css", "html"];
const COMMENT_MARKS: [&str; 3] = ["//", "/*", "<!--"];

/// Words in each run of comment lines, by first line.
fn comment_lengths(text: &str) -> Vec<(usize, usize)> {
    let words = |line: &str| line.trim_start().trim_start_matches(['/', '!']).split_whitespace().count();
    let mut lengths = Vec::new();
    let (mut running, mut first) = (0, 0);
    for (at, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("//") {
            first = if running == 0 { at + 1 } else { first };
            running += words(line);
        } else if running > 0 {
            lengths.push((first, running));
            running = 0;
        }
    }
    lengths.extend((running > 0).then_some((first, running)));
    lengths
}

/// How a file comments: its extension, else its name.
fn kind(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    Path::new(name).extension().and_then(|extension| extension.to_str()).unwrap_or(name)
}

/// The text of the comment `line` holds, if any.
fn comment_text<'a>(kind: &str, line: &'a str) -> Option<&'a str> {
    let line = line.trim_start();
    if HASH_COMMENTED.contains(&kind) {
        return line.strip_prefix('#').filter(|text| !text.starts_with('!'));
    }
    let slashed =
        SLASH_COMMENTED.contains(&kind).then(|| COMMENT_MARKS.iter().find_map(|mark| line.strip_prefix(mark)));
    slashed.flatten()
}

fn is_letter(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// Whether a word starts at `at`.
fn starts_word(text: &str, at: usize) -> bool {
    !text[..at].ends_with(is_letter)
}

/// Whether a word starts at `at` and ends `length` later.
fn is_whole(text: &str, at: usize, length: usize) -> bool {
    starts_word(text, at) && !text[at + length..].starts_with(is_letter)
}

/// The task a comment names, if any.
fn task(comment: &str) -> Option<String> {
    let lower = comment.to_lowercase();
    let found = |word: &&str| lower.match_indices(*word).any(|(at, _)| is_whole(&lower, at, word.len()));
    let begun = |stem: &&str| lower.match_indices(*stem).any(|(at, _)| starts_word(&lower, at));
    let numbered = |(at, _): (usize, char)| lower[at + 1..].starts_with(|character: char| character.is_ascii_digit());
    let words: Vec<&str> = lower.trim_start_matches(['/', '!', '*', ' ']).split_whitespace().collect();
    let is_titles = words.get(1).is_some_and(|next| next.starts_with(PENDING_TITLES));
    let named = TASK_WORDS.into_iter().find(found).or_else(|| TASK_STEMS.into_iter().find(begun));
    let marks = || lower.char_indices().filter(|(_, character)| *character == ISSUE_MARK);
    let issue = || marks().any(numbered).then(|| format!("{ISSUE_MARK}<number>"));
    let waits = || (words.first() == Some(&WAITING) && !is_titles).then(|| WAITING.to_string());
    named.map(str::to_string).or_else(issue).or_else(waits)
}

#[test]
fn comments_stay_short() {
    let long = |source: &Source| -> Vec<String> {
        let over = comment_lengths(&source.text).into_iter().filter(|(_, words)| *words > MAX_COMMENT_WORDS);
        over.map(|(line, words)| format!("{}:{line}: {words} words", source.path)).collect()
    };
    let faults: Vec<String> = sources().iter().flat_map(long).collect();
    assert!(faults.is_empty(), "comments over {MAX_COMMENT_WORDS} words: {faults:#?}");
}

#[test]
fn the_lexer_tells_comments_from_strings_and_characters() {
    let text = "let a = \"// no\"; // beside\n  // alone\nlet b = ('\\'', '\"', r#\"\"//\"#); // beside";
    let comments = lexed(text).comments;
    let found: Vec<(usize, &str, bool)> =
        comments.iter().map(|comment| (comment.line, comment.text.trim(), comment.is_alone)).collect();
    assert_eq!(found, [(1, "beside", false), (2, "alone", true), (3, "beside", false)]);
}

#[test]
fn comments_stand_alone() {
    let beside = |source: &Source| -> Vec<String> {
        let comments = lexed(&source.text).comments.into_iter().filter(|comment| !comment.is_alone);
        comments.map(|comment| format!("{}:{}: //{}", source.path, comment.line, comment.text)).collect()
    };
    let faults: Vec<String> = sources().iter().flat_map(beside).collect();
    assert!(faults.is_empty(), "comments beside code; give each a line of its own: {faults:#?}");
}

#[test]
fn each_task_word_is_caught_and_states_pass() {
    let named = [
        ("rs", "// TODO: x"),
        ("toml", "# Pending the next pass."),
        ("css", "/* For now, the old way */"),
        ("py", "# Temporarily off"),
        ("js", "// see #12"),
        ("html", "<!-- a workaround -->"),
    ];
    for (kind, line) in named {
        assert!(comment_text(kind, line).and_then(task).is_some(), "{line}");
    }
    let plain = ["// Removes every pending title", "/// A field: pending, absent or `value`.", "// The hacker theme"];
    for line in plain {
        assert_eq!(comment_text("rs", line).and_then(task), None, "{line}");
    }
    assert_eq!(comment_text("sh", "#!/bin/sh"), None);
}

#[test]
fn comments_name_no_tasks() {
    let root = root();
    let tasks = |path: &String| -> Vec<String> {
        let kind = kind(path);
        let Ok(text) = fs::read_to_string(root.join(path)) else { return Vec::new() };
        let lines = text.lines().enumerate().filter_map(|(at, line)| Some((at, task(comment_text(kind, line)?)?)));
        lines.map(|(at, word)| format!("{path}:{}: {word}", at + 1)).collect()
    };
    let is_ours = |path: &&String| path.as_str() != THIS && !path.starts_with(THIRD_PARTY);
    let faults: Vec<String> = tracked().iter().filter(is_ours).flat_map(tasks).collect();
    assert!(faults.is_empty(), "comments naming a task; say what the code does: {faults:#?}");
}
