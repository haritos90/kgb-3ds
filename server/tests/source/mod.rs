//! The workspace's source files, for the rule tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Folders never walked: git's, the build's and scratch.
const SKIPPED: [&str; 3] = [".git", "target", "local"];

/// Third-party source, kept as published: style rules skip it.
pub const THIRD_PARTY: &str = "vendor/";

/// Where a file's unit tests begin.
const TEST_MODULES: [&str; 4] =
    ["\nmod tests {", "\npub(crate) mod tests {", "\npub(super) mod tests {", "\npub mod tests {"];

pub struct Source {
    /// Path from the workspace root, with forward slashes.
    pub path: String,
    pub text: String,
}

impl Source {
    pub fn crate_name(&self) -> &str {
        self.path.split('/').next().unwrap_or_default()
    }

    pub fn is_test(&self) -> bool {
        let named = ["build.rs", "/tests.rs"].iter().any(|end| self.path.ends_with(end));
        named || ["/tests/", "/examples/"].iter().any(|part| self.path.contains(part))
    }

    /// The text before the unit tests.
    pub fn shipped(&self) -> &str {
        let starts = TEST_MODULES.iter().filter_map(|module| self.text.find(module));
        &self.text[..starts.min().unwrap_or(self.text.len())]
    }
}

/// The text up to the parenthesis that closes a call.
pub fn arguments(rest: &str) -> &str {
    let (mut depth, mut is_quoted, mut before) = (0usize, false, ' ');
    for (at, character) in rest.char_indices() {
        match character {
            '"' if before != '\\' => is_quoted = !is_quoted,
            '(' if !is_quoted => depth += 1,
            ')' if !is_quoted && depth == 0 => return &rest[..at],
            ')' if !is_quoted => depth -= 1,
            _ => {}
        }
        before = character;
    }
    rest
}

/// What follows the first comma.
pub fn second(arguments: &str) -> &str {
    arguments.split_once(',').map_or("", |(_, rest)| rest.trim_start())
}

/// Each call of `name` in `text`, with its arguments.
pub fn calls<'a>(text: &'a str, name: &str) -> impl Iterator<Item = &'a str> {
    text.match_indices(name).map(move |(at, _)| arguments(&text[at + name.len()..]))
}

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn collect(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

pub fn sources() -> Vec<Source> {
    let root = root();
    let mut found = Vec::new();
    ["app", "lang", "server", "ui"].iter().for_each(|name| collect(&root.join(name), &mut found));
    found.sort();
    // This test names what it bans.
    found.retain(|path| !path.ends_with("tests/conventions.rs"));
    let read = |path: &PathBuf| Source {
        path: path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"),
        text: fs::read_to_string(path).unwrap(),
    };
    found.iter().map(read).collect()
}

fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
        let path = entry.path();
        if SKIPPED.contains(&entry.file_name().to_string_lossy().as_ref()) {
            continue;
        }
        if path.is_dir() {
            walk(root, &path, found);
        } else {
            found.push(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Tracked files from the root; without git, every file.
pub fn tracked() -> Vec<String> {
    let root = root();
    let listed = Command::new("git").arg("-C").arg(&root).args(["ls-files", "-z"]).output();
    match listed {
        Ok(out) if out.status.success() => {
            String::from_utf8_lossy(&out.stdout).split('\0').filter(|name| !name.is_empty()).map(String::from).collect()
        }
        _ => {
            let mut found = Vec::new();
            walk(&root, &root, &mut found);
            found
        }
    }
}
