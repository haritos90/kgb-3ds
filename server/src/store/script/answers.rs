//! A script's own questions, answered before it runs.

use super::{Plan, Step};

/// A question of the store's, in its own words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Question<'a> {
    pub text: &'a str,
    /// What the store calls the answer.
    pub name: Option<&'a str>,
}

impl Plan {
    /// Tells `runs` each step that `answers` lead to; returns the first question without one.
    fn walk<'a>(&'a self, answers: &[bool], mut runs: impl FnMut(&'a Step)) -> Option<Question<'a>> {
        let (mut at, mut answers) = (0, answers.iter());
        while let Some(step) = self.steps.get(at) {
            let passed = match step {
                Step::Ask { question, passes, name } => match (answers.next(), *passes) {
                    (None, _) => return Some(Question { text: question, name: name.as_deref() }),
                    (Some(true), _) => 0,
                    (Some(false), 0) => return None,
                    (Some(false), passes) => passes,
                },
                Step::Skip { steps } => *steps,
                step => {
                    runs(step);
                    0
                }
            };
            at = at.saturating_add(passed).saturating_add(1);
        }
        None
    }

    /// What it asks after `answers`; none once nothing is open.
    pub fn question(&self, answers: &[bool]) -> Option<Question<'_>> {
        self.walk(answers, |_| ())
    }

    /// The steps that run after `answers`, none of them a question.
    #[optimize(size)]
    pub fn answered(&self, answers: &[bool]) -> Plan {
        let mut steps = Vec::new();
        self.walk(answers, |step| steps.push(step.clone()));
        Plan { steps, folders: self.folders.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(question: &str, passes: usize) -> Step {
        Step::Ask { question: question.into(), passes, name: Some(question.to_lowercase()) }
    }

    fn delete(path: &str) -> Step {
        Step::Delete { path: path.into() }
    }

    fn plan(steps: Vec<Step>) -> Plan {
        Plan { steps, folders: ["/lamp.cia".to_string()].into() }
    }

    #[test]
    fn answers_lead_to_the_next_question_and_to_the_steps_that_run() {
        // Yes to the first passes over the second kind of extra.
        let steps = vec![
            delete("/a"),
            ask("Full?", 2),
            delete("/full"),
            Step::Skip { steps: 1 },
            delete("/small"),
            ask("Themes?", 1),
            delete("/themes"),
            delete("/z"),
        ];
        let plan = plan(steps);
        let texts = |answers: &[bool]| plan.question(answers).map(|own| (own.text, own.name));
        assert_eq!(texts(&[]), Some(("Full?", Some("full?"))));
        assert_eq!(texts(&[true]), Some(("Themes?", Some("themes?"))));
        assert_eq!(texts(&[true, false]), None);
        let runs = |answers: &[bool]| {
            let Plan { steps, folders } = plan.answered(answers);
            assert_eq!(folders, plan.folders);
            steps
        };
        let deleted = |paths: &[&str]| paths.iter().map(|path| delete(path)).collect::<Vec<_>>();
        assert_eq!(runs(&[true, true]), deleted(&["/a", "/full", "/themes", "/z"]));
        assert_eq!(runs(&[false, false]), deleted(&["/a", "/small", "/z"]));
    }

    #[test]
    fn a_no_that_ends_the_script_leaves_what_came_before() {
        let plan = plan(vec![ask("Ready?", 0), delete("/a"), ask("More?", 0), delete("/b")]);
        assert_eq!((plan.question(&[false]), plan.answered(&[false]).steps), (None, Vec::new()));
        assert_eq!(plan.answered(&[true, false]).steps, [delete("/a")]);
        assert_eq!(plan.answered(&[true, true]).steps, [delete("/a"), delete("/b")]);
    }
}
