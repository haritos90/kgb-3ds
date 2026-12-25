//! The Store's sheets before a run or a removal.

use ui::lang::Label;
use ui::lang::app::NAME;
use ui::model::{
    BottomScreen, CONFIRM_KEY, Choice, Command, FactGroup, Hint, Key, Line, PICK_KEY, Pair, Prompt, StoreDetail,
    StoreFilter, StoreItem, StoreSection, Tone, TopScreen,
};
use ui::screens::{PROPERTY_ROWS, listed, naming, naming_all, pick_lines, property_rows, sheet_lines};

use super::super::title_pages::{group, properties_top};
use super::super::{capital, fill, language, own, text};
use super::{apps, panel};

pub const APP: &str = "Lantern Sync";
const TITLE: &str = "lantern-sync.cia";
pub const FILE: &str = "lantern-sync.3dsx";
const PLACE: &str = "/3ds/lantern/lantern-sync.3dsx";
const HOST: &str = "github.com";

pub fn plain(line: String) -> Line {
    Line::alone(line, Tone::Plain)
}

pub fn muted(line: String) -> Line {
    Line::alone(line, Tone::Muted)
}

pub fn warned(line: String) -> Line {
    Line::alone(line, Tone::Warn)
}

/// What goes for good.
pub fn red(line: String) -> Line {
    Line::alone(line, Tone::Bad)
}

/// The line `label` naming all of `names`.
fn named(label: Label, names: &[&str]) -> String {
    naming(label, names, names.len(), language().locale())
}

/// The warning `label` naming all of `names`, however many rows.
fn warned_of(label: Label, names: &[&str]) -> Line {
    warned(naming_all(label, names, language()))
}

/// A script's row with its size; none when refused.
pub fn script(name: &str, size: Option<&str>) -> Choice {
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
pub fn sheet(title: String, name: &str, lines: Vec<Line>, (no, yes): (Label, Option<Label>)) -> Prompt {
    let asked = Prompt::question(title, own(name), lines, (text(no), String::new()), false);
    Prompt { confirm: yes.map(|yes| Command::new(CONFIRM_KEY, text(yes))), ..asked }
}

/// The sheet over `scripts`, the pad on `at`.
pub fn picks((title, yes): (Label, Label), name: &str, scripts: Vec<Choice>, at: usize, lines: Vec<Line>) -> Prompt {
    let mut choices = scripts;
    choices[at].is_on = true;
    let yes = choices[at].is_enabled.then_some(yes);
    let lines = pick_lines(choices.len(), lines, language());
    let asked = sheet(text(title), name, lines, (Label::ButtonCancel, yes));
    Prompt { choices, cursor: at, ..asked }
}

/// The same sheet over the app's card.
fn run(asked: (Label, Label), name: &str, scripts: Vec<Choice>, at: usize, lines: Vec<Line>) -> BottomScreen {
    over(picks(asked, name, scripts, at, lines))
}

pub const INSTALL: (Label, Label) = (Label::PromptInstallOne, Label::ButtonInstall);
const UPDATE: (Label, Label) = (Label::PromptUpdateOne, Label::ButtonUpdate);
const AGAIN: (Label, Label) = (Label::PromptInstallAgain, Label::ButtonInstall);

/// `prompt` over the app's card.
pub fn over(prompt: Prompt) -> BottomScreen {
    let card = StoreItem::App(StoreDetail { name: own(APP), version: own("1.2.0"), ..apps::plain_card() });
    BottomScreen {
        prompt: Some(prompt.into()),
        ..panel((StoreSection::Homebrew, StoreFilter::All), Some(card), "125 of 410")
    }
}

fn both() -> Vec<Choice> {
    vec![script(TITLE, Some("3.4 MB")), script(FILE, Some("2.9 MB"))]
}

/// An archive over the app's folder, which no store placed.
fn unplaced(has_undo: bool) -> BottomScreen {
    let folder = named(Label::PlanUnplaced, &["lantern"]);
    let lines = vec![
        if has_undo { warned(folder) } else { red(folder) },
        if has_undo { muted(counted(Label::PromptModsUndo, 2)) } else { red(counted(Label::PromptModsForever, 2)) },
        muted(named(Label::PlanHosts, &[HOST])),
    ];
    run((Label::PromptUpdateOne, Label::ButtonReplace), "Lantern Sync 1.1.0 → 1.2.0", vec![archive()], 0, lines)
}

fn archive() -> Choice {
    script("lantern-sync.7z", Some("41.6 MB"))
}

fn unplaced_page(has_undo: bool) -> TopScreen {
    let mut about_it = vec![fact(Label::ReleaseInstalled, "1.1.0")];
    about_it.extend(chosen("lantern-sync.7z", "41.6 MB"));
    let done =
        vec![fact(Label::FactUnplaced, "/lantern"), fact(Label::FactUnpacks, "/lantern"), fact(Label::FactHosts, HOST)];
    let (tone, fate) =
        if has_undo { (Tone::Warn, Label::PromptModsUndo) } else { (Tone::Bad, Label::PromptModsForever) };
    let done = FactGroup { toned: vec![(0, tone)], ..group(Label::GroupPlan, done) };
    let lines = vec![fill(Label::NoteUnplaced, &[APP]), counted(fate, 2)];
    let there = FactGroup { lines, ..group(Label::GroupUnplaced, Vec::new()) };
    page(&[about(about_it), there, done], Label::ButtonCancel)
}

fn title_lines() -> Vec<Line> {
    vec![plain(named(Label::PlanInstalls, &[TITLE])), muted(named(Label::PlanHosts, &[HOST]))]
}

fn file_lines(label: Label) -> Vec<Line> {
    vec![plain(named(label, &[FILE])), muted(named(Label::PlanHosts, &[HOST]))]
}

/// The cause alone; three rows leave the advice no room.
fn refusal() -> Vec<Line> {
    vec![Line::alone(capital(Label::ErrorScriptRar), Tone::Bad)]
}

/// Every kind of change on one card.
fn full_lines() -> Vec<Line> {
    vec![
        warned_of(Label::PlanStartFiles, &["boot.3dsx"]),
        warned_of(Label::PlanSystemFiles, &["config.ini"]),
        plain(named(Label::PlanReplaces, &["theme.bin", "splash.bin", "readme.txt", "licence.txt"])),
        plain(named(Label::PlanWrites, &[FILE])),
        muted(named(Label::PlanHosts, &[HOST])),
    ]
}

/// A script that deletes, with more to say than fits.
fn deleting_lines() -> Vec<Line> {
    vec![
        red(named(Label::PlanDeletesStart, &["boot.firm"])),
        warned_of(Label::PlanStartFiles, &["boot.3dsx", "GodMode9.firm"]),
        red(named(Label::PlanDeletes, &["notes.txt"])),
        red(named(Label::PlanRemoves, &["old-lantern"])),
        red(named(Label::PlanLoses, &["theme.bin"])),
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

/// An installed app's script, its place left as it is, and what goes with either.
fn add_ons() -> BottomScreen {
    let row = |(name, size, is_on): (&str, &str, bool)| Choice { is_on, key: None, ..script(name, Some(size)) };
    let extras = [
        ("Extra music", "12.0 MB", true),
        ("Night theme", "1.4 MB", false),
        ("Level pack (Full)", "96.2 MB", true),
        ("Level pack (Small)", "18.0 MB", false),
        ("Screenshots", "3.1 MB", false),
    ];
    let own = [script(FILE, Some("2.9 MB")), script(&text(Label::ValueAddOnsOnly), Some(""))];
    let mut choices: Vec<Choice> = own.into_iter().chain(extras.map(row)).collect();
    choices[1].is_on = true;
    let lines =
        vec![plain(named(Label::PlanWrites, &["music.bin", "levels.bin"])), muted(named(Label::PlanHosts, &[HOST]))];
    let lines = pick_lines(choices.len(), lines, language());
    let yes = (Label::ButtonCancel, Some(Label::ButtonInstall));
    over(Prompt { choices, cursor: 2, ..sheet(text(Label::PromptInstallAddOns), APP, lines, yes) })
}

fn add_ons_page() -> TopScreen {
    let scripts = vec![
        fact(Label::ReleaseInstalled, "1.2.0"),
        fact(Label::FactDownload, "[Add-on] Extra music · 12.0 MB"),
        Pair::new(String::new(), "[Add-on] Level pack (Full) · 96.2 MB"),
    ];
    let done = vec![
        fact(Label::FactWrites, "/3ds/lantern/music.bin"),
        Pair::new(String::new(), "/3ds/lantern/levels.bin"),
        fact(Label::FactHosts, HOST),
    ];
    page(&[about(scripts), group(Label::GroupPlan, done)], Label::ButtonCancel)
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
            vec![Line::alone(capital(Label::ErrorSecureFailed), Tone::Bad), muted(capital(Label::FixRetryLater))];
        (lines, Some(Label::ButtonTryAgain))
    } else {
        (vec![Line::new(text(Label::EmptyLoading), Tone::Muted)], None)
    };
    over(sheet(text(Label::PromptInstallOne), "Lantern Sync 1.2.0", lines, (Label::ButtonCancel, yes)))
}

const GOING: [&str; 4] = ["Amber Notes", "Birch Radio", "Gearbox Saves", "Kite Browser"];

/// Update all over `GOING`, confirmed by `yes`.
fn update_many(lines: Vec<Line>, yes: Label) -> BottomScreen {
    let title = language().locale().counted(Label::PromptUpdateMany, GOING.len());
    over(sheet(title, &listed(&GOING, language().locale()), lines, (Label::ButtonCancel, Some(yes))))
}

fn update_all() -> BottomScreen {
    let left = muted(named(Label::PlanLeftOut, &["Cedar Chat", NAME]));
    update_many(vec![warned_of(Label::PlanSystemFiles, &["config.ini"]), left], Label::ButtonUpdate)
}

/// Some of them were placed by hand.
fn update_all_by_hand() -> BottomScreen {
    let replaced = plain(named(Label::PlanReplaces, &["amber-notes.3dsx", "amber-notes.smdh", "kite-browser.3dsx"]));
    update_many(vec![replaced, muted(named(Label::PlanLeftOut, &["Cedar Chat"]))], Label::ButtonUpdate)
}

fn update_all_unread() -> BottomScreen {
    let cause = Line::alone(capital(Label::ErrorSecureFailed), Tone::Bad);
    update_many(vec![cause, muted(capital(Label::FixRetryLater))], Label::ButtonTryAgain)
}

/// Apps left out, and each one's reason.
fn left_out() -> [(&'static str, String); 5] {
    [
        ("Cedar Chat", text(Label::ValueNeedsChoice)),
        ("Dune Notes", text(Label::ValueReadNote)),
        ("Ember Maps", text(Label::ValueTakesOthers)),
        ("Fig Reader", text(Label::ValueOtherForm)),
        ("Harbor Chat", fill(Label::ValueSharesWith, &["Cedar Chat"])),
    ]
}

fn update_none() -> BottomScreen {
    let left = named(Label::PlanLeftOut, &left_out().map(|(app, _)| app));
    let above = muted(text(Label::PlanGoesOn));
    over(sheet(text(Label::PromptUpdateNone), &left, vec![above], (Label::ButtonBack, None)))
}

/// The removal's sheet, confirmed by `yes` if at all.
fn removal(lines: Vec<Line>, yes: Option<Label>) -> BottomScreen {
    let no = if yes.is_some() { Label::ButtonKeep } else { Label::ButtonBack };
    let asked = sheet(text(Label::PromptRemoveApp), APP, sheet_lines(lines, language()), (no, yes));
    over(Prompt { is_dangerous: true, ..asked })
}

pub fn counted(label: Label, count: usize) -> String {
    language().locale().counted(label, count)
}

fn removes() -> BottomScreen {
    let lines = vec![
        plain(named(Label::PlanDeletes, &[FILE, "lantern.cfg", "theme.bin", "splash.bin", "readme.txt"])),
        muted(counted(Label::PromptModsUndo, 5)),
        warned(named(Label::RemovalLeft, &["boot.3dsx"])),
        plain(named(Label::RemovalMoved, &["saves.zip"])),
        muted(counted(Label::RemovalUnlisted, 3)),
    ];
    removal(lines, Some(Label::ButtonRemove))
}

fn removes_for_good() -> BottomScreen {
    let lines = vec![
        plain(named(Label::PlanDeletes, &[FILE, "lantern.cfg"])),
        Line::alone(counted(Label::PromptModsForever, 2), Tone::Bad),
    ];
    removal(lines, Some(Label::ButtonDelete))
}

fn removes_a_title() -> BottomScreen {
    removal(vec![warned(language().counted_with(Label::RemovalTitles, 1, &[]))], None)
}

fn removes_but_changed() -> BottomScreen {
    let lines = vec![
        plain(named(Label::PlanDeletes, &[FILE])),
        muted(counted(Label::PromptModsUndo, 1)),
        plain(named(Label::RemovalChanged, &["lantern.cfg"])),
    ];
    removal(lines, Some(Label::ButtonRemove))
}

fn removes_but_shared() -> BottomScreen {
    let lines = vec![
        plain(named(Label::PlanDeletes, &[FILE])),
        muted(counted(Label::PromptModsUndo, 1)),
        plain(named(Label::RemovalShared, &["glow.3gx"])),
    ];
    removal(lines, Some(Label::ButtonRemove))
}

fn removes_nothing() -> BottomScreen {
    removal(vec![warned(named(Label::RemovalLeft, &["boot.3dsx"]))], None)
}

pub fn fact(label: Label, value: &str) -> Pair {
    Pair::new(text(label), value)
}

/// Facts over a sheet; a long page names its keys.
pub fn page(groups: &[FactGroup], cancel: Label) -> TopScreen {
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
    let done = FactGroup { toned: vec![(0, Tone::Warn), (1, Tone::Warn)], ..group(Label::GroupPlan, done) };
    page(&[about(more), done], Label::ButtonCancel)
}

fn refused_page() -> TopScreen {
    let why = vec![
        fact(Label::FactCause, &capital(Label::ErrorScriptRar)),
        fact(Label::FactAdvice, &capital(Label::FixReportIfLasts)),
    ];
    let script = vec![fact(Label::FactDownload, "source.rar")];
    page(&[about(script), group(Label::GroupNotOffered, why)], Label::ButtonCancel)
}

fn update_all_page() -> TopScreen {
    let going = GOING.map(|app| Pair::new(own(app), format!("{}.3dsx", app.to_lowercase().replace(' ', "-"))));
    let changed = fact(Label::FactSystemFile, "/luma/config.ini");
    let going: Vec<Pair> = going.into_iter().chain([changed]).collect();
    let toned = vec![(going.len() - 1, Tone::Warn)];
    let going = FactGroup { toned, ..group(Label::StoreUpdateAll, going) };
    let left = vec![
        Pair::new(own("Cedar Chat"), text(Label::ValueNeedsChoice)),
        Pair::new(own(NAME), capital(Label::ErrorRunningAppReplace)),
    ];
    page(&[going, group(Label::GroupLeftOut, left)], Label::ButtonCancel)
}

fn update_all_by_hand_page() -> TopScreen {
    let script = |app: &str| Pair::new(own(app), format!("{}.3dsx", app.to_lowercase().replace(' ', "-")));
    let going = vec![
        script(GOING[0]),
        fact(Label::FactReplaces, "/3ds/amber-notes/amber-notes.3dsx"),
        Pair::new(String::new(), "/3ds/amber-notes/amber-notes.smdh"),
        script(GOING[1]),
        script(GOING[2]),
        script(GOING[3]),
        fact(Label::FactReplaces, "/3ds/kite-browser.3dsx"),
    ];
    let left = vec![Pair::new(own("Cedar Chat"), text(Label::ValueTakesOthers))];
    page(&[group(Label::StoreUpdateAll, going), group(Label::GroupLeftOut, left)], Label::ButtonCancel)
}

fn deleting_page() -> TopScreen {
    let done = vec![
        fact(Label::FactDeletesStart, "/boot.firm"),
        fact(Label::FactStartFile, "/boot.3dsx"),
        Pair::new(String::new(), "/luma/payloads/GodMode9.firm"),
        fact(Label::FactDeletes, "/3ds/notes.txt"),
        fact(Label::FactDeletesFolder, "/3ds/old-lantern"),
        fact(Label::FactLoses, "/3ds/lantern/theme.bin"),
        fact(Label::FactWrites, PLACE),
        fact(Label::FactHosts, HOST),
    ];
    let tones = [Tone::Bad, Tone::Warn, Tone::Warn, Tone::Bad, Tone::Bad, Tone::Bad];
    let done = FactGroup { toned: tones.into_iter().enumerate().collect(), ..group(Label::GroupPlan, done) };
    page(&[about(chosen(FILE, "2.9 MB")), done], Label::ButtonCancel)
}

fn update_none_page() -> TopScreen {
    let left = left_out().map(|(app, why)| Pair::new(own(app), why)).to_vec();
    page(&[group(Label::GroupLeftOut, left)], Label::ButtonBack)
}

fn update_all_unread_page() -> TopScreen {
    let left = GOING.map(|app| Pair::new(own(app), capital(Label::ErrorSecureFailed))).to_vec();
    page(&[group(Label::GroupLeftOut, left)], Label::ButtonCancel)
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

fn removes_but_changed_page() -> TopScreen {
    let app = group(Label::GroupHomebrew, vec![fact(Label::GroupApp, APP)]);
    let stays = group(Label::GroupStays, vec![fact(Label::FactFile, "/3ds/lantern/lantern.cfg")]);
    page(&[app, group(Label::GroupGoes, vec![fact(Label::FactDeletes, PLACE)]), stays], Label::ButtonKeep)
}

fn removes_but_shared_page() -> TopScreen {
    let app = group(Label::GroupHomebrew, vec![fact(Label::GroupApp, APP)]);
    let stays = group(Label::GroupStays, vec![fact(Label::GroupApp, "Lantern Glow · /luma/plugins/glow.3gx")]);
    page(&[app, group(Label::GroupGoes, vec![fact(Label::FactDeletes, PLACE)]), stays], Label::ButtonKeep)
}

fn removes_nothing_page() -> TopScreen {
    removal_page(Label::GroupStays, vec![fact(Label::FactStartFile, "/boot.3dsx")], Label::ButtonBack)
}

fn removes_a_title_page() -> TopScreen {
    removal_page(Label::GroupStays, vec![fact(Label::FactTitleId, "000400000EF1E500")], Label::ButtonBack)
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("store-run", title_page()),
        ("store-run-one", file_page(None, Label::FactWrites)),
        ("store-run-update", file_page(Some("1.1.0"), Label::FactReplaces)),
        ("store-run-full", full_page()),
        ("store-run-deletes", deleting_page()),
        ("store-run-refused", refused_page()),
        ("store-run-add-ons", add_ons_page()),
        ("store-run-unplaced", unplaced_page(true)),
        ("store-run-unplaced-lost", unplaced_page(false)),
        ("store-run-loading", page(&[about(Vec::new())], Label::ButtonCancel)),
        ("store-update-all", update_all_page()),
        ("store-update-all-by-hand", update_all_by_hand_page()),
        ("store-update-all-none", update_none_page()),
        ("store-update-all-unread", update_all_unread_page()),
        ("store-remove", removes_page()),
        ("store-remove-no-undo", removes_for_good_page()),
        ("store-remove-changed", removes_but_changed_page()),
        ("store-remove-shared", removes_but_shared_page()),
        ("store-remove-title", removes_a_title_page()),
        ("store-remove-stays", removes_nothing_page()),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let fresh = "Lantern Sync 1.2.0";
    let newer = "Lantern Sync 1.1.0 → 1.2.0";
    let mut refused = many();
    refused.swap(1, 5);
    vec![
        ("store-run", run(INSTALL, fresh, both(), 0, title_lines())),
        ("store-run-one", run(INSTALL, fresh, vec![script(FILE, Some("2.9 MB"))], 0, file_lines(Label::PlanWrites))),
        ("store-run-update", run(UPDATE, newer, both(), 1, file_lines(Label::PlanReplaces))),
        ("store-run-again", run(AGAIN, fresh, both(), 1, file_lines(Label::PlanReplaces))),
        ("store-run-full", run(INSTALL, fresh, vec![script(FILE, Some("2.9 MB"))], 0, full_lines())),
        ("store-run-deletes", run(INSTALL, fresh, vec![script(FILE, Some("2.9 MB"))], 0, deleting_lines())),
        ("store-run-refused", run(INSTALL, fresh, refused[..3].to_vec(), 1, refusal())),
        ("store-run-many", run(INSTALL, fresh, many(), 3, full_lines())),
        ("store-run-add-ons", add_ons()),
        ("store-run-unplaced", unplaced(true)),
        ("store-run-unplaced-lost", unplaced(false)),
        ("store-run-long", long()),
        ("store-run-loading", unread(false)),
        ("store-run-unread", unread(true)),
        ("store-update-all", update_all()),
        ("store-update-all-by-hand", update_all_by_hand()),
        ("store-update-all-none", update_none()),
        ("store-update-all-unread", update_all_unread()),
        ("store-remove", removes()),
        ("store-remove-no-undo", removes_for_good()),
        ("store-remove-changed", removes_but_changed()),
        ("store-remove-shared", removes_but_shared()),
        ("store-remove-title", removes_a_title()),
        ("store-remove-stays", removes_nothing()),
    ]
}
