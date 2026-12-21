//! The start questions: updates, undo space and the lid.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Hint, Key, Picker, Progress, SetupAnswer, SetupAnswers, SetupQuestion, Tab, Top, TopScreen,
};

use super::status;
use super::texts::{fill, text};

/// A question's place, title and sentences.
struct Asked {
    step: (usize, usize),
    title: Label,
    lines: &'static [Label],
}

/// A question's setting, value, note and answers.
struct Answered {
    step: (usize, usize),
    setting: Label,
    value: String,
    note: String,
    answers: &'static [Answer],
}

/// An answer's key, label and any quieter line.
type Answer = (Key, Label, Option<Label>);

const UPDATES: Asked = Asked {
    step: (1, 2),
    title: Label::SetupUpdatesTitle,
    lines: &[Label::SetupUpdatesWhat, Label::SetupUpdatesWaits, Label::SetupUpdatesRestarts],
};
const UNDO: Asked = Asked {
    step: (2, 3),
    title: Label::SetupUndoTitle,
    lines: &[Label::SetupUndoWhat, Label::SetupUndoScope, Label::SetupUndoFull, Label::SetupUndoLarge],
};
const LID: Asked = Asked { step: (2, 2), title: Label::SetupLidServeTitle, lines: &[Label::SetupLidServeWhat] };

/// One answer per value, in the list's order; Y agrees.
const UPDATE_ANSWERS: &[Answer] = &[
    (Key::B, Label::SetupUpdatesOff, None),
    (Key::Y, Label::SetupUpdatesDownload, None),
    (Key::X, Label::SetupUpdatesInstall, None),
];
const UNDO_ANSWERS: &[Answer] =
    &[(Key::Y, Label::SetupAgree, None), (Key::X, Label::SetupOff, None), (Key::A, Label::ControlChoose, None)];
const KEEP_OR_SLEEP: &[Answer] =
    &[(Key::Y, Label::SetupKeep, None), (Key::X, Label::SetupSleep, Some(Label::SetupSleepDetail))];
/// The sizes offered, in megabytes; zero is off.
const SIZES: [u32; 7] = [0, 64, 128, 256, 512, 1024, 2048];

fn step((at, of): (usize, usize)) -> String {
    fill(Label::PositionOf, &[&at.to_string(), &of.to_string()])
}

fn megabytes(n: u32) -> String {
    match n {
        0 => text(Label::SettingPreviewOff),
        _ if n.is_multiple_of(1024) => fill(Label::SizeGigabytes, &[&(n / 1024).to_string()]),
        _ => fill(Label::SizeMegabytes, &[&n.to_string()]),
    }
}

/// The general Choose key, then B after the first question.
fn hints(answers: &[Answer], at: usize) -> Vec<Hint> {
    let own =
        answers.iter().filter(|(key, _, _)| *key == Key::A).map(|(key, label, _)| Hint::new(vec![*key], text(*label)));
    let back = (at > 1).then(|| Hint::new(vec![Key::B], text(Label::ControlBack)));
    own.chain(back).collect()
}

fn top(asked: &Asked, hints: Vec<Hint>) -> TopScreen {
    let (at, of) = asked.step;
    let question = SetupQuestion {
        greeting: text(Label::SetupGreeting),
        step: step(asked.step),
        progress: Progress { done: 2 * at as u64 - 1, total: 2 * of as u64 },
        title: text(asked.title),
        lines: asked.lines.iter().map(|line| text(*line)).collect(),
    };
    TopScreen { status: status(), body: Top::Setup(question), hints, has_tabs: false, screenshot: None, held: None }
}

/// The card's size, free space and suggestion as a sentence.
fn undo_note(total: &str, free: &str, suggested: u32) -> String {
    fill(Label::SetupUndoCard, &[total, free, &megabytes(suggested)])
}

fn answer((key, label, detail): Answer) -> SetupAnswer {
    SetupAnswer { key, label: text(label), detail: detail.map_or_default(text) }
}

fn answers(shown: Answered, picker: Option<Picker>) -> BottomScreen {
    let answers = SetupAnswers {
        title: text(Label::SetupHead),
        step: step(shown.step),
        has_back: shown.step.0 > 1,
        setting: text(shown.setting),
        value: shown.value,
        note: shown.note,
        answers: shown.answers.iter().copied().map(answer).collect(),
        picker,
    };
    BottomScreen { tab: Tab::Home, body: Bottom::Setup(answers), prompt: None, flow: None, held: None }
}

/// The undo question showing `value` on a card as given.
fn undo(value: u32, (total, free, suggested): (&str, &str, u32)) -> Answered {
    let (setting, note) = (Label::SettingUndoSpace, undo_note(total, free, suggested));
    Answered { step: UNDO.step, setting, value: megabytes(value), note, answers: UNDO_ANSWERS }
}

const ROOMY: (&str, &str, u32) = ("29.7 GB", "12.4 GB", 128);
const SMALL: (&str, &str, u32) = ("3.7 GB", "906.2 MB", 64);

/// The sizes over the undo answers, on the suggestion.
fn sizes() -> Picker {
    Picker {
        title: text(Label::SettingUndoSpace),
        options: SIZES.map(megabytes).to_vec(),
        selected: Some(2),
        default: Some(2),
        cursor: 2,
        offset: 0,
        samples: Vec::new(),
    }
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let picking =
        vec![Hint::new(vec![Key::A], text(Label::ControlSelect)), Hint::new(vec![Key::B], text(Label::ControlBack))];
    vec![
        ("setup-updates", top(&UPDATES, hints(&[], 1))),
        ("setup-updates-install", top(&UPDATES, hints(&[], 1))),
        ("setup-undo", top(&UNDO, hints(UNDO_ANSWERS, 2))),
        ("setup-undo-small", top(&UNDO, hints(UNDO_ANSWERS, 2))),
        ("setup-undo-chosen", top(&UNDO, hints(UNDO_ANSWERS, 2))),
        ("setup-undo-sizes", top(&UNDO, picking)),
        ("setup-lid", top(&LID, hints(KEEP_OR_SLEEP, 2))),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let updates = |value: Label, answers| Answered {
        step: UPDATES.step,
        setting: Label::SettingAppCheck,
        value: text(value),
        note: String::new(),
        answers,
    };
    let lid = |value: Label, answers| Answered {
        step: LID.step,
        setting: Label::SettingLidClosed,
        value: text(value),
        note: String::new(),
        answers,
    };
    vec![
        ("setup-updates", answers(updates(Label::SettingLongDownloads, UPDATE_ANSWERS), None)),
        // Set in Settings before the question came.
        ("setup-updates-install", answers(updates(Label::SettingLongInstalls, UPDATE_ANSWERS), None)),
        ("setup-undo", answers(undo(128, ROOMY), None)),
        ("setup-undo-small", answers(undo(64, SMALL), None)),
        // A size chosen earlier stays shown over the suggestion.
        ("setup-undo-chosen", answers(undo(512, ROOMY), None)),
        ("setup-undo-sizes", answers(undo(128, ROOMY), Some(sizes()))),
        ("setup-lid", answers(lid(Label::SettingLongKeepServing, KEEP_OR_SLEEP), None)),
    ]
}
