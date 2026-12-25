//! The Store's questions before a run and while it goes on.

use ui::lang::Label;
use ui::model::{BottomScreen, Command, Key, Line, Pair, Prompt, Tone, TopScreen};
use ui::screens::{listed, listed_all, sheet_lines};

use super::super::title_pages::group;
use super::super::{fill, language, own, text};
use super::sheets::{APP, FILE, counted, fact, muted, over, page, plain, sheet, warned};

/// A question of a run, answered `no` or `yes`.
fn asks(title: Label, lines: Vec<Line>, answers: (Label, Label), is_dangerous: bool) -> BottomScreen {
    let asked = sheet(text(title), APP, lines, (answers.0, Some(answers.1)));
    over(Prompt { is_dangerous, ..asked })
}

fn ends() -> Line {
    muted(text(Label::PromptCancelEnds))
}

fn asks_folder() -> BottomScreen {
    let lines = vec![plain(own("old-lantern")), Line::alone(counted(Label::PromptFoldersMany, 1), Tone::Bad)];
    asks(Label::PromptDeleteTitle, lines, (Label::ButtonKeep, Label::ButtonDelete), true)
}

fn asks_guarded() -> BottomScreen {
    let lines = vec![warned(listed_all(&["boot.firm", "boot.3dsx"], language())), ends()];
    asks(Label::PromptChangeStart, lines, (Label::ButtonCancel, Label::ButtonContinue), true)
}

fn asks_guarded_system() -> BottomScreen {
    let lines = vec![warned(own("boot.3dsx")), warned(own("config.ini")), ends()];
    asks(Label::PromptChangeSystem, lines, (Label::ButtonCancel, Label::ButtonContinue), true)
}

fn asks_lost() -> BottomScreen {
    let names = ["textures.bin", "levels.bin", "music.bin", "voices.bin", "movie.bin"];
    let lines = vec![
        plain(listed(&names, language().locale())),
        Line::alone(counted(Label::PromptModsForever, names.len()), Tone::Bad),
        ends(),
    ];
    asks(Label::PromptWithoutUndo, lines, (Label::ButtonCancel, Label::ButtonContinue), true)
}

/// A package that would replace another title.
fn asks_title() -> BottomScreen {
    let forever = Line::alone(counted(Label::PromptModsForever, 1), Tone::Bad);
    let lines = vec![plain(fill(Label::PlanReplaces, &[APP])), warned(own("2.1.0 → 2.0.0")), forever, ends()];
    asks(Label::PromptStoreAsks, lines, (Label::ButtonCancel, Label::ButtonContinue), true)
}

/// A package that adds to a game of others.
fn asks_game() -> BottomScreen {
    let lines = vec![warned(fill(Label::PlanChangesGame, &["Lantern Bay"])), ends()];
    asks(Label::PromptStoreAsks, lines, (Label::ButtonCancel, Label::ButtonContinue), true)
}

/// A script over others' `names`, `lost` for good.
fn asks_theirs(names: &'static str, lost: Option<Line>) -> BottomScreen {
    let lines = [warned(text(Label::ValueTakesOthers)), plain(own(names))].into_iter().chain(lost).chain([ends()]);
    asks(Label::PromptStoreAsks, lines.collect(), (Label::ButtonCancel, Label::ButtonContinue), true)
}

/// A store's question past the longest a sheet shows.
const WORDS: &str = "Do you want the extra themes too? They take another 24 MB on the SD card.";

fn asks_words() -> BottomScreen {
    asks_store(vec![plain(own(WORDS)), plain(own("You can add them later."))])
}

/// Before the run: X leaves it, as B is its No.
fn asks_store(lines: Vec<Line>) -> BottomScreen {
    let answers = (Label::ButtonNo, Some(Label::ButtonYes));
    let asked = sheet(text(Label::PromptStoreAsks), APP, sheet_lines(lines, language()), answers);
    over(Prompt { alternative: Some(Command::new(Key::X, text(Label::ButtonCancel))), ..asked })
}

/// A store's question of more rows than a sheet has.
const LONG_WORDS: [&str; 6] = [
    "This version keeps its saves in another folder.",
    "Copy the old ones there before the first start.",
    "A save that was made with 1.0 does not load.",
    "Themes from 1.1 still work.",
    "The first start takes about a minute.",
    "Delete the old saves now?",
];

/// The run a question is about, then `about`.
fn asked_page(label: Label, facts: Vec<Pair>, no: Label) -> TopScreen {
    let run = vec![fact(Label::GroupApp, APP), fact(Label::FactDownload, FILE)];
    page(&[group(Label::GroupHomebrew, run), group(label, facts)], no)
}

fn lost_page() -> TopScreen {
    let paths = ["textures.bin", "levels.bin", "music.bin", "voices.bin", "movie.bin"];
    let mut facts = vec![fact(Label::FactLost, "/lantern-data/textures.bin")];
    facts.extend(paths[1..].iter().map(|name| Pair::new(String::new(), format!("/lantern-data/{name}"))));
    asked_page(Label::GroupGoes, facts, Label::ButtonCancel)
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let words = vec![
        fact(Label::FactNote, WORDS),
        Pair::new(String::new(), "You can add them later."),
        fact(Label::FactAnswer, "themes"),
    ];
    let long = [fact(Label::FactNote, LONG_WORDS[0])].into_iter();
    let long = long.chain(LONG_WORDS[1..].iter().map(|line| Pair::new(String::new(), *line))).collect();
    let starts = vec![fact(Label::FactStartFile, "/boot.firm"), Pair::new(String::new(), "/boot.3dsx")];
    let systems = vec![fact(Label::FactStartFile, "/boot.3dsx"), fact(Label::FactSystemFile, "/luma/config.ini")];
    let title = vec![
        fact(Label::FactReplaces, APP),
        Pair::new(String::new(), "2.1.0 → 2.0.0"),
        fact(Label::GroupApp, "Cedar Chat"),
    ];
    let game = vec![fact(Label::GroupGame, "Lantern Bay"), fact(Label::FactTitleId, "0004000000055D00")];
    let theirs = vec![
        fact(Label::GroupApp, "Cedar Chat · /cedar/textures.bin"),
        Pair::new(String::new(), "Cedar Chat · /cedar/levels.bin"),
    ];
    let persons = vec![
        fact(Label::FactFile, "/3ds/lantern/lantern.cfg"),
        Pair::new(String::new(), "/3ds/lantern/themes/own.bin"),
    ];
    vec![
        (
            "store-ask-folder",
            asked_page(Label::GroupGoes, vec![fact(Label::FactDeletesFolder, "/3ds/old-lantern")], Label::ButtonKeep),
        ),
        ("store-ask-guarded", asked_page(Label::GroupPlan, starts, Label::ButtonCancel)),
        ("store-ask-guarded-system", asked_page(Label::GroupPlan, systems, Label::ButtonCancel)),
        ("store-ask-lost", lost_page()),
        ("store-ask-title", asked_page(Label::GroupPlan, title, Label::ButtonCancel)),
        ("store-ask-game", asked_page(Label::GroupPlan, game, Label::ButtonCancel)),
        ("store-ask-theirs", asked_page(Label::GroupPlan, theirs, Label::ButtonCancel)),
        ("store-ask-persons", asked_page(Label::GroupPlan, persons, Label::ButtonCancel)),
        ("store-ask-words", asked_page(Label::GroupQuestion, words, Label::ButtonNo)),
        ("store-ask-long", asked_page(Label::GroupQuestion, long, Label::ButtonNo)),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("store-ask-folder", asks_folder()),
        ("store-ask-guarded", asks_guarded()),
        ("store-ask-guarded-system", asks_guarded_system()),
        ("store-ask-lost", asks_lost()),
        ("store-ask-title", asks_title()),
        ("store-ask-game", asks_game()),
        (
            "store-ask-theirs",
            asks_theirs("textures.bin, levels.bin", Some(Line::alone(counted(Label::PromptSomeForever, 1), Tone::Bad))),
        ),
        ("store-ask-persons", asks_theirs("lantern.cfg, own.bin", None)),
        ("store-ask-words", asks_words()),
        ("store-ask-long", asks_store(LONG_WORDS.map(|line| plain(own(line))).to_vec())),
    ]
}
