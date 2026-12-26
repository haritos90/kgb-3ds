//! The fields of the programs' structs that hold a socket.

use std::collections::HashSet;

use super::SOCKETS;
use crate::reach::Files;
use crate::scan::{name_before, words};

/// A field of a struct.
struct Field<'a> {
    path: &'a str,
    holder: &'a str,
    name: &'a str,
    kind: &'a str,
}

/// How far apart two modules are; none is unrelated.
fn distance(first: &str, second: &str) -> Option<u8> {
    let module = |path: &str| path.trim_end_matches(".rs").trim_end_matches("/mod").to_string();
    let folder = |path: &str| path.rsplit_once('/').map(|(folder, _)| folder.to_string());
    let (first, second) = (module(first), module(second));
    let is_in = |inner: &str, outer: &str| inner.strip_prefix(outer).is_some_and(|rest| rest.starts_with('/'));
    if first == second {
        Some(0)
    } else if is_in(&first, &second) || is_in(&second, &first) {
        Some(1)
    } else {
        (folder(&first) == folder(&second)).then_some(2)
    }
}

/// The items nearest to `path`, by the path each has.
fn nearest<T>(items: Vec<(&str, T)>, path: &str) -> Vec<T> {
    let far: Vec<_> = items.into_iter().filter_map(|(at, item)| Some((distance(at, path)?, item))).collect();
    let least = far.iter().map(|(far, _)| *far).min();
    far.into_iter().filter(|(far, _)| Some(*far) == least).map(|(_, item)| item).collect()
}

/// Every struct's fields, and the structs that hold a socket.
pub struct Fields<'a> {
    /// Each struct, by path and name.
    structs: Vec<(&'a str, &'a str)>,
    all: Vec<Field<'a>>,
    holders: HashSet<(&'a str, &'a str)>,
}

impl<'a> Fields<'a> {
    pub fn new(files: &'a Files) -> Fields<'a> {
        let mut found = Fields { structs: Vec::new(), all: Vec::new(), holders: HashSet::new() };
        files.iter().for_each(|(path, code)| found.read(path, code));
        loop {
            let holds = |field: &&Field<'_>| found.holds_socket(field);
            let holders: HashSet<_> = found.all.iter().filter(holds).map(|field| (field.path, field.holder)).collect();
            if holders.len() == found.holders.len() {
                return found;
            }
            found.holders = holders;
        }
    }

    /// Adds the structs of the file at `path`.
    fn read(&mut self, path: &'a str, code: &'a str) {
        for (at, word) in code.match_indices("struct ") {
            let mut lines = code[at + word.len()..].lines();
            let Some(head) = lines.next() else { continue };
            let holder = words(head).next().unwrap_or_default();
            self.structs.push((path, holder));
            let field = |line: &'a str| {
                let (before, kind) = line.split_once(": ")?;
                Some(Field { path, holder, name: name_before(before, before.len()), kind })
            };
            let is_open = head.ends_with('{');
            self.all.extend(lines.take_while(|line| is_open && line.trim() != "}").filter_map(field));
        }
    }

    /// Whether `field` owns a socket, itself or further in.
    fn holds_socket(&self, field: &Field<'_>) -> bool {
        let holds = |kind: &str| {
            let named = self.structs.iter().filter(|(_, name)| *name == kind).map(|one| (one.0, one)).collect();
            SOCKETS.contains(&kind) || nearest(named, field.path).into_iter().any(|one| self.holders.contains(one))
        };
        !field.kind.starts_with(['&', '*']) && !field.kind.contains("Weak<") && words(field.kind).any(holds)
    }

    /// The fields that `name` may mean in code at `path`.
    fn named(&self, path: &str, name: &str) -> Vec<&Field<'a>> {
        let named = self.all.iter().filter(|field| field.name == name).map(|field| (field.path, field)).collect();
        nearest(named, path)
    }

    /// Whether `name` in code at `path` is such a field.
    pub fn is_socket(&self, path: &str, name: &str) -> bool {
        self.named(path, name).into_iter().any(|field| self.holds_socket(field))
    }

    /// Whether `name` in code at `path` may hold a `kind`.
    pub fn may_hold(&self, path: &str, name: &str, kind: &str) -> bool {
        let is_it = |field: &Field<'a>| field.kind == format!("Option<{kind}>,");
        let near = self.named(path, name);
        // Another module's field is reached through its holder.
        let far = self.all.iter().filter(|field| near.is_empty() && field.name == name);
        near.iter().copied().chain(far).any(is_it)
    }
}
