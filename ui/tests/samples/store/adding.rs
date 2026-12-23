//! What adding, removing and installing from a store ask.

use ui::lang::Label;
use ui::model::{BottomScreen, Choice, FactGroup, Focus, Hint, Key, Line, Pair, Prompt, Tone, TopScreen};
use ui::screens::address_lines;

use super::super::title_pages::group;
use super::super::{fill, own, text};
use super::added::{self, ADDRESS, STORE, TWIN, sentence};
use super::apps::{self, Sort};
use super::sheets::{INSTALL, counted, fact, muted, page, picks, plain, script, sheet, warned};

const FILE: &str = "lantern-sync.3dsx";
/// A file in somebody's repository, whose name the path tells.
const RAW: &str = "raw.example.com/mira-alder/harbor-shelf/main/stores/harbor-shelf.unistore";
const LONG: &str = "raw.example.com/mira-alder/harbor-shelf-of-small-programs/refs/heads/main/stores/\
                    2026/for-the-whole-family/of-consoles/harbor-shelf-of-small-programs.unistore?…";
const FILES_HOST: &str = "files.example.com";
const START_UP: &str = "start-up.firm";
/// The app and its version, as a question names them.
const NAMED: &str = "Lantern Sync 1.3.0";

/// `prompt` over the page Add a store was chosen on.
fn over_sections(prompt: Prompt, added: usize) -> BottomScreen {
    BottomScreen { prompt: Some(prompt.into()), ..added::sections_adding(added) }
}

/// `prompt` over the app's card in the store.
fn over_card(prompt: Prompt) -> BottomScreen {
    BottomScreen { prompt: Some(prompt.into()), ..added::twin_panel() }
}

/// What a store is, then two ways to add one.
fn chooser() -> Prompt {
    let way = |key: Key, label: Label| Choice {
        label: text(label),
        value: String::new(),
        tone: Tone::Plain,
        is_on: false,
        is_enabled: true,
        key: Some(key),
    };
    let lines = vec![muted(text(Label::AddStoreAuthor))];
    let choices = vec![way(Key::A, Label::ButtonScanCode), way(Key::Y, Label::ButtonTypeLink)];
    Prompt { choices, ..sheet(text(Label::PromptAddStore), "", lines, (Label::ButtonCancel, None)) }
}

/// The link's address, in as many rows as it needs.
fn question(address: &str) -> Prompt {
    let lines = address_lines(address);
    sheet(text(Label::PromptAddThis), "", lines, (Label::ButtonCancel, Some(Label::ButtonAdd)))
}

/// A link refused before anything was fetched.
fn refused(link: &str, lines: Vec<Line>) -> Prompt {
    sheet(text(Label::PromptCannotAdd), link, lines, (Label::ButtonBack, None))
}

fn forget() -> BottomScreen {
    let lines = vec![
        plain(text(Label::ForgetList)),
        warned(counted(Label::ForgetInstalls, 1)),
        plain(counted(Label::ForgetApps, 5)),
    ];
    let asked = sheet(text(Label::PromptForgetStore), STORE, lines, (Label::ButtonKeep, Some(Label::ButtonRemove)));
    over_card(Prompt { is_dangerous: true, ..asked })
}

fn store_group(facts: Vec<Pair>) -> FactGroup {
    FactGroup { heading: own(STORE), ..group(Label::GroupHomebrew, facts) }
}

/// Names what goes and what stays.
fn forget_page() -> TopScreen {
    let goes = vec![fact(Label::JobQueued, "Night Ferry")];
    let stays = [
        ("Ember Player", "4.2.0"),
        ("Harbor Chat", "2.0.1"),
        ("Moth Radio", "0.8.2"),
        ("Quill Reader", "1.1.0"),
        ("Tide Clock", "0.5.3"),
    ];
    let stays = stays.map(|(name, version)| Pair::new(name, version)).into();
    let from = store_group(vec![fact(Label::FactAuthor, "Mira Alder"), fact(Label::DiagAddress, ADDRESS)]);
    page(&[from, group(Label::GroupGoes, goes), group(Label::GroupStays, stays)], Label::ButtonKeep)
}

/// The install of an app, `first` said first.
fn install(first: Vec<Line>) -> BottomScreen {
    let rest = [plain(fill(Label::PlanWrites, &[FILE])), muted(fill(Label::PlanHosts, &[FILES_HOST]))];
    let lines = first.into_iter().chain(rest).collect();
    over_card(picks(INSTALL, NAMED, vec![script(FILE, Some("2.9 MB"))], 0, lines))
}

fn from_store() -> Line {
    plain(fill(Label::PlanUpdatesFrom, &[STORE]))
}

/// The app and its download `file`, `more` between them.
fn app_group(more: Option<Pair>, file: &str) -> FactGroup {
    let app = [fact(Label::GroupApp, TWIN), fact(Label::ReleaseLatest, "1.3.0")];
    store_group(app.into_iter().chain(more).chain([fact(Label::FactDownload, file)]).collect())
}

/// The page over the install's question.
fn install_page(twin: Option<Pair>, shared: Option<Pair>) -> TopScreen {
    let writes = fact(Label::FactWrites, "/3ds/lantern-sync/lantern-sync.3dsx");
    let does = [writes].into_iter().chain(shared).chain([fact(Label::FactHosts, FILES_HOST)]).collect();
    page(&[app_group(twin, FILE), group(Label::GroupPlan, does)], Label::ButtonCancel)
}

fn unsigned_page() -> TopScreen {
    let why = vec![
        fact(Label::FactCause, &sentence(Label::ErrorScriptUnsigned)),
        fact(Label::FactAdvice, &sentence(Label::FixSignedStore)),
    ];
    page(&[app_group(None, START_UP), group(Label::GroupNotOffered, why)], Label::ButtonCancel)
}

/// A script only the signed store may run.
fn unsigned() -> BottomScreen {
    let scripts = vec![script(FILE, Some("2.9 MB")), script(START_UP, None)];
    let lines = vec![Line::alone(sentence(Label::ErrorScriptUnsigned), Tone::Bad)];
    over_card(picks(INSTALL, NAMED, scripts, 1, lines))
}

/// The list under a question, its `keys` below.
fn asking(keys: &[(Key, Label)]) -> TopScreen {
    let hints = keys.iter().map(|(key, label)| Hint::new(vec![*key], text(*label))).collect();
    TopScreen { hints, ..apps::list(Sort::Name, 4).under(Focus::List) }
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let shared = fact(Label::GroupApp, "Ember Player · /3ds/ember/skin.bin");
    vec![
        ("store-add", asking(&[(Key::B, Label::ButtonCancel), (Key::A, Label::ButtonSelect)])),
        ("store-add-question", asking(&[(Key::B, Label::ButtonCancel)])),
        ("store-add-refused", asking(&[(Key::B, Label::ButtonBack)])),
        ("store-forget", forget_page()),
        ("store-run-added", install_page(Some(fact(Label::FactTwin, TWIN)), None)),
        ("store-run-added-file", install_page(None, Some(shared))),
        ("store-run-added-unsigned", unsigned_page()),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let said = |label| vec![plain(sentence(label))];
    let http = vec![plain(sentence(Label::ErrorNotEncrypted)), muted(sentence(Label::FixUseHttps))];
    let listed = address_lines(RAW).into_iter().chain(said(Label::ErrorStoreListed)).collect();
    let twin = warned(fill(Label::PlanTwin, &[TWIN]));
    let shares = warned(fill(Label::ValueSharesWith, &["Ember Player"]));
    vec![
        ("store-add", over_sections(chooser(), 0)),
        ("store-add-question", over_sections(question(ADDRESS), 0)),
        ("store-add-question-raw", over_sections(question(RAW), 0)),
        ("store-add-question-long", over_sections(question(LONG), 0)),
        ("store-add-refused-http", over_sections(refused("http://apps.example.com/shelf.unistore", http), 0)),
        ("store-add-refused-listed", over_sections(refused(STORE, listed), 2)),
        (
            "store-add-refused-covered",
            over_sections(refused("db.example.com/homebrew.unistore", said(Label::ErrorStoreCovered)), 0),
        ),
        ("store-forget", forget()),
        ("store-run-added", install(vec![twin, from_store()])),
        ("store-run-added-file", install(vec![shares, from_store()])),
        ("store-run-added-unsigned", unsigned()),
    ]
}
