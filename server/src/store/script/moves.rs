//! What a script moves before it deletes or covers it.

use std::iter::once;

use super::{Plan, Step, folded};
use crate::paths;

/// The most names one path is followed back to.
const MOST_NAMES: usize = 64;

/// What `name` may have been called before `step`.
fn earlier(step: &Step, name: &str) -> Vec<String> {
    let Step::Move { from, to } = step else { return vec![name.into()] };
    match paths::remap_prefix(name, to, from) {
        Some(earlier) => vec![earlier],
        // It went into the folder `name`.
        None if paths::is_inside(name, to) => vec![name.into(), from.clone()],
        None => vec![name.into()],
    }
}

/// Adds those of `names` that `found` lacks.
fn join(found: &mut Vec<String>, names: impl IntoIterator<Item = String>) {
    for name in names {
        if !found.iter().any(|own| paths::is_same(own, &name)) {
            found.push(name);
        }
    }
}

impl Plan {
    /// The card's names for what step `at` finds at `path`.
    fn before(&self, at: usize, path: &str) -> Vec<String> {
        // Its names before each step, on every way to `at`.
        let mut names: Vec<Vec<String>> = vec![Vec::new(); at + 1];
        names[at].push(path.into());
        for step in (0..at).rev() {
            let mut found = Vec::new();
            for next in self.follows(step).into_iter().filter(|next| *next <= at) {
                join(&mut found, names[next].iter().flat_map(|name| earlier(&self.steps[step], name)));
            }
            if found.len() > MOST_NAMES {
                // Too many to follow: whatever it moves may go.
                let moved = |step: &Step| if let Step::Move { from, .. } = step { Some(from.clone()) } else { None };
                return self.steps.iter().filter_map(moved).collect();
            }
            names[step] = found;
        }
        names.swap_remove(0)
    }

    /// What it deletes, moved or not, by the card's names.
    #[optimize(size)]
    pub fn gone(&self, is_folder: impl Fn(&str) -> bool) -> Vec<String> {
        let (scratches, mut gone) = (self.scratches(), Vec::new());
        // Only a step for folders deletes one.
        let is_file = |name: &String| !is_folder(name);
        for (at, step) in self.steps.iter().enumerate() {
            match step {
                Step::RemoveFolder { path } => join(&mut gone, once(path.clone()).chain(self.before(at, path))),
                Step::Delete { path } if !scratches.contains(&folded(path)) => {
                    join(&mut gone, once(path.clone()).chain(self.before(at, path)).filter(is_file));
                }
                // What stood at `to` itself reads as replaced.
                Step::Download { to, .. } | Step::Release { to, .. } | Step::Move { to, .. } => {
                    let names = self.before(at, to).into_iter().filter(|name| !paths::is_same(name, to));
                    join(&mut gone, names.filter(is_file));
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
