//! An app as its row, card and Details show it.

use server::homebrew::standing::Standing as Age;
use server::homebrew::{AiMade, Consoles, Release};
use server::store::homebrew::App;
use server::store::words::licence;
use server::store::{self, SortKey};
use server::time::{self, DateFormat};
use server::title_id;
use server::titles::found::{Installed, Proof, Source};
use server::titles::ready::Readiness;
use ui::Label;
use ui::lang::capitalized;
use ui::model::{FactGroup, Found, Pair, Standing, StoreDetail, StoreRow, Tone};

use super::homebrew::{is_broken, is_recorded};
use crate::language;
use crate::nav::fact_page::{NONE, fact, group};
use crate::nav::titles::release::{in_full, latest};

/// The newest version's day; empty when unknown.
fn day(release: &Release, date: DateFormat) -> String {
    time::parse_day(&release.released).map_or_default(|seconds| language::date(seconds, date))
}

/// Such as "3,120"; empty when the store counts none.
fn stars(release: &Release) -> String {
    release.stars.map_or_default(|count| language::count(count.into()))
}

fn standing(app: &App) -> Standing {
    match (app.standing, app.found.and_then(|found| found.readiness)) {
        (_, Some(Readiness::NoTitle)) => return Standing::NoTitle,
        (_, Some(Readiness::NoFiles)) => return Standing::NoFiles,
        _ => {}
    }
    match app.standing {
        store::Standing::Absent => Standing::Absent,
        store::Standing::New => Standing::New,
        store::Standing::Installed | store::Standing::Ahead => Standing::Installed,
        store::Standing::Update => Standing::Update,
        store::Standing::Unknown => Standing::Unknown,
    }
}

/// The row's name, mark, version, and its day or stars.
pub fn row(app: App, sort: SortKey, date: DateFormat) -> StoreRow {
    let detail = match sort {
        SortKey::Stars => stars(app.release),
        _ => day(app.release, date),
    };
    StoreRow {
        name: app.release.name.clone(),
        standing: standing(&app),
        is_starred: sort == SortKey::Stars && app.release.stars.is_some(),
        detail,
        version: latest(app.release).unwrap_or_default(),
        ..StoreRow::default()
    }
}

/// Where an app is installed: its title, else its file.
fn place(installed: &Installed) -> Option<Found> {
    let title = installed.proofs.iter().find_map(|proof| match proof {
        Proof::Title(id) => Some(Found::Title(title_id::hex(*id).to_string())),
        Proof::Running | Proof::Scanned(_) | Proof::Path(_) => None,
    });
    let file = || {
        installed.proofs.iter().find_map(|proof| match proof {
            Proof::Scanned(path) | Proof::Path(path) => Some(Found::File(path.clone())),
            Proof::Title(_) | Proof::Running => None,
        })
    };
    title.or_else(file)
}

pub fn detail(app: App, date: DateFormat) -> StoreDetail {
    let App { release, found, .. } = app;
    let is_newest =
        app.standing == store::Standing::Installed && found.is_some_and(|found| found.standing == Age::Current);
    StoreDetail {
        name: release.name.clone(),
        author: release.author.clone(),
        licence: licence(&release.licence),
        stars: stars(release),
        categories: release.categories.iter().map(|name| capitalized(name)).collect(),
        version: latest(release).unwrap_or_default(),
        installed: found.and_then(|found| found.version.as_deref()).map_or_default(in_full),
        is_recorded: found.is_some_and(is_recorded),
        // Missing files are read, whatever tells the version.
        is_standing_recorded: found.is_some_and(|found| found.judge == Source::Record) && !is_broken(&app),
        is_newest,
        day: day(release, date),
        description: release.description.clone(),
        standing: standing(&app),
        found: found.and_then(place),
        doing: None,
        icon: None,
    }
}

/// A fact; a dash where the table leaves it empty.
pub fn known(label: Label, value: &str) -> Pair {
    fact(label, if value.is_empty() { NONE } else { value })
}

fn categories(app: &StoreDetail) -> Pair {
    known(Label::FactCategories, &language::current().join(Label::ListPair, &app.categories))
}

fn described(app: &StoreDetail) -> Option<Pair> {
    (!app.description.is_empty()).then(|| fact(Label::FactAbout, app.description.as_str()))
}

/// The installed version; none when nothing tells it.
pub fn installed(version: &str, is_recorded: bool) -> Option<Pair> {
    (!version.is_empty()).then(|| fact(Label::ReleaseInstalled, marked(version, is_recorded)))
}

/// `value`, and that KGB's record tells it if `is_recorded`.
fn marked(value: &str, is_recorded: bool) -> String {
    let record = language::text(Label::ReleaseRecorded);
    if is_recorded { language::fill(Label::DetailPair, &[value, record]) } else { value.into() }
}

fn releases(app: &StoreDetail) -> impl Iterator<Item = Pair> {
    let installed = installed(&app.installed, app.is_recorded);
    let latest = known(Label::ReleaseLatest, &app.version);
    [latest].into_iter().chain(installed).chain([known(Label::ReleaseReleased, &app.day)])
}

/// `group` with the version to update to standing out.
fn newer(app: &StoreDetail, group: FactGroup) -> FactGroup {
    if app.standing != Standing::Update {
        return group;
    }
    let names = [Label::ReleaseLatest, Label::ReleaseReleased].map(language::text);
    let facts = group.facts.iter().enumerate().filter(|(_, fact)| names.contains(&fact.label.as_str()));
    let toned = facts.map(|(at, _)| (at, Tone::Good)).collect();
    FactGroup { toned, ..group }
}

/// How the app stands on this console.
fn here(app: &StoreDetail) -> FactGroup {
    let found = app.found.as_ref().map(|found| match found {
        Found::Title(id) => fact(Label::FactTitleId, id.as_str()),
        Found::File(path) => fact(Label::FactFile, path.as_str()),
    });
    let standing = || marked(language::text(app.standing.label()), app.is_standing_recorded);
    let status = fact(Label::FactStatus, app.doing.as_ref().map_or_else(standing, |doing| doing.text.clone()));
    group(Label::GroupHere, [status].into_iter().chain(found).collect())
}

/// What an app tells beside its row.
pub struct More {
    pub notes: FactGroup,
    pub before: Option<FactGroup>,
    pub wiki: Option<Pair>,
}

/// What `release` is made for, and whether by an AI.
pub fn made(release: &Release) -> Vec<Pair> {
    let consoles = match release.consoles {
        Consoles::Unknown => String::new(),
        Consoles::ThreeDs => "3DS".into(),
        Consoles::Ds => "DS".into(),
        Consoles::Both => language::current().join(Label::ListPair, &["3DS", "DS"]),
    };
    let ai = match release.ai_made {
        AiMade::Unknown => String::new(),
        AiMade::No => language::string(Label::ValueAiNo),
        AiMade::Minor => language::string(Label::ValueAiMinor),
        AiMade::Yes => language::string(Label::ValueAiYes),
    };
    vec![known(Label::FactMadeFor, &consoles), known(Label::FactAiMade, &ai)]
}

/// The app's own `facts`, then what its store advises.
fn about(app: &StoreDetail, mut facts: Vec<Pair>, wiki: Option<Pair>, before: Option<FactGroup>) -> Vec<FactGroup> {
    facts.extend(described(app));
    facts.extend(wiki);
    let mut found = vec![newer(app, group(Label::GroupApp, facts))];
    found.extend(before);
    found
}

/// The app, its releases with their notes, this console.
pub fn groups(app: &StoreDetail, made: Vec<Pair>, More { notes, before, wiki }: More) -> Vec<FactGroup> {
    let mut facts = vec![
        known(Label::FactAuthor, &app.author),
        known(Label::FactLicence, &app.licence),
        known(Label::FactStars, &app.stars),
        categories(app),
    ];
    facts.extend(made);
    let mut found = about(app, facts, wiki, before);
    let releases = newer(app, group(Label::GroupHomebrew, releases(app).collect()));
    // An update is read for what it changes.
    if app.standing == Standing::Update {
        found.splice(..0, [releases, notes]);
        found.push(here(app));
    } else {
        found.extend([releases, here(app), notes]);
    }
    found
}

/// The same for an app of the added store `from`.
pub fn groups_from(app: &StoreDetail, more: More, from: FactGroup, twin: Option<&str>) -> Vec<FactGroup> {
    let More { notes, before, wiki } = more;
    let mut facts = vec![known(Label::FactAuthor, &app.author), categories(app)];
    facts.extend(releases(app));
    facts.extend(twin.map(|twin| fact(Label::FactTwin, twin)));
    let mut found = about(app, facts, wiki, before);
    if app.standing == Standing::Update {
        found.splice(..0, [notes, from]);
        found.push(here(app));
    } else {
        found.insert(0, from);
        found.extend([here(app), notes]);
    }
    found
}
