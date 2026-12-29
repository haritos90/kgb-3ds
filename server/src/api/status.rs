//! What the console is doing: facts, transfers, the log.

use std::net::IpAddr;
use std::sync::Arc;

use lang::{Label, Language, Locale, Marks, capitalized};

use crate::battery::{UNDER_PER_HOUR, Use};
use crate::bytes::ip_text;
use crate::card::Wrap;
use crate::config::Settings;
use crate::config::registry::{ENTRIES, Value};
use crate::ctx::Runtime;
use crate::failure::Fault;
use crate::failure::{Failure, Result};
use crate::file_type::{self, FileType};
use crate::http::{Connection, Reply, Request, Status};
use crate::install::link::logged;
use crate::json::{Frame, Object};
use crate::lock::LockExt;
use crate::message::Level;
use crate::paths;
use crate::platform::{CoreLoad, Live, Media, Space};
use crate::state::{Cancels, Finished, Heard, JobEnd, Kind, Leave, Line, Transfer, Unfinished, Which};
use crate::titles::dsiware;
use crate::undo;
use crate::{auth, time, title_id};

/// The settings the web page may read; never a secret.
#[optimize(size)]
fn reported(settings: &Settings) -> Object {
    let reported = ENTRIES.iter().filter(|entry| entry.is_reported);
    reported.fold(Object::new(), |obj, entry| match entry.value(settings) {
        Value::Switch(on) => obj.bool(entry.key, on),
        Value::Choice(_) | Value::Number(_) | Value::Folder(_) | Value::Zone(_) => {
            obj.string(entry.key, &entry.word(settings))
        }
        Value::Pin(_) | Value::Password(_) | Value::Nothing => obj,
    })
}

/// The marks the page writes its numbers with.
fn marks(marks: Marks) -> Object {
    Object::new().string("decimal", marks.decimal()).string("group", marks.group())
}

/// The plan's word when nothing follows the Activities.
const NOTHING: &str = "nothing";

fn space(space: Space) -> Object {
    Object::new().number("free", space.free).number("total", space.total)
}

/// A log line as the status bar shows it.
fn line(line: &Line, locale: Locale) -> Object {
    Object::new().string("time", &line.time()).string("type", line.kind().name()).string("text", &line.text(locale))
}

/// Use rate: its state, with the figure or the bound.
fn use_rate(obj: Object, rate: Use) -> Object {
    let (per_hour, figure) = match rate {
        Use::Figure(figure) => (Some(figure.per_hour), Some(figure)),
        Use::Under => (Some(UNDER_PER_HOUR), None),
        Use::Unread | Use::Charging | Use::Measuring => (None, None),
    };
    obj.string("battery_rate_state", rate.as_str())
        .optional_number("battery_rate", per_hour.map(u64::from))
        .optional_number("battery_rate_minutes", figure.map(|figure| u64::from(figure.minutes)))
        .optional_number("battery_watts_tenths", figure.map(|figure| u64::from(figure.tenths_of_watts)))
}

/// The System screen's live reading.
#[optimize(size)]
fn live(live: &Live) -> Object {
    let core = |load: &CoreLoad| {
        Object::new()
            .number("core", u64::from(load.core.unsigned_abs()))
            .optional_number("load", load.percent.map(u64::from))
    };
    let obj = Object::new()
        .objects("cores", live.cores.iter().map(core))
        .object("ram", space(live.ram))
        .number("mhz", u64::from(live.mhz));
    obj.optional_string("network", live.network.as_deref())
        .optional_number("heat", live.heat.and_then(|heat| u64::try_from(heat).ok()))
}

/// Clock, NAND, titles, card and log, all held already.
#[optimize(size)]
fn held(runtime: &Runtime, request: &Request, peer: IpAddr, settings: &Settings, obj: Object) -> Object {
    let now = time::now();
    let (mut titles, mut card) = (None, None);
    runtime.system.listed(&mut |all| {
        titles = Some(all.len() as u64);
        let found = all.iter().find(|title| title.media == Some(Media::GameCard));
        card = found
            .map(|title| Object::new().string("id", &title_id::hex(title.id).to_string()).string("name", &title.name));
    });
    let newest = runtime
        .state
        .with_log_since(0, |since| since.shown(Level::Key).next_back().map(|last| line(last, settings.locale())));
    obj.string("clock", &time::format_time(now, settings.time, settings.language))
        .string("date", &time::format_date(now, settings.date, settings.language))
        .bool("nand_access", settings.has_nand_access())
        .bool("nand_locked", settings.has_nand_access() && !auth::opens_nand(runtime, request, peer))
        .optional_number("titles", titles)
        .optional_object("gamecard", card)
        .optional_object("log", newest)
        .string("when_done", runtime.state.when_done().map_or(NOTHING, Leave::as_str))
        .number("ended", u64::from(runtime.state.finished_stamp()))
        .number("store", u64::from(runtime.state.shelf().turn()))
        .bool("undo", undo::limit(settings) > 0)
}

/// Each device heard lately and its bytes; `asker` is marked.
#[optimize(size)]
fn peers(runtime: &Runtime, asker: IpAddr, obj: Object) -> Object {
    let peer = |heard: &Heard| {
        let named = Some(heard.name.as_str()).filter(|name| !name.is_empty());
        let obj = Object::new().string("address", &ip_text(heard.address)).optional_string("name", named);
        obj.number("received", heard.received).number("sent", heard.sent).bool("you", heard.address == asker)
    };
    obj.objects("peers", runtime.state.devices_heard().iter().map(peer))
}

/// Whether the screens are lit, once the app tells.
fn screens_lit(runtime: &Runtime, obj: Object) -> Object {
    match runtime.state.screens() {
        Some(lit) => obj.bool("screens", lit),
        None => obj,
    }
}

/// Darkens or lights the screens as SELECT and keys do.
pub(crate) fn screens(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let on = match request.query("on").as_deref() {
        Some("0") => false,
        Some("1") => true,
        _ => return Err(Failure::InvalidRequest.into()),
    };
    runtime.state.ask_screens(on);
    Ok(Reply::new(Status::NO_CONTENT))
}

/// Plans what follows the Activities, as the console's list does.
pub(crate) fn when_done(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let word = request.query("value").ok_or(Failure::InvalidRequest)?;
    let leave = if word == NOTHING { None } else { Some(Leave::parse(&word).ok_or(Failure::InvalidRequest)?) };
    // With no job left, a plan would act at once.
    if leave.is_some() && runtime.state.transfer_count() == 0 {
        return Err(Failure::NoActivity.into());
    }
    runtime.state.plan_when_done(leave);
    Ok(Reply::new(Status::NO_CONTENT))
}

#[optimize(size)]
pub(crate) fn info(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    _: &str,
) -> Result<Reply<'static>> {
    let i = runtime.system.info();
    let sd_space = runtime.fs.space()?;
    let installs = Object::new()
        .number("ok", u64::from(runtime.state.installs_ok()))
        .number("failed", u64::from(runtime.state.installs_failed()))
        .number(
            "queued",
            runtime
                .state
                .with_transfers(|list| list.iter().filter(|transfer| transfer.job().kind == Kind::Queued).count())
                as u64,
        );
    let host = runtime.host.locked().clone();
    let settings = runtime.state.settings();
    let body = Object::new()
        .string("name", crate::NAME)
        .string("version", crate::VERSION)
        .string("model", &i.model)
        .bool("new3ds", i.is_new_3ds)
        .string("firmware", &i.firmware)
        .string("ip", &i.ip)
        .optional_string("host", host.as_deref())
        .number("port", u64::from(runtime.port))
        .number("uptime", runtime.state.uptime().as_secs())
        .number("connections", u64::from(runtime.state.connections()))
        .number("devices", runtime.state.device_count() as u64)
        .number("rx", runtime.state.received_bytes())
        .number("tx", runtime.state.sent_bytes())
        .object("sd", space(sd_space))
        .optional_object("nand", i.nand.map(space))
        .optional_number("battery", i.battery.map(u64::from))
        .bool("charging", i.is_charging)
        .optional_number("battery_lasts_bytes", i.battery_lasts_bytes());
    let body = use_rate(body, runtime.state.use_rate())
        .number("wifi", u64::from(i.wifi))
        .object("installs", installs)
        .object("settings", reported(&settings))
        .object("marks", marks(settings.locale().marks))
        .bool("debug", settings.is_debug)
        .optional_object("load", request.flag("load").then(|| runtime.system.live()).flatten().map(|load| live(&load)));
    let body = if request.flag("load") { peers(runtime, connection.peer, body) } else { body };
    Ok(Reply::json(Status::OK, screens_lit(runtime, held(runtime, request, connection.peer, &settings, body))))
}

/// The types an install takes, and those the page opens.
#[expect(clippy::unnecessary_wraps, reason = "every route handler shares one signature")]
#[optimize(size)]
pub(crate) fn types(runtime: &Runtime, _: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let install: Vec<&str> = file_type::extensions(FileType::is_accepted).collect();
    let packages: Vec<&str> = file_type::extensions(FileType::is_package).collect();
    let of = |kind: file_type::Kind| file_type::extensions(move |known| known.kind == kind).collect::<Vec<_>>();
    let body = Object::new()
        .string("install", &dotted(&install, ","))
        .string("packages", &dotted(&packages, ","))
        .string("archives", &dotted(&of(file_type::Kind::Archive), ","))
        .string("pictures", &dotted(&of(file_type::Kind::Picture), ","))
        .string("hint", &hint(&install, runtime.state.settings().language));
    Ok(Reply::json(Status::OK, body))
}

/// Such as ".cia,.tik" for a joint of ",".
fn dotted(extensions: &[&str], joint: &str) -> String {
    extensions.iter().map(|extension| format!(".{extension}")).collect::<Vec<_>>().join(joint)
}

/// Such as ".cia, .tik or .3dsx".
fn hint(extensions: &[&str], language: Language) -> String {
    let dotted: Vec<String> = extensions.iter().map(|extension| format!(".{extension}")).collect();
    match dotted.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            language.fill(Label::WebListOr, &[&language.join(Label::ListPair, rest), last])
        }
        _ => dotted.concat(),
    }
}

#[expect(clippy::unnecessary_wraps, reason = "every route handler shares one signature")]
pub(crate) fn transfers(
    runtime: &Runtime,
    _: &Request,
    connection: &mut Connection,
    _: &str,
) -> Result<Reply<'static>> {
    let (locale, asker, state) = (runtime.state.settings().locale(), connection.peer, runtime.state.clone());
    // Another device's job names it, else its address.
    let device = move |peer: IpAddr| state.device_name(peer).unwrap_or_else(|| ip_text(peer));
    let row = move |transfer: Arc<Transfer>, obj: Object| {
        let done = transfer.done();
        let total = transfer.total();
        let rate = transfer.rate();
        let left = transfer.step_left();
        let (job, versions) = (transfer.job(), transfer.versions());
        let is_install = job.kind == Kind::Install;
        // An install reads as on the console: title, then versions.
        let text =
            is_install.then(|| format!("{} {}", versions.title(&job.name(locale)), versions.text(locale.language)));
        let tag = if is_install { versions.kind().as_str() } else { job.kind.as_str() };
        // Where an upload's bytes wait, for a page to hide.
        let is_upload = job.kind.group() == Kind::Upload.as_str();
        let part = job.path().filter(|_| is_upload).map(|path| paths::name(&Wrap::Upload.around(path)).to_string());
        let obj = obj
            .number("id", u64::from(transfer.id()))
            .string("kind", transfer.job().kind.group())
            .string("job", tag)
            .string("phase", transfer.phase().as_str())
            .string("name", &transfer.job().name(locale))
            .number("done", done)
            .optional_number("total", (total > 0).then_some(total))
            .number("rate", rate);
        transfer
            .step_json(left.json(obj))
            .bool("bytes", transfer.counts_bytes())
            .optional_string("device", transfer.peer().filter(|peer| *peer != asker).map(&device).as_deref())
            .optional_string("text", text.as_deref().map(str::trim_end))
            .optional_string("part", part.as_deref())
            // True when only the console may cancel it.
            .bool("console_only", transfer.is_console_only())
            .bool("reconnecting", transfer.is_reconnecting())
            // A link's install still downloading to the card.
            .bool("downloading", transfer.fills_part())
            .bool("needs_seed", transfer.needs_seed())
            .optional_object("dsiware", transfer.dsiware().map(dsiware::json))
    };
    let list = runtime.state.transfers();
    runtime.state.reap_abandoned(runtime.card.as_ref());
    Ok(Reply::rows(Frame::array(), list, row))
}

/// Links' unfinished downloads kept on the card, newest first.
#[expect(clippy::unnecessary_wraps, reason = "every route handler shares one signature")]
pub(crate) fn downloads(runtime: &Runtime, _: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let row = |kept: Unfinished, obj: Object| {
        obj.string("id", &kept.id)
            .string("name", &kept.name)
            .string("link", logged(&kept.link).as_ref())
            .number("held", kept.held)
            .number("total", kept.total)
            // What deleting it frees on the card.
            .number("size", kept.size)
            // False until the link is sent again.
            .bool("resumable", kept.full.is_some())
    };
    Ok(Reply::rows(Frame::array(), runtime.state.unfinished(), row))
}

/// Answers how many were cancelled, and how many were console-only.
pub(crate) fn cancel(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let which = match request.number("id", Failure::InvalidTransferId)? {
        Some(id) => Which::One(id),
        None if request.flag("every") => Which::Every,
        None => Which::Installs { all: request.flag("all") },
    };
    let Cancels { cancelled, skipped } = runtime.state.cancel_from_network(which);
    runtime.installer.expire_cancelled_now();
    runtime.state.reap_abandoned(runtime.card.as_ref());
    runtime.installer.resume();
    let body = Object::new().number("cancelled", cancelled as u64).number("skipped", skipped as u64);
    Ok(Reply::json(Status::OK, body))
}

/// How a finished line ended, as words.
fn ended(
    obj: Object,
    (failure, is_cancelled): (Option<&Fault>, bool),
    warning: Option<&Fault>,
    (dsiware, needs_seed): (Option<usize>, bool),
    ended_at: Option<u64>,
    locale: Locale,
) -> Object {
    let language = locale.language;
    let state = match (failure, warning) {
        (None, None) if dsiware.is_none() && !needs_seed => "done",
        (Some(_), _) if is_cancelled => "cancelled",
        (Some(_), _) => "failed",
        (None, _) => "warning",
    };
    let obj = obj.bool("ok", failure.is_none());
    let obj = match (failure.or(warning), dsiware, needs_seed) {
        (Some(fault), _, _) => fault.json(obj.string("message", &capitalized(&fault.cause(language))), language),
        (None, Some(held), _) => obj.string("message", &dsiware::words(held, locale)),
        (None, None, true) => obj.string("message", language.text(Label::PromptNeedsSeed)),
        (None, None, false) => obj.string("message", language.text(Label::JobOk)),
    };
    let obj = match dsiware {
        Some(held) => obj.object("dsiware", dsiware::json(held)),
        None => obj,
    };
    let obj = if needs_seed { obj.bool("needs_seed", true) } else { obj };
    obj.string("state", state).optional_number("ended_at", ended_at)
}

/// Finished installs and jobs, oldest first, with undo entries.
#[expect(clippy::unnecessary_wraps, reason = "every route handler shares one signature")]
pub(crate) fn recent(runtime: &Runtime, _: &Request, connection: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let locale = runtime.state.settings().locale();
    let (language, asker, state) = (locale.language, connection.peer, runtime.state.clone());
    // The asker's own rows are marked; another's name its device.
    let sent = move |obj: Object, peer: Option<IpAddr>| match peer {
        Some(peer) if peer == asker => obj.bool("own", true),
        Some(peer) => obj.string("device", &state.device_name(peer).unwrap_or_else(|| ip_text(peer))),
        None => obj,
    };
    let row = move |item: Finished, obj: Object| match item {
        Finished::Install(install) => {
            let text = format!("{} {}", install.text(language), install.versions.text(language));
            let obj = sent(obj, install.peer).string("kind", Kind::Install.as_str()).string("name", &install.name);
            let obj = obj.string("job", install.versions.kind().as_str()).string("text", text.trim_end());
            let obj = if install.save.as_str().is_empty() { obj } else { obj.string("save", install.save.as_str()) };
            let obj = match install.save_backup.as_deref() {
                Some(path) => obj.string("save_backup", path),
                None => obj,
            };
            let obj = if install.is_old_gone { obj.bool("old_version_gone", true) } else { obj };
            let (failure, warning) = (install.failure.as_ref(), install.warning.as_ref());
            ended(
                obj.number("size", install.size),
                (failure, failure.is_some_and(Fault::is_cancelled)),
                warning,
                (install.dsiware, install.needs_seed),
                install.ended_at,
                locale,
            )
        }
        Finished::Job(ended_job) => {
            let obj = sent(obj, ended_job.peer);
            let cancelled = Fault::from(Failure::Cancelled);
            let (failure, warning) = match &ended_job.end {
                JobEnd::Done | JobEnd::Newer(_) | JobEnd::Ready => (None, None),
                JobEnd::Cancelled => (Some(&cancelled), None),
                JobEnd::Dropped(fault) | JobEnd::Failed(fault) => (Some(fault), None),
                JobEnd::Warned(fault) => (None, Some(fault)),
            };
            let size = ended_job.counts_bytes().then_some(ended_job.total).filter(|total| *total > 0);
            let job = &ended_job.job;
            let obj = obj.string("kind", job.kind.as_str()).string("name", &job.name(locale));
            // Its entry keeps ticket copies: the page offers no Forget.
            let is_kept = ended_job.undo.is_some() && job.removes_tickets();
            let obj = if is_kept { obj.bool("tickets", true) } else { obj };
            let obj = obj.optional_number("undo", ended_job.undo.map(u64::from)).optional_number("size", size);
            let is_cancelled = matches!(ended_job.end, JobEnd::Dropped(_)) || failure.is_some_and(Fault::is_cancelled);
            ended(obj, (failure, is_cancelled), warning, (None, false), ended_job.ended_at, locale)
        }
    };
    Ok(Reply::rows(Frame::array(), runtime.state.finished(), row))
}

#[optimize(size)]
pub(crate) fn log(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let since = request.number("since", Failure::InvalidSequence)?.unwrap_or(0);
    let settings = runtime.state.settings();
    let (locale, level) = (settings.locale(), settings.system_log_level());
    // The page hides lines above the log screen's level.
    let body = runtime.state.with_log_since(since, |fresh| {
        let obj = Object::new().number("seq", fresh.seq).string("level", level.name());
        obj.objects("lines", fresh.lines.map(|line| line.json(locale)))
    });
    Ok(Reply::json(Status::OK, body))
}

#[cfg(test)]
mod tests {
    use lang::NumberFormat;

    use super::*;

    #[test]
    fn info_reports_the_switches_the_lid_the_formats_and_the_web_theme() {
        let on = "{\"pin\":true,\"autostart\":true,\"web\":true,\"lid\":\"serve\",\"mdns\":true,";
        let formats = "\"date\":\"MM/DD/YYYY\",\"time\":\"HH:MM\",";
        assert_eq!(reported(&Settings::default()).end(), format!("{on}{formats}\"web_theme\":\"browser\"}}"));
        let off = Settings {
            is_pin_enabled: false,
            has_autostart: false,
            has_web_page: false,
            serves_with_lid_closed: false,
            has_mdns: false,
            date: time::DateFormat::DayMonthNameYear,
            time: time::TimeFormat::TwelveHourSeconds,
            web_theme: crate::config::WebTheme::Theme(crate::config::Theme::Light),
            ..Settings::default()
        };
        let text = reported(&off).end();
        let words = "\"pin\":false,\"autostart\":false,\"web\":false,\"lid\":\"sleep\",\"mdns\":false";
        let formats = "\"date\":\"DD MMM YYYY\",\"time\":\"h:MM:SS AM\"";
        assert_eq!(text, format!("{{{words},{formats},\"web_theme\":\"light\"}}"));
        let password = crate::config::AppPassword::parse("kmtprvxehwqabzcn");
        let secret = Settings { retired_pin: crate::config::Pin::parse("123456"), app_password: password, ..off };
        let text = reported(&Settings { has_app_password: true, ..secret }).end();
        assert!(!text.contains("123456") && !text.contains("kmtp"), "{text}");
    }

    #[test]
    fn info_names_the_marks_in_force() {
        let reads = |number_format| marks(Settings { number_format, ..Settings::default() }.locale().marks).end();
        assert_eq!(reads(NumberFormat::ByLanguage), "{\"decimal\":\".\",\"group\":\",\"}");
        assert_eq!(reads(NumberFormat::SpaceComma), "{\"decimal\":\",\",\"group\":\"\u{a0}\"}");
        assert_eq!(reads(NumberFormat::NoneComma), "{\"decimal\":\",\",\"group\":\"\"}");
    }

    #[test]
    fn the_install_hint_names_the_last_type_after_or() {
        let expected = ".cia, .tik, .3dsx, .nds, .srl, .dsi, .gba or .sav";
        let install: Vec<&str> = file_type::extensions(FileType::is_accepted).collect();
        let english = Language::DEFAULT;
        assert_eq!(hint(&install, english), expected);
        assert_eq!((hint(&["cia"], english), hint(&[], english)), (".cia".to_string(), String::new()));
    }
}
