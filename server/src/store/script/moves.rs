//! What a script moves before it deletes or covers it.

use super::{Effect, Plan, Step, folded};
use crate::paths;

/// The most names one path is followed back to.
const MOST_NAMES: usize = 64;

/// What `name` may have been called before `step`.
fn earlier(step: &Step, name: &str, is_whole: bool) -> Vec<String> {
    let Step::Move { from, to } = step else { return vec![name.into()] };
    match paths::remap_prefix(name, to, from) {
        Some(earlier) => vec![earlier],
        // It went into the folder `name`.
        None if is_whole && paths::is_inside(name, to) => vec![name.into(), from.clone()],
        // Moved away, so nothing of the card's is left there.
        None if paths::is_same(name, from) || paths::is_inside(from, name) => Vec::new(),
        None => vec![name.into()],
    }
}

/// Whether `names` has `path`, in any case.
fn has(names: &[impl AsRef<str>], path: &str) -> bool {
    names.iter().any(|name| paths::is_same(name.as_ref(), path))
}

/// Adds `name` when `found` lacks it.
fn push_unique<T: AsRef<str>>(found: &mut Vec<T>, name: T) {
    if !has(found, name.as_ref()) {
        found.push(name);
    }
}

impl Plan {
    /// Names of `path` before each step; none if too many.
    #[optimize(size)]
    fn names_to(&self, at: usize, path: &str, is_whole: bool) -> Option<Vec<Vec<String>>> {
        let mut names: Vec<Vec<String>> = vec![Vec::new(); at + 1];
        names[at].push(path.into());
        for step in (0..at).rev() {
            let mut found = Vec::new();
            for next in self.follows(step) {
                if next <= at {
                    for name in &names[next] {
                        for before in earlier(&self.steps[step], name, is_whole) {
                            push_unique(&mut found, before);
                        }
                    }
                }
            }
            if found.len() > MOST_NAMES {
                return None;
            }
            names[step] = found;
        }
        Some(names)
    }

    /// The card's names for what step `at` finds at `path`.
    fn before(&self, at: usize, path: &str, is_whole: bool) -> Vec<String> {
        let moved = |step: &Step| if let Step::Move { from, .. } = step { Some(from.clone()) } else { None };
        // Too many to follow: whatever it moves may go.
        let all = || self.steps.iter().filter_map(moved).collect();
        self.names_to(at, path, is_whole).map_or_else(all, |mut names| names.swap_remove(0))
    }

    /// Whether an archive may cover `path` before `at` moves it.
    fn is_filled(&self, at: usize, path: &str) -> bool {
        let names = self.names_to(at, path, false);
        self.steps[..at].iter().enumerate().any(|(step, own)| {
            let Step::Extract { to, .. } = own else { return false };
            let leads = || names.as_ref().is_none_or(|names| has(&names[step], path));
            to.may_fill(path) && leads() && has(&self.before(step, path, false), path)
        })
    }

    /// Where it may write over a file that lies there.
    #[optimize(size)]
    pub fn written(&self) -> Vec<&str> {
        let mut written = Vec::new();
        for effect in self.effects() {
            if let Effect::Covers(path) | Effect::Fills(path) | Effect::Moves { to: path, .. } = effect {
                push_unique(&mut written, path);
            }
        }
        for (at, step) in self.steps.iter().enumerate() {
            if let Step::Move { from, .. } = step
                && self.is_filled(at, from)
            {
                push_unique(&mut written, from.as_str());
            }
        }
        written
    }

    /// Whether a step from `at` on covers or deletes `path`.
    #[optimize(size)]
    pub fn may_take(&self, at: usize, path: &str) -> bool {
        let mut path = path.to_string();
        self.steps[at..].iter().any(|step| match step {
            Step::Download { to, .. } | Step::Release { to, .. } => paths::is_same(to, &path),
            Step::Extract { to, .. } => to.may_fill(&path),
            Step::Delete { path: gone } => paths::is_same(gone, &path),
            Step::RemoveFolder { path: gone } => paths::is_same(gone, &path) || paths::is_inside(gone, &path),
            Step::Move { from, to } => match paths::remap_prefix(&path, from, to) {
                // Later steps find it under its new name.
                Some(moved) => {
                    path = moved;
                    false
                }
                None => paths::is_same(to, &path),
            },
            Step::Install { .. } | Step::MakeFolder { .. } | Step::Ask { .. } | Step::Skip { .. } => false,
        })
    }

    /// What it deletes, moved or not, by the card's names.
    #[optimize(size)]
    pub fn gone(&self, is_folder: impl Fn(&str) -> bool) -> Vec<String> {
        let (scratches, mut gone) = (self.scratches(), Vec::new());
        for (at, step) in self.steps.iter().enumerate() {
            match step {
                Step::RemoveFolder { path } => {
                    push_unique(&mut gone, path.clone());
                    for name in self.before(at, path, true) {
                        push_unique(&mut gone, name);
                    }
                }
                Step::Delete { path } if !scratches.contains(&folded(path)) => {
                    // Only a step for folders deletes one.
                    if !is_folder(path) {
                        push_unique(&mut gone, path.clone());
                    }
                    for name in self.before(at, path, false) {
                        if !is_folder(&name) {
                            push_unique(&mut gone, name);
                        }
                    }
                }
                Step::Download { .. } | Step::Release { .. } | Step::Extract { .. } | Step::Move { .. } => {
                    let to = if let Step::Move { to, .. } = step { Some(to.as_str()) } else { step.makes() };
                    let Some(to) = to else { continue };
                    // What stood at `to` itself reads as replaced.
                    for name in self.before(at, to, false) {
                        if !paths::is_same(&name, to) && !is_folder(&name) {
                            push_unique(&mut gone, name);
                        }
                    }
                }
                _ => {}
            }
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::pattern::Pattern;
    use crate::store::place::Output;

    fn remove(path: &str) -> Step {
        Step::RemoveFolder { path: path.into() }
    }

    fn delete(path: &str) -> Step {
        Step::Delete { path: path.into() }
    }

    fn relocate(from: &str, to: &str) -> Step {
        Step::Move { from: from.into(), to: to.into() }
    }

    fn fetch(to: &str) -> Step {
        Step::Download { link: "https://example.com/a".into(), to: to.into() }
    }

    /// Unpacks into `to`, or onto it as one file.
    fn unpack(to: &str) -> Step {
        let (members, to) = (Pattern::parse("^a").unwrap(), Output::parse(to).unwrap());
        Step::Extract { archive: "/a.zip".into(), members, to }
    }

    fn ask(passes: usize) -> Step {
        Step::Ask { question: "Go on?".into(), passes, name: None }
    }

    fn gone(steps: Vec<Step>) -> Vec<String> {
        Plan { steps, ..Plan::default() }.gone(|path| path == "/saves")
    }

    #[test]
    fn what_a_move_took_goes_under_its_old_name() {
        let through = [relocate("/a", "/b"), relocate("/B", "/c"), delete("/c")];
        assert_eq!(gone(through.to_vec()), ["/c", "/a"]);
        assert_eq!(gone(vec![relocate("/saves", "/old"), delete("/OLD/a.sav")]), ["/OLD/a.sav", "/saves/a.sav"]);
        assert_eq!(gone(vec![relocate("/a", "/old/a"), remove("/old")]), ["/old", "/a"]);
        assert_eq!(gone(vec![relocate("/a", "/b"), fetch("/b")]), ["/a"], "written over after the move");
        assert_eq!(gone(vec![relocate("/a", "/b"), relocate("/c", "/b")]), ["/a"]);
        assert_eq!(gone(vec![relocate("/saves", "/old"), remove("/old")]), ["/old", "/saves"]);
        assert_eq!(gone(vec![relocate("/saves", "/old"), delete("/old")]), ["/old"], "no folder goes as a file");
        // Kept elsewhere, or the script's own.
        assert!(gone(vec![relocate("/a", "/b"), fetch("/a"), relocate("/b", "/c")]).is_empty());
        assert!(gone(vec![fetch("/a"), delete("/a")]).is_empty());
    }

    #[test]
    fn an_archive_onto_the_place_a_file_moved_to_takes_that_file() {
        assert_eq!(gone(vec![relocate("/a", "/t/b"), unpack("/t/b")]), ["/a"]);
        // What else an archive brings only the run knows.
        assert!(gone(vec![relocate("/a", "/t/b"), unpack("/t/")]).is_empty());
        assert!(gone(vec![relocate("/a", "/t/b"), unpack("/t")]).is_empty());
    }

    #[test]
    fn a_file_moved_after_an_archive_may_have_covered_it_is_written_over() {
        let written = |steps: Vec<Step>| {
            let plan = Plan { steps, ..Plan::default() };
            plan.written().into_iter().map(String::from).collect::<Vec<_>>()
        };
        assert_eq!(written(vec![unpack("/t/"), relocate("/T/b", "/c")]), ["/t", "/c", "/T/b"]);
        assert_eq!(written(vec![unpack("/t/b"), relocate("/t/b", "/c")]), ["/t/b", "/c"], "named once");
        assert_eq!(written(vec![relocate("/t/b", "/c"), unpack("/t")]), ["/c", "/t"], "moved before");
        assert_eq!(written(vec![unpack("/u/"), relocate("/t/b", "/c")]), ["/u", "/c"], "another folder");
        // The archive's own copy, after the card's went away.
        let again = vec![relocate("/t/b", "/old"), unpack("/t/"), relocate("/t/b", "/c")];
        assert_eq!(written(again), ["/old", "/t", "/c"]);
        // Yes unpacks, No moves.
        let either = vec![ask(2), unpack("/t/"), Step::Skip { steps: 1 }, relocate("/t/b", "/c")];
        assert_eq!(written(either), ["/t", "/c"]);
    }

    #[test]
    fn a_moved_file_is_taken_only_by_what_reaches_it() {
        let takes = |at: usize, steps: Vec<Step>| Plan { steps, ..Plan::default() }.may_take(at, "/t/b");
        assert!(!takes(0, vec![relocate("/t", "/u"), relocate("/a", "/t/b"), fetch("/t/b"), remove("/t")]));
        assert!(takes(0, vec![unpack("/T/"), relocate("/t", "/u")]), "covered first");
        assert!(!takes(1, vec![unpack("/t/"), relocate("/t", "/u")]), "a step that is over");
        for last in [delete("/u/b"), remove("/u"), fetch("/u/b"), unpack("/u/"), relocate("/a", "/u/b")] {
            assert!(takes(0, vec![relocate("/t", "/u"), last]), "under its new name");
        }
    }

    #[test]
    fn only_moves_on_the_way_to_a_deletion_count() {
        // Yes moves, No deletes; then each may.
        let either = vec![ask(2), relocate("/a", "/b"), Step::Skip { steps: 1 }, delete("/b")];
        assert_eq!(gone(either), ["/b"]);
        let both = vec![relocate("/a", "/b"), ask(1), relocate("/c", "/b"), delete("/b")];
        assert_eq!(gone(both), ["/a", "/b", "/c"]);
    }

    #[test]
    fn moves_too_tangled_to_follow_all_count() {
        // Each No doubles the names a path may have had.
        let step = |at: usize| [ask(1), relocate(&format!("/a/{at}"), "/a")];
        let steps = (0..31).flat_map(step).chain([delete("/a/x")]).collect();
        let gone = gone(steps);
        assert!((0..31).all(|at| gone.contains(&format!("/a/{at}"))), "{gone:?}");
        assert!(gone.len() < 200, "{}", gone.len());
    }
}
