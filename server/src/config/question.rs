//! The questions a start asks until each is answered.

use lang::Label;

use super::registry::{ENTRIES, Entry};
use super::undo::UNDO_SPACE_OFFERED;
use super::{AppUpdates, Settings, UndoSpace};

/// A setting a start asks about, until answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    AppCheck,
    UndoSpace,
    Lid,
}

impl Question {
    /// In asking order.
    pub const ALL: [Question; 3] = [Question::AppCheck, Question::UndoSpace, Question::Lid];

    /// Whether this build asks it.
    pub fn is_offered(self) -> bool {
        self != Question::UndoSpace || UNDO_SPACE_OFFERED
    }

    /// Its setting's key in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Question::AppCheck => "app_check",
            Question::UndoSpace => "undo_space",
            Question::Lid => "lid",
        }
    }

    /// Its setting in the registry.
    pub fn entry(self) -> Option<&'static Entry> {
        ENTRIES.iter().find(|entry| entry.key == self.key())
    }

    fn bit(self) -> u8 {
        1 << self as u8
    }

    /// Whether its setting already holds what X would set.
    fn is_settled(self, settings: &Settings) -> bool {
        match self {
            Question::AppCheck => settings.app_check == AppUpdates::Off,
            Question::UndoSpace => false,
            Question::Lid => !settings.serves_with_lid_closed,
        }
    }

    /// Its title, sentences, setting and answers.
    pub fn wording(self) -> Wording {
        match self {
            Question::AppCheck => Wording {
                title: Label::SetupUpdatesTitle,
                lines: &[Label::SetupUpdatesWhat, Label::SetupUpdatesWaits, Label::SetupUpdatesRestarts],
                setting: Label::SettingAppCheck,
                replies: &UPDATE_REPLIES,
            },
            Question::UndoSpace => Wording {
                title: Label::SetupUndoTitle,
                lines: &[Label::SetupUndoWhat, Label::SetupUndoScope, Label::SetupUndoFull, Label::SetupUndoLarge],
                setting: Label::SettingUndoSpace,
                replies: &UNDO_REPLIES,
            },
            Question::Lid => Wording {
                title: Label::SetupLidServeTitle,
                lines: &[Label::SetupLidServeWhat],
                setting: Label::SettingLidClosed,
                replies: &LID_REPLIES,
            },
        }
    }
}

/// Y agrees to the size shown, X turns it off.
const UNDO_REPLIES: [Reply; 2] = [
    Reply::plain(Press::Agree, Answer::Keep, Label::SetupAgree),
    Reply::plain(Press::Other, Answer::Turn, Label::SetupOff),
];
/// Y keeps serving, X sleeps, said more quietly below.
const LID_REPLIES: [Reply; 2] = [
    Reply::plain(Press::Agree, Answer::Keep, Label::SetupKeep),
    Reply { detail: Some(Label::SetupSleepDetail), ..Reply::plain(Press::Other, Answer::Turn, Label::SetupSleep) },
];
/// One answer per update value, in the list's order.
const UPDATE_REPLIES: [Reply; 3] = [
    Reply {
        hint: Label::SettingPreviewOff,
        ..Reply::plain(Press::Third, Answer::Updates(AppUpdates::Off), Label::SetupUpdatesOff)
    },
    Reply {
        hint: Label::SettingPreviewDownload,
        ..Reply::plain(Press::Agree, Answer::Updates(AppUpdates::Download), Label::SetupUpdatesDownload)
    },
    Reply {
        hint: Label::SettingPreviewInstall,
        ..Reply::plain(Press::Other, Answer::Updates(AppUpdates::Install), Label::SetupUpdatesInstall)
    },
];

/// Its key: Y agrees, X the other, A a third.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Agree,
    Other,
    Third,
}

impl Press {
    /// In the order their keys are hinted.
    pub const ALL: [Press; 3] = [Press::Agree, Press::Other, Press::Third];
}

/// One answer: its key, what it sets, its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reply {
    pub press: Press,
    pub answer: Answer,
    pub label: Label,
    /// A quieter line under the label.
    pub detail: Option<Label>,
    /// Its key's short word, beside the key.
    pub hint: Label,
}

impl Reply {
    /// An answer whose hint is its label.
    const fn plain(press: Press, answer: Answer, label: Label) -> Reply {
        Reply { press, answer, label, detail: None, hint: label }
    }
}

/// A question's texts: title, sentences, setting and answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wording {
    pub title: Label,
    pub lines: &'static [Label],
    /// The setting's name, over its value.
    pub setting: Label,
    /// Top to bottom; the agreeing one stands out.
    pub replies: &'static [Reply],
}

impl Wording {
    /// The answer `press` gives, if any.
    pub fn reply(&self, press: Press) -> Option<&Reply> {
        self.replies.iter().find(|reply| reply.press == press)
    }
}

/// Which questions were answered, one bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Answered(u8);

impl Answered {
    pub fn has(self, question: Question) -> bool {
        self.0 & question.bit() != 0
    }

    pub fn set(&mut self, question: Question, is_answered: bool) {
        if is_answered {
            self.0 |= question.bit();
        } else {
            self.0 &= !question.bit();
        }
    }

    /// The questions of `offered` not answered, in order.
    pub fn waiting(self, offered: &[Question]) -> Vec<Question> {
        offered.iter().copied().filter(|question| !self.has(*question)).collect()
    }
}

/// What an answer sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The value in use stays.
    Keep,
    /// The setting turns the other way.
    Turn,
    /// An undo space size.
    Size(UndoSpace),
    /// How the app updates itself.
    Updates(AppUpdates),
}

impl Settings {
    /// The questions this build still asks, in order.
    pub fn questions(&self) -> Vec<Question> {
        Question::ALL.into_iter().filter(|question| self.is_waiting(*question)).collect()
    }

    /// Whether `question` is asked: offered, unanswered, unsettled.
    pub fn is_waiting(&self, question: Question) -> bool {
        question.is_offered() && !self.answered.has(question) && !question.is_settled(self)
    }

    /// Records as answered each question its setting already settles.
    pub fn settle_questions(&mut self) {
        let settled: Vec<Question> = Question::ALL.into_iter().filter(|question| question.is_settled(self)).collect();
        settled.into_iter().for_each(|question| self.answered.set(question, true));
    }

    /// Takes `answer` to `question` and records it.
    pub fn answer(&mut self, question: Question, answer: Answer) {
        match (question, answer) {
            (_, Answer::Keep) => {}
            (Question::AppCheck, Answer::Turn) => self.app_check = AppUpdates::Off,
            (Question::AppCheck, Answer::Updates(updates)) => self.app_check = updates,
            (Question::UndoSpace, Answer::Turn) => self.undo_space = UndoSpace::OFF,
            (Question::UndoSpace, Answer::Size(size)) => self.undo_space = size,
            (Question::Lid, Answer::Turn) => self.serves_with_lid_closed = false,
            (Question::AppCheck | Question::Lid, Answer::Size(_))
            | (Question::UndoSpace | Question::Lid, Answer::Updates(_)) => {
                return;
            }
        }
        self.answered.set(question, true);
    }
}

#[cfg(test)]
mod tests;
