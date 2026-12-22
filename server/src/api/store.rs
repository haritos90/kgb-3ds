//! The Store's sections, a window of rows per answer.

use std::borrow::Cow;
use std::time::Instant;

use lang::Language;

use crate::catalog::{Genre, Listed, Platform};
use crate::ctx::Runtime;
use crate::failure::{Failure, Fault, Result};
use crate::games::{Game, Shown, TitleIds};
use crate::http::{Connection, Reply, Request};
use crate::json::Object;
use crate::store::games::{KINDS, Rows, View, browse_kept};
use crate::store::{self, CheckState, Counts, Filter, Section, Sort, SortKey};
use crate::time::{self, DateFormat};
use crate::title_id;

/// The most rows one answer holds.
const WINDOW_MAX: usize = 100;
/// The rows of an answer when none are asked for.
const WINDOW_DEFAULT: usize = 50;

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

/// The choices the games lists share, read from a request.
pub(super) struct Choices {
    pub filter: Filter,
    pub kind: Option<Listed>,
    pub genre: Option<Genre>,
    pub sort: Sort,
    pub text: String,
    pub first: usize,
    pub count: usize,
}

impl Choices {
    #[optimize(size)]
    pub(super) fn of(request: &Request, section: Section) -> Result<Choices> {
        let kind = |key: &str| Listed::of_key(key).filter(|kind| KINDS.contains(kind));
        let direction = |text: &str| match text {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        };
        let natural = choice(request, "sort", |key| SortKey::of_key(section, key))?
            .map_or_else(|| Sort::first(section), Sort::by);
        let is_descending = choice(request, "desc", direction)?.unwrap_or(natural.is_descending);
        let count = |text: &str| text.parse().ok().filter(|count| (1..=WINDOW_MAX).contains(count));
        Ok(Choices {
            filter: choice(request, "filter", |key| Filter::of_key(section, key))?.unwrap_or_default(),
            kind: choice(request, "kind", kind)?,
            genre: choice(request, "genre", Genre::of_key)?,
            sort: Sort { is_descending, ..natural },
            text: given(request, "q").unwrap_or_default().into_owned(),
            first: choice(request, "first", |text| text.parse().ok())?.unwrap_or_default(),
            count: choice(request, "count", count)?.unwrap_or(WINDOW_DEFAULT),
        })
    }
}

/// The titles installed now, from the console's list.
pub(super) fn installed(runtime: &Runtime) -> Result<TitleIds> {
    let mut found = TitleIds::default();
    runtime.system.with_titles(&mut |titles| found = store::installed(titles))?;
    Ok(found)
}

/// What an answer says before its rows.
pub(super) struct Head {
    pub check: CheckState,
    pub has_table: bool,
    pub total: usize,
    pub matched: usize,
    pub counts: Counts,
    pub first: usize,
}

impl Head {
    #[optimize(size)]
    pub(super) fn json(&self, section: Section) -> Object {
        let mut counts = Object::new();
        for filter in Filter::of(section) {
            counts = counts.number(filter.key(), self.counts.of(*filter) as u64);
        }
        Object::new()
            .string("state", self.check.with_table(self.has_table).key())
            .bool("table", self.has_table)
            .number("total", self.total as u64)
            .number("matched", self.matched as u64)
            .object("counts", counts)
            .number("first", self.first as u64)
    }
}

/// What the table says of a title, if it does.
#[optimize(size)]
pub(super) fn facts(obj: Object, id: u64, name: &str, game: Option<&Game>) -> Object {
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

fn row(shown: &Shown, obj: Object) -> Object {
    let Shown { game, is_installed, is_listed } = shown;
    facts(obj, game.id, &game.name, Some(game)).bool("installed", *is_installed).bool("listed", *is_listed)
}

/// A window of the games table.
#[optimize(size)]
pub(crate) fn games(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let copies = |text: &str| match text {
        "one" => Some(true),
        "all" => Some(false),
        _ => None,
    };
    let is_one_per_game = choice(request, "copies", copies)?.unwrap_or(true);
    let Choices { filter, kind, genre, sort, text, first, count } = Choices::of(request, Section::Games)?;
    let view = View { filter, kind, genre, is_one_per_game, sort, text };
    let (shelf, card) = (runtime.state.shelf(), runtime.card.as_ref());
    let rows = browse_kept(&shelf, card, &view, &installed(runtime)?, Instant::now())?;
    let reading = rows.as_ref().map(|rows| rows.read(card, first, count)).transpose()?;
    let head = Head {
        check: shelf.share().games,
        has_table: rows.is_some(),
        total: rows.as_ref().map_or(0, Rows::total),
        matched: rows.as_ref().map_or(0, Rows::len),
        counts: rows.as_ref().map_or_default(Rows::counts),
        first,
    };
    let frame = head.json(Section::Games).array_field("games");
    Ok(Reply::read_rows(frame, reading.into_iter().flatten(), |shown, obj| row(&shown, obj)))
}
