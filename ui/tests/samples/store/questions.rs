//! The Store's questions before a run and while it goes on.

use ui::lang::Label;
use ui::model::{BottomScreen, Command, FactGroup, Key, Line, Pair, Prompt, Tone, TopScreen};
use ui::screens::{listed, listed_all, sheet_lines};

use super::super::title_pages::group;
use super::super::{fill, language, own, text};
use super::sheets::{APP, FILE, counted, fact, muted, over, page, plain, red, sheet, warned};

/// A question of a run, answered `no` or `yes`.
fn asks(title: Label, lines: Vec<Line>, answers: (Label, Label), is_dangerous: bool) -> BottomScreen {
    let asked = sheet(text(title), APP, lines, (answers.0, Some(answers.1)));
    over(Prompt { is_dangerous, ..asked })
}

fn ends() -> Line {
    muted(text(Label::PromptCancelEnds))
}

fn asks_folder() -> BottomScreen {
    let lines = vec![red(own("old-lantern")), red(counted(Label::PromptFoldersMany, 1))];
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
    let lines =
        vec![red(listed(&names, language().locale())), red(counted(Label::PromptModsForever, names.len())), ends()];
    asks(Label::PromptWithoutUndo, lines, (Label::ButtonCancel, Label::ButtonContinue), true)
}

/// A package that would replace another title.
fn asks_title() -> BottomScreen {
    let forever = red(counted(Label::PromptModsForever, 1));
    let lines = vec![red(fill(Label::PlanReplaces, &[APP])), warned(own("2.1.0 → 2.0.0")), forever, ends()];
    asks(Label::PromptStoreAsks, lines, (Label::ButtonCancel, Label::ButtonContinue), true)
}

/// A package that adds to a game of others.
fn asks_game() -> BottomScreen {
    let lines = vec![warned(fill(Label::PlanChangesGame, &["Lantern Bay"])), ends()];
    asks(Label::PromptStoreAsks, lines, (Label::ButtonCancel, Label::ButtonContinue), true)
}

/// A script that writes over two files nobody's note has.
fn asks_persons() -> BottomScreen {
    let does = language().counted_with(Label::PromptWrittenOver, 2, &[APP]);
    let undone = muted(counted(Label::PromptModsUndo, 2));
    let lines = vec![warned(counted(Label::PromptUnplaced, 2)), plain(does), undone, ends()];
    asks(Label::PromptReplaceFiles, lines, (Label::ButtonCancel, Label::ButtonReplace), true)
}

/// A script that also deletes files of another app, one for good.
fn asks_theirs() -> BottomScreen {
    let does = language().counted_with(Label::PromptReplacedOrDeleted, 2, &[APP]);
    let lost = red(counted(Label::PromptSomeForever, 1));
    let lines = vec![warned(counted(Label::PromptOfOthers, 2)), plain(does), lost, ends()];
    asks(Label::PromptChangeFiles, lines, (Label::ButtonCancel, Label::ButtonContinue), true)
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

/// The run a question is about, then `facts`.
fn asked_page(label: Label, facts: Vec<Pair>, no: Label) -> TopScreen {
    going_page(label, facts, 0, no)
}

/// The same, the first `going` of the facts in red.
fn going_page(label: Label, facts: Vec<Pair>, going: usize, no: Label) -> TopScreen {
    let run = vec![fact(Label::GroupApp, APP), fact(Label::FactDownload, FILE)];
    let toned = (0..going).map(|at| (at, Tone::Bad)).collect();
    page(&[group(Label::GroupHomebrew, run), FactGroup { toned, ..group(label, facts) }], no)
}

fn lost_page() -> TopScreen {
    let paths = ["textures.bin", "levels.bin", "music.bin", "voices.bin", "movie.bin"];
    let mut facts = vec![fact(Label::FactLost, "/lantern-data/textures.bin")];
    facts.extend(paths[1..].iter().map(|name| Pair::new(String::new(), format!("/lantern-data/{name}"))));
    going_page(Label::GroupGoes, facts, paths.len(), Label::ButtonCancel)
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
        fact(Label::FactLoses, APP),
        Pair::new(String::new(), "2.1.0 → 2.0.0"),
        fact(Label::GroupApp, "Cedar Chat"),
    ];
    let game = vec![fact(Label::GroupGame, "Lantern Bay"), fact(Label::FactTitleId, "0004000000055D00")];
    let theirs = vec![
        fact(Label::GroupApp, "Cedar Chat · /cedar/textures.bin"),
        Pair::new(String::new(), "Cedar Chat · /cedar/levels.bin"),
    ];
    let persons = vec![
        fact(Label::FactReplaces, "/lantern-data/lantern.cfg"),
        Pair::new(String::new(), "/lantern-data/themes/own.bin"),
    ];
    vec![
        (
            "store-ask-folder",
            going_page(
                Label::GroupGoes,
                vec![fact(Label::FactDeletesFolder, "/3ds/old-lantern")],
                1,
                Label::ButtonKeep,
            ),
        ),
        ("store-ask-guarded", asked_page(Label::GroupPlan, starts, Label::ButtonCancel)),
        ("store-ask-guarded-system", asked_page(Label::GroupPlan, systems, Label::ButtonCancel)),
        ("store-ask-lost", lost_page()),
        ("store-ask-title", going_page(Label::GroupPlan, title, 2, Label::ButtonCancel)),
        ("store-ask-game", asked_page(Label::GroupPlan, game, Label::ButtonCancel)),
        ("store-ask-theirs", going_page(Label::GroupPlan, theirs, 1, Label::ButtonCancel)),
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
        ("store-ask-theirs", asks_theirs()),
        ("store-ask-persons", asks_persons()),
        ("store-ask-words", asks_words()),
        ("store-ask-long", asks_store(LONG_WORDS.map(|line| plain(own(line))).to_vec())),
    ]
}
