//! A question a start asks, and its answers.

use super::{Key, Picker, Progress};

/// The question and why it is asked, on top.
#[derive(Clone, PartialEq, Debug)]
pub struct SetupQuestion {
    /// The page's own line, over every question.
    pub greeting: String,
    /// Its place among the questions, such as "1 of 3".
    pub step: String,
    /// Done and in total, as a bar beside the step.
    pub progress: Progress,
    pub title: String,
    /// Plain sentences across the card's width.
    pub lines: Vec<String>,
}

/// One answer: its key, its label and a quieter line.
#[derive(Clone, PartialEq, Debug)]
pub struct SetupAnswer {
    pub key: Key,
    pub label: String,
    /// Under the label; empty for none.
    pub detail: String,
}

/// The answers, on the touch screen.
#[derive(Clone, PartialEq, Debug)]
pub struct SetupAnswers {
    pub title: String,
    pub step: String,
    /// B goes back a question; the header shows it.
    pub has_back: bool,
    /// The setting asked about, over the value Y keeps.
    pub setting: String,
    pub value: String,
    /// A sentence under the value, such as the card's room.
    pub note: String,
    /// A row each, stacked; Y's stands out.
    pub answers: Vec<SetupAnswer>,
    /// The sizes over the page, while open.
    pub picker: Option<Picker>,
}
