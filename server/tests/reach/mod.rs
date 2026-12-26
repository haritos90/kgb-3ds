//! What code runs through the functions it calls, by name.

mod handed;

use std::collections::{HashMap, HashSet};

use crate::scan::{Function, Whose, calls, functions, locked_parts};

/// The locks' own calls, which every caller makes.
const LOCKS: &str = "server/src/lock.rs";

/// Methods that the standard library has too.
#[rustfmt::skip]
const COMMON: &[&str] = &[
    "all", "and_then", "any", "as_ref", "as_str", "clear", "clone", "collect", "contains", "drain", "extend", "filter",
    "find", "first", "flush", "fmt", "get", "insert", "inspect", "into", "is_empty", "is_finished", "iter", "join",
    "last", "len", "lock", "map", "max", "min", "next", "parse", "peek", "poll", "pop", "position", "push", "read",
    "remove", "replace", "retain", "send", "set", "sort", "split", "start", "starts_with", "swap", "take", "then",
    "trim", "update", "wait", "write", "zip",
];

/// Stripped code by path.
pub type Files = Vec<(String, String)>;

/// The functions of `Files`, and which of them call which.
pub struct Reach<'a> {
    functions: Vec<(&'a str, Function<'a>)>,
    named: HashMap<&'a str, Vec<usize>>,
}

/// A lock's name; an unnamed field's goes with its file.
pub fn lock_name(path: &str, name: &str) -> String {
    if name == "0" { format!("{path}: 0") } else { name.into() }
}

/// Whether the file at `path` belongs to module `name`.
fn is_module(path: &str, name: &str) -> bool {
    path.trim_end_matches(".rs").split('/').any(|part| part == name)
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
pub fn nearest<T>(items: Vec<(&str, T)>, path: &str) -> Vec<T> {
    let far: Vec<_> = items.into_iter().filter_map(|(at, item)| Some((distance(at, path)?, item))).collect();
    let least = far.iter().map(|(far, _)| *far).min();
    far.into_iter().filter(|(far, _)| Some(*far) == least).map(|(_, item)| item).collect()
}

impl<'a> Reach<'a> {
    /// Of code without what it starts on other threads.
    pub fn new(files: &'a Files) -> Reach<'a> {
        let code = files.iter().filter(|(path, _)| path != LOCKS);
        let found = code.flat_map(|(path, code)| functions(code).into_iter().map(move |one| (&**path, one)));
        let functions: Vec<_> = found.collect();
        let mut named: HashMap<_, Vec<_>> = HashMap::new();
        functions.iter().enumerate().for_each(|(at, (_, function))| named.entry(function.name).or_default().push(at));
        Reach { functions, named }
    }

    /// What a call in `kind`'s code at `path` may run.
    fn meant(&self, path: &str, kind: &str, (whose, name): (Whose<'_>, &str)) -> Vec<usize> {
        let Some(all) = self.named.get(name) else { return Vec::new() };
        let those = |is_meant: &dyn Fn(&str, &str) -> bool| -> Vec<usize> {
            let is_meant = |at: &usize| is_meant(self.functions[*at].0, self.functions[*at].1.kind);
            all.iter().copied().filter(is_meant).collect()
        };
        let or_all = |some: Vec<usize>| if some.is_empty() { all.clone() } else { some };
        match whose {
            Whose::Own => or_all(those(&|file, of| of == kind && !of.is_empty() || of.is_empty() && file == path)),
            Whose::Value if COMMON.contains(&name) => Vec::new(),
            Whose::Value => those(&|_, of| !of.is_empty()),
            Whose::Named(other) if other.starts_with(char::is_uppercase) => those(&|_, of| of == other),
            Whose::Named(module) => those(&|file, of| of.is_empty() && is_module(file, module)),
            Whose::Nobody => {
                let is_seen = |at: &usize| {
                    let (file, function) = &self.functions[*at];
                    function.is_open || distance(file, path).is_some_and(|far| far < 2)
                };
                let free: Vec<_> = those(&|_, of| of.is_empty()).into_iter().filter(is_seen).collect();
                let near = nearest(free.iter().map(|at| (self.functions[*at].0, *at)).collect(), path);
                if near.is_empty() { free } else { near }
            }
        }
    }

    /// Every function that is `direct` or surely calls one such.
    pub fn leading(&self, direct: impl Fn(&str, &str) -> bool) -> Leading<'_, 'a> {
        let leads = self.functions.iter().map(|(path, function)| direct(path, function.body)).collect();
        let mut leading = Leading { reach: self, leads };
        loop {
            let is_new = |at: &usize| {
                let (path, function) = &self.functions[*at];
                !leading.leads[*at] && leading.calls_in(path, function.kind, function.body).next().is_some()
            };
            let more: Vec<_> = (0..self.functions.len()).filter(is_new).collect();
            if more.is_empty() {
                return leading;
            }
            more.into_iter().for_each(|at| leading.leads[at] = true);
        }
    }

    /// Locks `code` may take, by names `most` functions share.
    pub fn locks_of(&self, code: &'a Files, most: usize) -> HashMap<String, HashSet<&'a str>> {
        let (mut locks, mut seen) = (HashMap::<_, HashSet<_>>::new(), HashSet::new());
        let begun = code.iter().flat_map(|(path, code)| functions(code).into_iter().map(move |one| (&**path, one)));
        let mut waiting: Vec<(&str, Function<'a>)> = begun.collect();
        while let Some((path, function)) = waiting.pop() {
            for locked in locked_parts(function.body) {
                locks.entry(lock_name(path, locked.lock)).or_default().insert(function.name);
            }
            let meant = calls(function.body).map(|call| self.meant(path, function.kind, call));
            let fresh = meant.filter(|all| all.len() <= most).flatten().filter(|at| seen.insert(*at));
            waiting.extend(fresh.map(|at| self.functions[at]));
        }
        locks
    }
}

/// The functions that lead to something.
pub struct Leading<'r, 'a> {
    reach: &'r Reach<'a>,
    leads: Vec<bool>,
}

impl Leading<'_, '_> {
    /// Calls in `kind`'s `code` of functions that all lead there.
    pub fn calls_in<'c>(&'c self, path: &'c str, kind: &'c str, code: &'c str) -> impl Iterator<Item = &'c str> {
        let leads = move |call: &(Whose<'_>, &str)| {
            let meant = self.reach.meant(path, kind, *call);
            !meant.is_empty() && meant.iter().all(|at| self.leads[*at])
        };
        calls(code).filter(leads).map(|(_, name)| name)
    }
}
