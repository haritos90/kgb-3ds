//! The Store's sections, a window of rows per answer.

use std::borrow::Cow;
use std::sync::Arc;
use std::time::Instant;

use lang::Language;

use crate::catalog::{Genre, Listed, Platform};
use crate::ctx::Runtime;
use crate::failure::{Failure, Fault, Result};
use crate::games::{Game, GameType, REGIONS_FIRST, TitleIds};
use crate::http::{Connection, Reply, Request};
use crate::json::Object;
use crate::store::games::{IS_ONE_PER_GAME, KINDS, Row, View, browse_kept};
use crate::store::homebrew::{self, App, Apps};
use crate::store::words::licence;
use crate::store::{self, Counts, Filter, Section, Sort, SortKey};
use crate::time::{self, DateFormat};
use crate::title_id;
use crate::titles::found::{Installed, Proof};
use crate::titles::ready::Readiness;

/// The most rows one answer holds.
const WINDOW_MAX: usize = 100;
/// The rows of an answer when none are asked for.
const WINDOW_DEFAULT: usize = 50;
/// Puts the console's own region first.
const CONSOLE_REGION: &str = "console";
/// The state before the console has read its homebrew apps.
const LOADING: &str = "loading";

/// The value of `key`; an empty one counts as none.
fn given<'a>(request: &'a Request, key: &str) -> Option<Cow<'a, str>> {
    request.query(key).filter(|text| !text.is_empty())
}

/// The value of `key` as `parse` reads it.
#[optimize(size)]
fn choice<T>(request: &Request, key: &str, parse: impl Fn(&str) -> Option<T>) -> Result<Option<T>> {
    let unfit = || Fault { failure: Failure::InvalidRequest, detail: Some(key.into()) };
    given(request, key).map(|text| parse(&text).ok_or_else(unfit)).transpose()
}

/// The order asked for, else the one `filter` opens in.
#[optimize(size)]
fn sort(request: &Request, section: Section, filter: Filter) -> Result<Sort> {
    let direction = |text: &str| match text {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    };
    let key = choice(request, "sort", |key| SortKey::of_key(section, filter, key))?;
    let natural = key.map_or_else(|| Sort::first(section, filter), Sort::by);
    Ok(Sort { is_descending: choice(request, "desc", direction)?.unwrap_or(natural.is_descending), ..natural })
}

/// The first place and the number of rows asked for.
#[optimize(size)]
fn window(request: &Request) -> Result<(usize, usize)> {
    let count = |text: &str| text.parse().ok().filter(|count| (1..=WINDOW_MAX).contains(count));
    let first = choice(request, "first", |text| text.parse().ok())?.unwrap_or_default();
    Ok((first, choice(request, "count", count)?.unwrap_or(WINDOW_DEFAULT)))
}

/// The view of the games asked for.
#[optimize(size)]
fn view(request: &Request) -> Result<View> {
    let kind = |key: &str| Listed::of_key(key).filter(|kind| KINDS.contains(kind)).map(GameType::Kind);
    let copies = |text: &str| match text {
        "one" => Some(true),
        "all" => Some(false),
        _ => None,
    };
    let region = |text: &str| match text {
        CONSOLE_REGION => Some(None),
        code => REGIONS_FIRST.iter().find(|region| **region == code).map(|region| Some(*region)),
    };
    let filter = choice(request, "filter", |key| Filter::of_key(Section::Games, key))?.unwrap_or_default();
    Ok(View {
        filter,
        kind: choice(request, "kind", kind)?,
        genre: choice(request, "genre", Genre::of_key)?,
        is_one_per_game: choice(request, "copies", copies)?.unwrap_or(IS_ONE_PER_GAME),
        region_first: choice(request, "region", region)?.flatten(),
        sort: sort(request, Section::Games, filter)?,
        text: given(request, "q").unwrap_or_default().into_owned(),
    })
}

/// The view of the homebrew apps asked for.
#[optimize(size)]
fn app_view(request: &Request) -> Result<homebrew::View> {
    let filter = choice(request, "filter", |key| Filter::of_key(Section::Homebrew, key))?.unwrap_or_default();
    Ok(homebrew::View {
        filter,
        category: given(request, "category").map(Cow::into_owned),
        sort: sort(request, Section::Homebrew, filter)?,
        text: given(request, "q").unwrap_or_default().into_owned(),
    })
}

/// The titles installed now, from the console's list.
pub(super) fn installed(runtime: &Runtime) -> Result<TitleIds> {
    let mut found = TitleIds::default();
    runtime.system.with_titles(&mut |titles| found = store::installed(titles))?;
    Ok(found)
}

/// An answer's figures; `total` is none without a table.
#[optimize(size)]
fn head(section: Section, state: &str, total: Option<usize>, matched: usize, counts: Counts) -> Object {
    let filters = Filter::of(section).iter();
    let counted = filters.fold(Object::new(), |obj, filter| obj.number(filter.key(), counts.of(*filter) as u64));
    Object::new()
        .string("state", state)
        .bool("table", total.is_some())
        .number("total", total.unwrap_or_default() as u64)
        .number("matched", matched as u64)
        .object("counts", counted)
}

/// What the table says of a title, if it does.
#[optimize(size)]
fn facts(obj: Object, id: u64, name: &str, game: Option<&Game>) -> Object {
    let day = game.and_then(|game| game.released);
    let written = day.map(|day| time::format_date(day, DateFormat::YearMonthDay, Language::DEFAULT));
    let (mut genres, mut languages) = (Vec::new(), Vec::new());
    if let Some(game) = game {
        genres.extend(game.store.genres().map(Genre::key));
        languages.extend(game.store.languages());
    }
    obj.string("id", &title_id::hex(id).to_string())
        .string("name", name)
        .string("publisher", game.map_or("", |game| &game.publisher))
        .optional_string("released", written.as_deref())
        .optional_number("year", game.and_then(Game::year).and_then(|year| u64::try_from(year).ok()))
        .optional_string("kind", game.map(|game| game.kind.key()))
        .optional_string("platform", game.and_then(|game| game.store.platform).map(Platform::key))
        .strings("genres", &genres)
        .strings("languages", &languages)
        .optional_string("region", game.and_then(|game| game.region))
        .string("product", game.map_or("", |game| &game.product))
}

/// A row; one of Play later also tells its day.
fn row(row: &Row, obj: Object) -> Object {
    let game = row.game();
    let obj =
        facts(obj, row.id(), row.name(), game).bool("installed", row.is_installed()).bool("listed", row.is_listed());
    match row.added() {
        Some(added) => obj.number("added", added).bool("found", game.is_some()),
        None => obj,
    }
}

/// A window of the games under any filter.
#[optimize(size)]
pub(crate) fn games(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let (view, (first, count)) = (view(request)?, window(request)?);
    let (shelf, card) = (runtime.state.shelf(), runtime.card.as_ref());
    let rows = browse_kept(&shelf, card, &view, &installed(runtime)?, Instant::now())?;
    let state = shelf.share().games.with_table(rows.has_table()).key();
    let total = rows.has_table().then(|| rows.total());
    let head = head(Section::Games, state, total, rows.len(), rows.counts());
    let frame = head.number("first", first as u64).array_field("games");
    Ok(Reply::read_rows(frame, rows.read(card, first, count)?, |shown, obj| row(&shown, obj)))
}

/// Records the first title ID and file path.
fn take_proof<'a>(proof: &'a Proof, title: &mut Option<String>, file: &mut Option<&'a str>) {
    match proof {
        Proof::Title(id) if title.is_none() => *title = Some(title_id::hex(*id).to_string()),
        Proof::Scanned(path) | Proof::Path(path) if file.is_none() => *file = Some(path.as_str()),
        Proof::Running | Proof::Title(_) | Proof::Scanned(_) | Proof::Path(_) => {}
    }
}

/// An app of the homebrew table, and what is here.
#[optimize(size)]
fn app(app: &App, obj: Object) -> Object {
    let App { release, standing, found, .. } = *app;
    // The copy that tells comes before any other.
    let place = found.and_then(Installed::place);
    let (mut title, mut file) = (None, None);
    if let Some(proof) = place {
        take_proof(proof, &mut title, &mut file);
    }
    if let Some(found) = found {
        for proof in &found.proofs {
            take_proof(proof, &mut title, &mut file);
        }
    }
    let told_by = place.map(|proof| if proof.title().is_some() { "title" } else { "file" });
    obj.string("key", &release.app)
        .string("name", &release.name)
        .string("author", &release.author)
        .string("version", &release.version)
        .optional_string("installed", found.and_then(|found| found.version.as_deref()))
        .optional_string("installed_from", found.map(|found| found.source.key()))
        .optional_string("standing_from", found.map(|found| found.judge.key()))
        .optional_string("released", Some(release.released.as_str()).filter(|day| !day.is_empty()))
        .optional_number("stars", release.stars.map(u64::from))
        .string("licence", &licence(&release.licence))
        .strings("categories", &release.categories)
        .string("standing", standing.key())
        .optional_string("state", found.and_then(|found| found.readiness).map(Readiness::key))
        .optional_string("title", title.as_deref())
        .optional_string("file", file)
        .optional_string("told_by", told_by)
        .string("description", &release.description)
}

/// A window of the homebrew apps the console last told.
#[optimize(size)]
pub(crate) fn homebrew(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let (view, (first, count)) = (app_view(request)?, window(request)?);
    let share = runtime.state.shelf().share();
    let read = |apps: &Arc<Apps>| share.homebrew.with_table(!apps.is_empty()).key();
    let state = share.apps.as_ref().map_or(LOADING, read);
    let apps = share.apps.unwrap_or_default();
    let narrowed = apps.narrow(&view);
    let total = (!apps.is_empty()).then(|| apps.len());
    let head = head(Section::Homebrew, state, total, narrowed.shown.len(), narrowed.counts);
    let categories = narrowed.categories.iter();
    let categories = categories.map(|(name, count)| Object::new().string("name", name).number("apps", *count as u64));
    let frame = head.objects("categories", categories).number("first", first as u64).array_field("apps");
    let mut places = narrowed.shown;
    let start = first.min(places.len());
    places.drain(..start);
    places.truncate(count);
    Ok(Reply::rows(frame, places, move |place, obj| match apps.app(place) {
        Some(shown) => app(&shown, obj),
        None => obj,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_and_saved_views_agree_on_every_listed_kind() {
        for kind in KINDS {
            let head = format!("GET /api/store/games?kind={} HTTP/1.1\nHost: 192.168.1.2\n", kind.key());
            let parsed = view(&Request::parse(head).unwrap()).unwrap();
            assert_eq!(parsed.kind, Some(GameType::Kind(kind)));
            assert_eq!(parsed.kind, GameType::of_key(kind.key()), "{kind:?}");
        }
    }
}
