//! Closures that code hands to the functions it calls.

use std::collections::HashSet;

use super::Reach;
use crate::scan::{Function, calls_at, words};

/// A function's place in `Reach`, and its parameter's name.
type Parameter<'a> = (usize, &'a str);

/// What stands between the commas of the bracket at `open`.
fn listed(code: &str, open: usize) -> Vec<&str> {
    let (mut found, mut from, mut depth, mut is_in_bars) = (Vec::new(), open + 1, 0usize, false);
    for (at, letter) in code.char_indices().skip_while(|(at, _)| *at <= open) {
        match letter {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => {
                found.push(code[from..at].trim());
                break;
            }
            ')' | ']' | '}' => depth -= 1,
            // A closure's own parameters have commas too.
            '|' if depth == 0 && (is_in_bars || is_closure(&code[from..=at])) => is_in_bars = !is_in_bars,
            ',' if depth == 0 && !is_in_bars => {
                found.push(code[from..at].trim());
                from = at + 1;
            }
            _ => {}
        }
    }
    found
}

fn is_closure(argument: &str) -> bool {
    let bare = argument.trim_start().trim_start_matches('&').trim_start_matches("mut ").trim_start_matches("move ");
    bare.starts_with('|')
}

/// The parameters but `self`; none for a plain value.
fn parameters<'a>(function: &Function<'a>) -> Vec<Option<&'a str>> {
    let head = function.head;
    // Types in angle brackets may have round ones.
    let mut depth = 0usize;
    let open = head.char_indices().find(|(at, letter)| {
        match letter {
            '<' => depth += 1,
            '>' if !head[..*at].ends_with('-') => depth -= 1,
            _ => {}
        }
        *letter == '(' && depth == 0
    });
    // `Fn` stands in the type, or in what bounds it.
    let is_run = |kind: &str| words(kind).any(|word| word.starts_with("Fn") || head.contains(&format!("{word}: Fn")));
    let named = |parameter: &&'a str| {
        let (name, kind) = parameter.split_once(": ")?;
        let name = name.trim_start_matches("mut ");
        // A type's own commas leave halves without a name.
        (name != "self" && words(name).eq([name])).then(|| is_run(kind).then_some(name))
    };
    open.map_or_else(Vec::new, |(open, _)| listed(head, open)).iter().filter_map(named).collect()
}

/// Whether `code` calls the closure `name`.
fn runs(code: &str, name: &str) -> bool {
    code.match_indices(&format!("{name}("))
        .any(|(at, _)| !code[..at].ends_with(|before: char| before.is_alphanumeric() || "_.:".contains(before)))
}

/// Whether `argument` is the variable `name`, lent or given.
fn is_named(argument: &str, name: &str) -> bool {
    argument.trim_start_matches('&').trim_start_matches("mut ") == name
}

impl<'a> Reach<'a> {
    /// The closures that `code` gives on, by who gets each.
    fn given<'c>(&self, path: &str, kind: &str, code: &'c str) -> Vec<(Parameter<'a>, &'c str)> {
        let mut given = Vec::new();
        for (open, call) in calls_at(code) {
            // A name that several functions share tells no parameter.
            let [to] = self.meant(path, kind, call)[..] else { continue };
            let taken = parameters(&self.functions[to].1).into_iter().zip(listed(code, open));
            given.extend(taken.filter_map(|(name, argument)| Some(((to, name?), argument))));
        }
        given
    }

    /// Whether `argument` is a call that returns a closure.
    fn makes_closure(&self, path: &str, kind: &str, argument: &str) -> bool {
        let returns =
            |at: usize| ["-> impl Fn", "-> Box<dyn Fn"].iter().any(|gives| self.functions[at].1.head.contains(gives));
        calls_at(argument).any(|(_, call)| self.meant(path, kind, call).into_iter().any(returns))
    }

    /// The parameters that some caller fills with a slow closure.
    pub fn handed(&self, is_slow: impl Fn(&str, &str, &str) -> bool) -> HashSet<Parameter<'a>> {
        let mut slow: HashSet<Parameter<'a>> = HashSet::new();
        loop {
            let before = slow.len();
            for (at, (path, function)) in self.functions.iter().enumerate() {
                let own: Vec<_> = slow.iter().filter(|(of, _)| *of == at).map(|(_, name)| *name).collect();
                for (parameter, argument) in self.given(path, function.kind, function.body) {
                    let runs_slow = (is_closure(argument) || self.makes_closure(path, function.kind, argument))
                        && (is_slow(path, function.kind, argument) || own.iter().any(|name| runs(argument, name)));
                    if runs_slow || own.iter().any(|name| is_named(argument, name)) {
                        slow.insert(parameter);
                    }
                }
            }
            if slow.len() == before {
                return slow;
            }
        }
    }

    /// Of these `slow` closures, those that `part` of `function` runs.
    pub fn runs_handed(
        &self,
        slow: &HashSet<Parameter<'a>>,
        path: &str,
        function: &Function<'_>,
        part: &str,
    ) -> Vec<&'a str> {
        let is_it = |at: usize| {
            let (file, own) = &self.functions[at];
            (*file, own.kind, own.name) == (path, function.kind, function.name)
        };
        let given = self.given(path, function.kind, part);
        let is_given_on =
            |name: &str| given.iter().any(|(parameter, argument)| slow.contains(parameter) && is_named(argument, name));
        let own = slow.iter().filter(|(at, _)| is_it(*at)).map(|(_, name)| *name);
        own.filter(|name| runs(part, name) || is_given_on(name)).collect()
    }
}
