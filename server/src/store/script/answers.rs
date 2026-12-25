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
    /// Hands `runs` each step taken; returns the first unanswered question.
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

    /// The steps `answers` lead to; none while one is missing.
    #[optimize(size)]
    pub fn answered(&self, answers: &[bool]) -> Option<Plan> {
        let mut steps = Vec::new();
        let open = self.walk(answers, |step| steps.push(step.clone()));
        open.is_none().then(|| Plan { steps, folders: self.folders.clone() })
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
        // Yes to the first skips the second question.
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
            let Plan { steps, folders } = plan.answered(answers).unwrap();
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
        let steps = |answers: &[bool]| plan.answered(answers).map(|plan| plan.steps);
        assert_eq!((plan.question(&[false]), steps(&[false])), (None, Some(Vec::new())));
        assert_eq!(steps(&[true, false]), Some(vec![delete("/a")]));
        assert_eq!(steps(&[true, true]), Some(vec![delete("/a"), delete("/b")]));
    }

    #[test]
    fn a_plan_with_an_open_question_gives_no_steps() {
        let plan = plan(vec![delete("/a"), ask("Full?", 1), delete("/full"), ask("Themes?", 1), delete("/themes")]);
        for answers in [&[][..], &[true], &[false]] {
            assert!(plan.question(answers).is_some() && plan.answered(answers).is_none(), "{answers:?}");
        }
        assert!(plan.answered(&[false, false]).is_some());
    }
}
