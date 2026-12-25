//! A question drawn over the touch screen.

use super::{Command, Fact, Icon, Key, Line, Tone};

/// As the alternative, this key ticks rows besides A.
const TICK_KEY: Key = Key::Select;
/// The key that confirms a question.
pub const CONFIRM_KEY: Key = Key::Y;
/// Choices that have it are rows to pick one of; keyless ones among them tick.
pub const PICK_KEY: Key = Key::Down;

/// A tick row inside a prompt.
#[derive(Clone, PartialEq, Debug)]
pub struct Choice {
    pub label: String,
    /// Shown at the right, such as a size.
    pub value: String,
    pub tone: Tone,
    pub is_on: bool,
    /// False draws it locked.
    pub is_enabled: bool,
    /// Its key, which makes it a button; see `PICK_KEY`.
    pub key: Option<Key>,
}

/// A question with its buttons.
#[derive(Clone, PartialEq, Debug)]
pub struct Prompt {
    pub title: String,
    /// A part of the title in the warning tone.
    pub title_warning: Option<String>,
    /// A muted line between the title and the name.
    pub subtitle: String,
    pub name: String,
    pub lines: Vec<Line>,
    pub cancel: Command,
    /// Facts in one row, above the buttons.
    pub facts: Vec<Fact>,
    /// Tick rows, such as the parts a removal takes.
    pub choices: Vec<Choice>,
    /// The tick row the pad is on.
    pub cursor: usize,
    /// A second action; beside tick rows, SELECT ticks instead.
    pub alternative: Option<Command>,
    /// 48 by 48, shown beside the name.
    pub icon: Option<Icon>,
    /// None leaves the cancel button alone.
    pub confirm: Option<Command>,
    /// Colours the confirm button as destructive.
    pub is_dangerous: bool,
    /// A small muted line above the buttons.
    pub hint: String,
}

impl Prompt {
    /// A question about `name`: B does `no`, Y does `yes`.
    pub fn question(
        title: String,
        name: String,
        lines: Vec<Line>,
        (no, yes): (String, String),
        is_dangerous: bool,
    ) -> Prompt {
        Prompt {
            title,
            title_warning: None,
            subtitle: String::new(),
            name,
            lines,
            cancel: Command::new(Key::B, no),
            facts: Vec::new(),
            choices: Vec::new(),
            cursor: 0,
            alternative: None,
            icon: None,
            confirm: Some(Command::new(CONFIRM_KEY, yes)),
            is_dangerous,
            hint: String::new(),
        }
    }

    /// The second action, drawn as a button.
    pub fn second(&self) -> Option<&Command> {
        self.alternative.as_ref().filter(|own| !self.ticks_by(own))
    }

    /// The alternative when it ticks rows instead.
    pub fn tick_key(&self) -> Option<&Command> {
        self.alternative.as_ref().filter(|own| self.ticks_by(own))
    }

    fn ticks_by(&self, own: &Command) -> bool {
        !self.ticks().is_empty() && own.key == TICK_KEY
    }

    /// Tick rows; choices that each have a key are buttons.
    pub fn ticks(&self) -> &[Choice] {
        if self.has_keyed_choices() || self.is_pick() { &[] } else { &self.choices }
    }

    /// Choices drawn as buttons in order, each by its key.
    pub fn choice_buttons(&self) -> &[Choice] {
        if self.has_keyed_choices() && !self.is_pick() { &self.choices } else { &[] }
    }

    /// Rows of which one is picked, with any ticks among them.
    pub fn picks(&self) -> &[Choice] {
        if self.is_pick() { &self.choices } else { &[] }
    }

    /// Whether the row the pad is on is the answer.
    pub fn is_picked_by_pad(&self) -> bool {
        self.is_pick() && self.has_keyed_choices()
    }

    fn has_keyed_choices(&self) -> bool {
        !self.choices.is_empty() && self.choices.iter().all(|choice| choice.key.is_some())
    }

    fn is_pick(&self) -> bool {
        self.choices.iter().any(|choice| choice.key == Some(PICK_KEY))
    }
}
