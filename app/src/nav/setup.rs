//! The questions a start asks until each is answered.

use std::time::Instant;

use server::config::registry::{Entry, Spot};
use server::config::{Answer, Press, Question, Reply, Settings, UndoSpace};
use server::platform::Space;
use server::time;
use ui::Label;
use ui::model::{
    Bottom, BottomScreen, Key, Place, Progress, SetupAnswer, SetupAnswers, SetupQuestion, Status, Tab, Top, TopScreen,
};
use ui::pace::Stamp;

use super::control::{self, Control};
use super::system::pick::{self, Picked};
use super::{Frame, Keys};
use crate::app::App;
use crate::language;
use crate::period::CONFIRM_GUARD;

#[cfg(test)]
mod tests;

const UNDO_CHOOSE: Control = Control::named(&[Key::A], Label::ControlChoose);
const BACK: Control = Control::named(&[Key::B], Label::ControlBack);

/// Its key: Y agrees, X the other, B a third.
fn keys(press: Press) -> &'static [Key] {
    match press {
        Press::Agree => &[Key::Y],
        Press::Other => &[Key::X],
        Press::Third => &[Key::B],
    }
}

/// Whether B answers `question`, so it cannot go back.
fn answers_with_b(question: Question) -> bool {
    question.wording().replies.iter().any(|reply| keys(reply.press).contains(&Key::B))
}

/// This start's questions and the one on screen.
pub struct Setup {
    /// In asking order; answered ones stay for going back.
    asked: Vec<Question>,
    /// The one on screen; past the end once all answered.
    at: usize,
    /// The undo sizes, while open.
    pick: Option<Place>,
    /// When the question on screen came; answers wait a moment.
    since: Instant,
}

impl Setup {
    /// What `settings` leave unanswered; nothing when `may_ask` fails.
    pub fn new(settings: &Settings, may_ask: bool) -> Setup {
        let asked = if may_ask { settings.questions() } else { Vec::new() };
        Setup { asked, at: 0, pick: None, since: Instant::now() }
    }

    pub fn is_asking(&self) -> bool {
        self.at < self.asked.len()
    }

    fn question(&self) -> Option<Question> {
        self.asked.get(self.at).copied()
    }

    /// `stamp` with the question and its list folded in.
    pub fn stamp(&self, stamp: Stamp) -> Stamp {
        let place = self.pick.map(|place| (place.cursor(), place.offset()));
        stamp.with(self.at as u64).with_hashed(&place)
    }

    fn show(&mut self, at: usize) {
        (self.at, self.pick, self.since) = (at, None, Instant::now());
    }

    /// Each answer's key answers, A lists sizes, B goes back.
    pub fn input(&mut self, app: &mut App, sd: Option<Space>, keys: &Keys) {
        let Some(question) = self.question() else { return };
        if let Some(place) = self.pick {
            return self.pick_input(app, question, place, keys);
        }
        if keys.is_pressed(Key::B) && self.at > 0 && !answers_with_b(question) {
            return self.show(self.at - 1);
        }
        // The press that showed it, repeated, answers nothing.
        if self.since.elapsed() < CONFIRM_GUARD {
            return;
        }
        let wording = question.wording();
        let pressed = wording.replies.iter().find(|reply| keys.is_pressed(keys_of(reply)));
        if let Some(reply) = pressed {
            self.answer(app, question, agreed(question, reply, &app.state.settings(), sd));
        } else if keys.is_pressed(Key::A) && question == Question::UndoSpace {
            self.pick = shown(question, &app.state.settings(), sd).map(|(entry, shown)| {
                let offer = entry.offer(&shown, &Settings::default());
                pick::open(offer.opening(), offer.values.len())
            });
        }
    }

    /// The open sizes: move, close, or answer with one.
    fn pick_input(&mut self, app: &mut App, question: Question, mut place: Place, keys: &Keys) {
        self.pick = match pick::input(&mut place, keys, UndoSpace::ALL.len()) {
            Picked::Stay => Some(place),
            Picked::Close => None,
            Picked::Chosen(i) => {
                let size = UndoSpace::ALL.get(i).copied().unwrap_or_default();
                return self.answer(app, question, Answer::Size(size));
            }
        };
    }

    /// Takes effect as a Settings change does; the next follows.
    fn answer(&mut self, app: &mut App, question: Question, answer: Answer) {
        let mut settings = app.state.settings();
        settings.answer(question, answer);
        app.apply(&settings);
        self.show(self.at + 1);
    }

    fn controls(&self, question: Question) -> Vec<Control> {
        if self.pick.is_some() {
            return pick::CONTROLS.to_vec();
        }
        let choose = (question == Question::UndoSpace).then_some(UNDO_CHOOSE);
        let back = (self.at > 0 && !answers_with_b(question)).then_some(BACK);
        choose.into_iter().chain(back).collect()
    }

    /// Both screens while a question waits.
    #[inline(never)]
    pub fn screens(
        &self,
        frame: &Frame,
        status: Status,
        screenshot: Option<[Key; 2]>,
    ) -> Option<(TopScreen, BottomScreen)> {
        let question = self.question()?;
        let wording = question.wording();
        let (entry, shown) = shown(question, &frame.settings, frame.status.sd)?;
        let step = language::fill(Label::PositionOf, &[&(self.at + 1).to_string(), &self.asked.len().to_string()]);
        let note = if question == Question::UndoSpace { card_note(frame.status.sd, entry) } else { String::new() };
        // Answered plus half the shown one: never empty or full.
        let progress = Progress { done: 2 * self.at as u64 + 1, total: 2 * self.asked.len() as u64 };
        let top = SetupQuestion {
            greeting: language::string(Label::SetupGreeting),
            step: step.clone(),
            progress,
            title: language::string(wording.title),
            lines: wording.lines.iter().map(|line| language::string(*line)).collect(),
        };
        let hints = control::hints(&self.controls(question));
        let top = TopScreen { status, body: Top::Setup(top), hints, has_tabs: false, screenshot, held: None };
        let locale = language::locale();
        let picker = self.pick.map(|place| {
            let offer = entry.offer(&shown, &Settings::default());
            pick::picker(language::string(wording.setting), &offer, place, |value| {
                entry.text(*value, Spot::List, locale)
            })
        });
        let choose = (question == Question::UndoSpace).then(|| answer(Key::A, Label::ControlChoose, None));
        let answers = wording.replies.iter().map(|reply| answer(keys_of(reply), reply.label, reply.detail));
        let bottom = SetupAnswers {
            title: language::string(Label::SetupHead),
            step,
            has_back: self.at > 0,
            setting: language::string(wording.setting),
            value: entry.text(entry.value(&shown), Spot::Question { now: time::now() }, locale),
            note,
            answers: answers.chain(choose).collect(),
            picker,
        };
        Some((top, BottomScreen { tab: Tab::Home, body: Bottom::Setup(bottom), prompt: None, flow: None, held: None }))
    }
}

/// An answer's row: key, label and any quieter line.
fn answer(key: Key, label: Label, detail: Option<Label>) -> SetupAnswer {
    SetupAnswer { key, label: language::string(label), detail: detail.map_or_default(language::string) }
}

/// The one key of `reply`.
fn keys_of(reply: &Reply) -> Key {
    keys(reply.press)[0]
}

/// What `reply` sets; agreeing takes the suggested size first.
fn agreed(question: Question, reply: &Reply, settings: &Settings, sd: Option<Space>) -> Answer {
    match (question, reply.press) {
        (Question::UndoSpace, Press::Agree) if !settings.answered.has(question) => {
            Answer::Size(UndoSpace::suggested(sd.map(|space| space.free)))
        }
        _ => reply.answer,
    }
}

/// The question's setting, valued as agreeing would leave a size.
fn shown(question: Question, settings: &Settings, sd: Option<Space>) -> Option<(&'static Entry, Settings)> {
    let entry = question.entry()?;
    let mut shown = *settings;
    if let Some(Answer::Size(size)) =
        question.wording().reply(Press::Agree).map(|reply| agreed(question, reply, settings, sd))
    {
        shown.undo_space = size;
    }
    Some((entry, shown))
}

/// The card's size, free space and suggestion as a sentence.
fn card_note(sd: Option<Space>, entry: &Entry) -> String {
    let size = |bytes: Option<u64>| bytes.map_or_else(|| language::UNKNOWN.to_string(), language::size);
    let suggested = Settings { undo_space: UndoSpace::suggested(sd.map(|space| space.free)), ..Settings::default() };
    let suggested = entry.text(entry.value(&suggested), Spot::Card { now: time::now() }, language::locale());
    let (total, free) = (size(sd.map(|space| space.total)), size(sd.map(|space| space.free)));
    language::fill(Label::SetupUndoCard, &[&total, &free, &suggested])
}
