//! The Store's sheets: before a run or removal, and during.

use ui::lang::Label;
use ui::lang::app::NAME;
use ui::model::{
    BottomScreen, CONFIRM_KEY, Choice, Command, FactGroup, Hint, Key, Line, PICK_KEY, Pair, Prompt, StoreDetail,
    StoreFilter, StoreItem, StoreSection, Tone, TopScreen,
};
use ui::screens::{PROPERTY_ROWS, listed, naming, pick_lines, property_rows, sheet_lines};

use super::super::title_pages::{group, properties_top};
use super::super::{fill, language, own, text};
use super::{apps, panel};

const APP: &str = "Lantern Sync";
const TITLE: &str = "lantern-sync.cia";
const FILE: &str = "lantern-sync.3dsx";
const PLACE: &str = "/3ds/lantern/lantern-sync.3dsx";
const HOST: &str = "github.com";

fn plain(line: String) -> Line {
    Line::alone(line, Tone::Plain)
}

fn muted(line: String) -> Line {
    Line::alone(line, Tone::Muted)
}

fn warned(line: String) -> Line {
    Line::alone(line, Tone::Warn)
}

/// The line `label` naming all of `names`.
fn named(label: Label, names: &[&str]) -> String {
    naming(label, names, names.len(), language().locale())
}

/// A script's row with its size; none when refused.
fn script(name: &str, size: Option<&str>) -> Choice {
    Choice {
        label: own(name),
        value: size.map_or_else(|| text(Label::ValueNotOffered), own),
        tone: Tone::Plain,
        is_on: false,
        is_enabled: size.is_some(),
        key: Some(PICK_KEY),
    }
}

/// The question `title` about `name`: `no`, or the confirm `yes`.
fn sheet(title: String, name: &str, lines: Vec<Line>, (no, yes): (Label, Option<Label>)) -> Prompt {
    let asked = Prompt::question(title, own(name), lines, (text(no), String::new()), false);
    Prompt { confirm: yes.map(|yes| Command::new(CONFIRM_KEY, text(yes))), ..asked }
}

/// The sheet over `scripts`, the pad on `at`.
fn run((title, yes): (Label, Label), name: &str, scripts: Vec<Choice>, at: usize, lines: Vec<Line>) -> BottomScreen {
    let mut choices = scripts;
    choices[at].is_on = true;
    let yes = choices[at].is_enabled.then_some(yes);
    let lines = pick_lines(choices.len(), lines);
    let asked = sheet(text(title), name, lines, (Label::ButtonCancel, yes));
    over(Prompt { choices, cursor: at, ..asked })
}

const INSTALL: (Label, Label) = (Label::PromptInstallOne, Label::ButtonInstall);
const UPDATE: (Label, Label) = (Label::PromptUpdateOne, Label::ButtonUpdate);
const AGAIN: (Label, Label) = (Label::PromptInstallAgain, Label::ButtonInstall);

/// `prompt` over the app's card.
fn over(prompt: Prompt) -> BottomScreen {
    let card = StoreItem::App(StoreDetail { name: own(APP), version: own("1.2.0"), ..apps::plain_card() });
    BottomScreen {
        prompt: Some(prompt.into()),
        ..panel((StoreSection::Homebrew, StoreFilter::All), Some(card), "125 of 410")
    }
}

fn both() -> Vec<Choice> {
    vec![script(TITLE, Some("3.4 MB")), script(FILE, Some("2.9 MB"))]
}

fn title_lines() -> Vec<Line> {
    vec![plain(named(Label::PlanInstalls, &[TITLE])), muted(named(Label::PlanHosts, &[HOST]))]
}

fn file_lines(label: Label) -> Vec<Line> {
    vec![plain(named(label, &[FILE])), muted(named(Label::PlanHosts, &[HOST]))]
}

fn refusal() -> Vec<Line> {
    vec![Line::alone(sentence(Label::ErrorScriptRar), Tone::Bad), muted(sentence(Label::FixReportIfLasts))]
}

/// `label`'s text as a line of its own starts.
fn sentence(label: Label) -> String {
    ui::lang::capitalized(&text(label))
}

/// Every kind of change on one card.
fn full_lines() -> Vec<Line> {
    vec![
        warned(named(Label::PlanStartFiles, &["boot.3dsx"])),
        warned(named(Label::PlanSystemFiles, &["config.ini"])),
        plain(named(Label::PlanReplaces, &["theme.bin", "splash.bin", "readme.txt", "licence.txt"])),
        plain(named(Label::PlanWrites, &[FILE])),
        muted(named(Label::PlanHosts, &[HOST])),
    ]
}

/// Six scripts, more than a sheet shows at once.
fn many() -> Vec<Choice> {
    let names =
        ["lantern.cia", "lantern.3dsx", "lantern-lite.cia", "lantern-lite.3dsx", "lantern-dev.cia", "source.rar"];
    let sizes = [Some("3.4 MB"), Some("2.9 MB"), Some("1.1 MB"), Some("980 KB"), Some("3.6 MB"), None];
    names.into_iter().zip(sizes).map(|(name, size)| script(name, size)).collect()
}

const LONG_NAME: &str = "Yet Another Racing Clone: Local Wireless Multiplayer Edition 3DS v1.4.0";
const LONG_FILE: &str = "yet-another-racing-clone-local-wireless-edition.3dsx";

fn long() -> BottomScreen {
    let lines = vec![
        plain(named(Label::PlanReplaces, &[LONG_FILE])),
        muted(named(Label::PlanHosts, &["objects.downloads.example.com", HOST])),
    ];
    run(UPDATE, LONG_NAME, vec![script(LONG_FILE, Some("12.4 MB")), script(TITLE, Some("3.4 MB"))], 0, lines)
}

/// The sheet while its facts load, or failed to.
fn unread(is_failed: bool) -> BottomScreen {
    let (lines, yes) = if is_failed {
        let lines =
            vec![Line::alone(sentence(Label::ErrorSecureFailed), Tone::Bad), muted(sentence(Label::FixRetryLater))];
        (lines, Some(Label::ButtonTryAgain))
    } else {
        (vec![Line::new(text(Label::EmptyLoading), Tone::Muted)], None)
    };
    over(sheet(text(Label::PromptInstallOne), "Lantern Sync 1.2.0", lines, (Label::ButtonCancel, yes)))
}

fn update_all() -> BottomScreen {
    let going = ["Amber Notes", "Birch Radio", "Gearbox Saves", "Kite Browser"];
    let title = language().locale().counted(Label::PromptUpdateMany, going.len());
    let lines = vec![
        warned(named(Label::PlanSystemFiles, &["config.ini"])),
        muted(named(Label::PlanLeftOut, &["Cedar Chat", NAME])),
    ];
    over(sheet(title, &listed(&going, language().locale()), lines, (Label::ButtonCancel, Some(Label::ButtonUpdate))))
}

/// The removal's sheet, confirmed by `yes` if at all.
fn removal(lines: Vec<Line>, yes: Option<Label>) -> BottomScreen {
    let no = if yes.is_some() { Label::ButtonKeep } else { Label::ButtonBack };
    let asked = sheet(text(Label::PromptRemoveApp), APP, sheet_lines(lines), (no, yes));
    over(Prompt { is_dangerous: true, ..asked })
}

fn counted(label: Label, count: usize) -> String {
    language().locale().counted(label, count)
}

fn removes() -> BottomScreen {
    let lines = vec![
        plain(named(Label::PlanDeletes, &[FILE, "lantern.cfg", "theme.bin", "splash.bin", "readme.txt"])),
        muted(text(Label::PromptModsUndo)),
        warned(named(Label::RemovalLeft, &["boot.3dsx"])),
        plain(named(Label::RemovalMoved, &["saves.zip"])),
        muted(counted(Label::RemovalUnlisted, 3)),
    ];
    removal(lines, Some(Label::ButtonRemove))
}

fn removes_for_good() -> BottomScreen {
    let lines = vec![
        plain(named(Label::PlanDeletes, &[FILE, "lantern.cfg"])),
        Line::alone(text(Label::PromptModsForever), Tone::Bad),
    ];
    removal(lines, Some(Label::ButtonDelete))
}

fn removes_a_title() -> BottomScreen {
    removal(vec![warned(language().counted_with(Label::RemovalTitles, 1, &[]))], None)
}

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
    let lines = vec![warned(listed(&["boot.firm", "boot.3dsx"], language().locale())), ends()];
    asks(Label::PromptChangeStart, lines, (Label::ButtonCancel, Label::ButtonContinue), true)
}

fn asks_guarded_system() -> BottomScreen {
    let lines = vec![warned(listed(&["boot.3dsx", "config.ini"], language().locale())), ends()];
    asks(Label::PromptChangeSystem, lines, (Label::ButtonCancel, Label::ButtonContinue), true)
}

fn asks_lost() -> BottomScreen {
    let names = ["textures.bin", "levels.bin", "music.bin", "voices.bin", "movie.bin"];
    let lines = vec![
        plain(listed(&names, language().locale())),
        Line::alone(text(Label::PromptModsForever), Tone::Bad),
        ends(),
    ];
    asks(Label::PromptWithoutUndo, lines, (Label::ButtonCancel, Label::ButtonContinue), true)
}

/// A store's question past the longest a sheet shows.
const WORDS: &str = "Do you want the extra themes too? They take another 24 MB on the SD card.";

fn asks_words() -> BottomScreen {
    let lines = sheet_lines(vec![plain(own(WORDS)), plain(own("You can add them later."))]);
    asks(Label::PromptStoreAsks, lines, (Label::ButtonNo, Label::ButtonYes), false)
}

fn fact(label: Label, value: &str) -> Pair {
    Pair::new(text(label), value)
}

/// Facts over a sheet; a long page names its keys.
fn page(groups: &[FactGroup], cancel: Label) -> TopScreen {
    let is_long = property_rows(groups).len() > PROPERTY_ROWS;
    let scroll = is_long.then(|| Hint::new(vec![Key::Left, Key::Right], text(Label::ControlScroll)));
    let cancel = Hint::new(vec![Key::B], text(cancel));
    TopScreen { hints: [cancel].into_iter().chain(scroll).collect(), ..properties_top(groups, 0) }
}

fn about(more: Vec<Pair>) -> FactGroup {
    let own = vec![fact(Label::GroupApp, APP), fact(Label::ReleaseLatest, "1.2.0")];
    group(Label::GroupHomebrew, own.into_iter().chain(more).collect())
}

fn chosen(name: &str, size: &str) -> Vec<Pair> {
    vec![fact(Label::FactDownload, name), fact(Label::FactSize, size)]
}

const BEFORE: &str = "Close the game first and keep a copy of your saves: the first start converts them.";

/// The page of a script that does `done`.
fn script_page((name, size): (&str, &str), more: Vec<Pair>, done: Vec<Pair>) -> TopScreen {
    let done = done.into_iter().chain([fact(Label::FactHosts, HOST)]).collect();
    let before = group(Label::GroupBefore, vec![fact(Label::FactNote, BEFORE)]);
    let script = more.into_iter().chain(chosen(name, size)).collect();
    page(&[about(script), group(Label::GroupPlan, done), before], Label::ButtonCancel)
}

fn title_page() -> TopScreen {
    script_page((TITLE, "3.4 MB"), Vec::new(), vec![fact(Label::FactInstalls, TITLE)])
}

fn file_page(installed: Option<&str>, done: Label) -> TopScreen {
    let installed = installed.map(|version| fact(Label::ReleaseInstalled, version)).into_iter().collect();
    script_page((FILE, "2.9 MB"), installed, vec![fact(done, PLACE)])
}

fn full_page() -> TopScreen {
    let build = fact(Label::FactBuild, &fill(Label::ValueUnstable, &["nightly"]));
    let more = [chosen(FILE, "2.9 MB"), vec![build]].concat();
    let done = vec![
        fact(Label::FactStartFile, "/boot.3dsx"),
        fact(Label::FactSystemFile, "/luma/config.ini"),
        fact(Label::FactReplaces, "/3ds/lantern/theme.bin"),
        Pair::new(String::new(), "/3ds/lantern/splash.bin"),
        fact(Label::FactWrites, PLACE),
        fact(Label::FactHosts, HOST),
    ];
    page(&[about(more), group(Label::GroupPlan, done)], Label::ButtonCancel)
}

fn refused_page() -> TopScreen {
    let why = vec![
        fact(Label::FactCause, &sentence(Label::ErrorScriptRar)),
        fact(Label::FactAdvice, &sentence(Label::FixReportIfLasts)),
    ];
    let script = vec![fact(Label::FactDownload, "source.rar")];
    page(&[about(script), group(Label::GroupNotOffered, why)], Label::ButtonCancel)
}

fn update_all_page() -> TopScreen {
    let going = ["Amber Notes", "Birch Radio", "Gearbox Saves", "Kite Browser"];
    let going = going.map(|app| Pair::new(own(app), format!("{}.3dsx", app.to_lowercase().replace(' ', "-"))));
    let changed = fact(Label::FactSystemFile, "/luma/config.ini");
    let going = going.into_iter().chain([changed]).collect();
    let left = vec![
        Pair::new(own("Cedar Chat"), text(Label::ValueNeedsChoice)),
        Pair::new(own(NAME), sentence(Label::ErrorRunningAppReplace)),
    ];
    page(&[group(Label::StoreUpdateAll, going), group(Label::GroupLeftOut, left)], Label::ButtonCancel)
}

fn removes_page() -> TopScreen {
    let goes = vec![
        fact(Label::FactDeletes, PLACE),
        Pair::new(String::new(), "/3ds/lantern/lantern.cfg"),
        fact(Label::FactDeletesReplacement, "/3ds/lantern/theme.bin"),
        fact(Label::FactEmptyFolder, "/3ds/lantern"),
    ];
    let moved = fill(Label::JobVersionChange, &["/3ds/lantern/saves.zip", "/backups/saves.zip"]);
    let stays = vec![
        fact(Label::FactStartFile, "/boot.3dsx"),
        fact(Label::FactMoved, &moved),
        fact(Label::FactNotNoted, &counted(Label::CountFiles, 3)),
    ];
    let app = group(Label::GroupHomebrew, vec![fact(Label::GroupApp, APP)]);
    page(&[app, group(Label::GroupGoes, goes), group(Label::GroupStays, stays)], Label::ButtonKeep)
}

/// The app alone, then what `label` heads.
fn removal_page(label: Label, facts: Vec<Pair>, no: Label) -> TopScreen {
    let app = group(Label::GroupHomebrew, vec![fact(Label::GroupApp, APP)]);
    page(&[app, group(label, facts)], no)
}

fn removes_for_good_page() -> TopScreen {
    let files = vec![fact(Label::FactDeletes, PLACE), Pair::new(String::new(), "/3ds/lantern/lantern.cfg")];
    removal_page(Label::GroupGoes, files, Label::ButtonKeep)
}

fn removes_a_title_page() -> TopScreen {
    removal_page(Label::GroupStays, vec![fact(Label::FactTitleId, "000400000EF1E500")], Label::ButtonBack)
}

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
    let starts = vec![fact(Label::FactStartFile, "/boot.firm"), Pair::new(String::new(), "/boot.3dsx")];
    let systems = vec![fact(Label::FactStartFile, "/boot.3dsx"), fact(Label::FactSystemFile, "/luma/config.ini")];
    vec![
        ("store-run", title_page()),
        ("store-run-one", file_page(None, Label::FactWrites)),
        ("store-run-update", file_page(Some("1.1.0"), Label::FactReplaces)),
        ("store-run-full", full_page()),
        ("store-run-refused", refused_page()),
        ("store-run-loading", page(&[about(Vec::new())], Label::ButtonCancel)),
        ("store-update-all", update_all_page()),
        ("store-remove", removes_page()),
        ("store-remove-no-undo", removes_for_good_page()),
        ("store-remove-title", removes_a_title_page()),
        (
            "store-ask-folder",
            asked_page(Label::GroupGoes, vec![fact(Label::FactDeletesFolder, "/3ds/old-lantern")], Label::ButtonKeep),
        ),
        ("store-ask-guarded", asked_page(Label::GroupPlan, starts, Label::ButtonCancel)),
        ("store-ask-guarded-system", asked_page(Label::GroupPlan, systems, Label::ButtonCancel)),
        ("store-ask-lost", lost_page()),
        ("store-ask-words", asked_page(Label::GroupQuestion, words, Label::ButtonNo)),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let fresh = "Lantern Sync 1.2.0";
    let newer = "Lantern Sync 1.1.0 → 1.2.0";
    let mut refused = many();
    refused.swap(1, 5);
    let added = [warned(own("Also in the signed list: Lantern Sync"))].into_iter().chain(file_lines(Label::PlanWrites));
    vec![
        ("store-run", run(INSTALL, fresh, both(), 0, title_lines())),
        ("store-run-one", run(INSTALL, fresh, vec![script(FILE, Some("2.9 MB"))], 0, file_lines(Label::PlanWrites))),
        ("store-run-update", run(UPDATE, newer, both(), 1, file_lines(Label::PlanReplaces))),
        ("store-run-again", run(AGAIN, fresh, both(), 1, file_lines(Label::PlanReplaces))),
        ("store-run-full", run(INSTALL, fresh, vec![script(FILE, Some("2.9 MB"))], 0, full_lines())),
        ("store-run-refused", run(INSTALL, fresh, refused[..3].to_vec(), 1, refusal())),
        ("store-run-many", run(INSTALL, fresh, many(), 3, full_lines())),
        ("store-run-added", run(INSTALL, fresh, both(), 1, added.collect())),
        ("store-run-long", long()),
        ("store-run-loading", unread(false)),
        ("store-run-unread", unread(true)),
        ("store-update-all", update_all()),
        ("store-remove", removes()),
        ("store-remove-no-undo", removes_for_good()),
        ("store-remove-title", removes_a_title()),
        ("store-ask-folder", asks_folder()),
        ("store-ask-guarded", asks_guarded()),
        ("store-ask-guarded-system", asks_guarded_system()),
        ("store-ask-lost", asks_lost()),
        ("store-ask-words", asks_words()),
    ]
}
