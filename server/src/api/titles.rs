//! Installed titles, their save backups, and the power actions.

use crate::ctx::Runtime;
use crate::failure::{Failure, Fault, Result};
use crate::http::{Connection, Method, Reply, Request, Status};
use crate::json::{Frame, Object};
use crate::platform::{Media, Power, Title};
use crate::saves;
use crate::state::Note;
use crate::storage::saves::{find as find_game, keeps_save};
use crate::titles::ready::{self, Programs, Readiness};
use crate::titles::{Removal, started, uninstall};
use crate::version::Version;
use crate::{region, title_id};

/// What a jump asked under a closed lid waits for.
const LID: &str = "lid";

fn media(request: &Request) -> Result<Media> {
    request.query("media").and_then(|text| Media::parse(&text)).ok_or_else(|| Failure::InvalidMedia.into())
}

pub(super) fn title_id(text: &str) -> Result<u64> {
    title_id::parse(text).ok_or_else(|| Failure::InvalidTitleId.into())
}

/// The list's head: how many titles are still being read.
fn head(reading: usize) -> Frame {
    Object::new().number("reading", reading as u64).array_field("titles")
}

/// Whether HOME Menu shows it; none unless a DS-type app.
fn on_home(title: &Title) -> Option<&'static str> {
    (title_id::Kind::of(title.id) == title_id::Kind::DsiWare).then_some(match title.on_home {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    })
}

/// A forwarder's card path and state; none when bundled.
fn starts_fields(title: &Title, obj: Object) -> Object {
    match title.starts.as_ref().and_then(|starts| Some((starts, starts.card_path()?))) {
        Some((starts, path)) => obj.string("starts", path).bool("game_missing", starts.is_there == Some(false)),
        None => obj,
    }
}

/// What is known now; a `POST` relists every title first.
pub(crate) fn list(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    if request.method == Method::Post {
        runtime.system.forget_titles();
    }
    let titles = runtime.system.titles(request.flag("names"))?;
    let is_debug = runtime.state.settings().is_debug;
    let programs = Programs::of(titles.iter().map(|title| title.id), runtime.card.as_ref());
    programs.log(&runtime.state, Programs::default());
    let row = move |title: Title, obj: Object| {
        let obj = obj
            .string("id", &title_id::hex(title.id).to_string())
            .optional_string("media", title.media.map(Media::as_str))
            .number("version", u64::from(title.version))
            .string("version_text", &Version::of_title(title.version).to_string())
            .bool("launchable", title_id::is_launchable(title.id))
            .optional_string("state", programs.readiness(title.id).map(Readiness::key))
            .bool("save", keeps_save(&title))
            .number("size", title.size)
            .string("product", &title.product)
            .string("name", &title.name)
            .optional_string(
                "region",
                region::label(title.named.as_ref().map(|named| named.region), Some(&title.product)).as_deref(),
            );
        let obj = if is_debug { obj.optional_string("on_home", on_home(&title)) } else { obj };
        starts_fields(&title, obj)
    };
    Ok(Reply::rows(head(runtime.system.reading_titles()), titles, row))
}

/// Uninstalls the title whose ID follows `titles/`, as a job.
pub(crate) fn remove(runtime: &Runtime, request: &Request, _: &mut Connection, id: &str) -> Result<Reply<'static>> {
    let id = title_id(id)?;
    let media = media(request)?;
    if !title_id::is_removable(id, media) {
        return Err(Failure::SystemNotRemoved.into());
    }
    if runtime.system.own_title().is_some_and(|(own, own_media)| own == id && own_media == media) {
        return Err(Failure::RunningAppDelete.into());
    }
    let mut listed = None;
    let is_it = |title: &&Title| title.id == id && title.media == Some(media);
    runtime
        .system
        .with_titles(&mut |all| listed = all.iter().find(is_it).map(|title| (title.name.clone(), title.size)))?;
    let (name, size) = listed.ok_or(Failure::UnknownTitle)?;
    let hex = title_id::hex(id).to_string();
    let name = if name.is_empty() { hex.clone() } else { name };
    uninstall(runtime.system.as_ref(), &runtime.state, &name, &[Removal { id, media, size, name: hex }])?;
    Ok(Reply::new(Status::NO_CONTENT))
}

/// Backs up game `id`'s save as a job.
pub(crate) fn back_up(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let id = title_id(&request.query("id").unwrap_or_default())?;
    let game = find_game(runtime.system.as_ref(), id)?;
    saves::back_up(runtime.system.as_ref(), runtime.card.as_ref(), &runtime.state, &game)?;
    Ok(Reply::new(Status::NO_CONTENT))
}

pub(crate) fn launch(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let id = title_id(&request.query("id").unwrap_or_default())?;
    let media = media(request)?;
    if !title_id::is_launchable(id) {
        return Err(Failure::NotLaunchable.into());
    }
    if runtime.system.own_title().is_some_and(|(own, _)| own == id) {
        return Err(Failure::AlreadyRunning.into());
    }
    let mut is_listed = false;
    runtime
        .system
        .with_titles(&mut |all| is_listed = all.iter().any(|title| title.id == id && title.media == Some(media)))?;
    if !is_listed {
        return Err(Failure::UnknownTitle.into());
    }
    ready::check(id, runtime.card.as_ref())?;
    power(runtime, Power::Launch(id, media), Note::title_launched(&title_id::hex(id).to_string()))
}

pub(crate) fn reboot(runtime: &Runtime, _: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    power(runtime, Power::Reboot, Note::reboot_requested())
}

pub(crate) fn power_off(runtime: &Runtime, _: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    power(runtime, Power::Off, Note::power_off_requested())
}

/// Accepts a power action unless work or text would suffer.
fn power(runtime: &Runtime, action: Power, note: Note) -> Result<Reply<'static>> {
    // Only who typed it may drop it.
    if runtime.state.holds_unsaved_text() {
        return Err(Failure::UnsavedText.into());
    }
    if !runtime.state.begin_closing() {
        return Err(Failure::AlreadyClosing.into());
    }
    let is_jump = action.is_jump();
    let is_busy = runtime.state.is_writing() || !runtime.installer.is_idle();
    let refused = if is_busy {
        Some(Fault::from(Failure::TransfersRunning))
    } else {
        if matches!(action, Power::Launch(..)) {
            let (_, closed) = started::settle(runtime.card.as_ref(), |each| runtime.system.play_history(each));
            closed.notes.into_iter().for_each(|note| runtime.state.log(note));
        }
        runtime.system.power(action).err().map(Fault::from)
    };
    if let Some(refusal) = refused {
        runtime.state.reopen();
        runtime.installer.resume();
        return Err(refusal);
    }
    runtime.state.log(note);
    let accepted = Object::new().bool("ok", true);
    let waits = is_jump && runtime.state.is_lid_closed();
    Ok(Reply::json(Status::ACCEPTED, if waits { accepted.string("waits", LID) } else { accepted }))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;
    use crate::config::Settings;
    use crate::host::{HostFs, HostSystem};
    use crate::install::Installer;
    use crate::lock::LockExt;
    use crate::platform::{PlayEvent, PlayKind};
    use crate::state::State;
    use crate::storage::joined::Storages;
    use crate::titles::started::Jump;

    #[test]
    fn the_list_says_how_many_titles_are_still_read() {
        let frame = head(12);
        assert_eq!((frame.open.as_str(), frame.close), ("{\"reading\":12,\"titles\":[", "]}"));
    }

    #[test]
    fn forwarder_json_emits_card_paths_and_skips_bundled_runners() {
        let render = |starts| {
            let title = Title { starts: Some(Arc::new(starts)), ..Title::default() };
            starts_fields(&title, Object::new()).end()
        };
        let retro = crate::platform::Starts {
            path: "/roms/gb/Pocket Lantern.gbc".into(),
            is_there: Some(true),
            runner: crate::platform::Runner::Core(crate::platform::CoreInfo {
                key: "gambatte".into(),
                version: Some(1),
                mode: crate::platform::CoreMode::Own,
            }),
            ..crate::platform::Starts::default()
        };
        assert_eq!(render(retro), "{\"starts\":\"/roms/gb/Pocket Lantern.gbc\",\"game_missing\":false}");
        let vb =
            crate::platform::Starts { runner: crate::platform::Runner::RedViper, ..crate::platform::Starts::default() };
        assert_eq!(render(vb), "{}");
    }

    #[test]
    fn unsaved_text_on_the_console_refuses_every_way_a_page_closes_it() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/api-titles-unit/unsaved");
        std::fs::create_dir_all(&root).unwrap();
        let sd: Arc<dyn crate::platform::Fs> = Arc::new(HostFs::new(&root).unwrap());
        let (system, state) = (Arc::new(HostSystem::default()), State::new(Settings::default()));
        let installer = Installer::start(system.clone(), sd.clone(), state.clone()).unwrap();
        let runtime = Runtime::new(system, Arc::new(Storages::new(sd)), state.clone(), installer, 8080);
        let game = Power::Launch(0x0004_0000_0005_5D00, Media::Sd);
        for action in [game, Power::Reboot, Power::Off] {
            state.show_unsaved_text(true);
            let refused = power(&runtime, action.clone(), Note::reboot_requested()).err().map(|fault| fault.failure);
            assert_eq!(refused, Some(Failure::UnsavedText), "{action:?} loses the text");
            assert!(!state.is_closing(), "the text can still be saved");
            state.show_unsaved_text(false);
            assert!(power(&runtime, action, Note::reboot_requested()).is_ok());
            state.reopen();
        }
    }

    #[test]
    fn an_uninstall_refuses_every_way_a_page_closes_the_console() {
        use crate::state::{Job, Kind, Reach, Subject};

        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/api-titles-unit/uninstall");
        std::fs::create_dir_all(&root).unwrap();
        let sd: Arc<dyn crate::platform::Fs> = Arc::new(HostFs::new(&root).unwrap());
        let (system, state) = (Arc::new(HostSystem::default()), State::new(Settings::default()));
        let installer = Installer::start(system.clone(), sd.clone(), state.clone()).unwrap();
        let runtime = Runtime::new(system, Arc::new(Storages::new(sd)), state.clone(), installer, 8080);
        let game = Power::Launch(0x0004_0000_0005_5D00, Media::Sd);
        let uninstall = state.begin(Job::new(Kind::Uninstall, Subject::Title("Game".into())), 1, Reach::Anywhere);
        for action in [game.clone(), Power::Reboot, Power::Off] {
            let refused = power(&runtime, action.clone(), Note::reboot_requested()).err().map(|fault| fault.failure);
            assert_eq!(refused, Some(Failure::TransfersRunning), "{action:?} cut the uninstall");
            assert!(!state.is_closing());
        }
        uninstall.transfer.cancel();
        let stopping = power(&runtime, Power::Reboot, Note::reboot_requested()).err().map(|fault| fault.failure);
        assert_eq!(stopping, Some(Failure::TransfersRunning));
        drop(uninstall);
        for action in [game, Power::Reboot, Power::Off] {
            assert!(power(&runtime, action, Note::reboot_requested()).is_ok());
            state.reopen();
        }
    }

    #[test]
    fn api_launch_settles_waiting_jumps_before_starting_a_title() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/api-titles-unit/settle");
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
        let sd: Arc<dyn crate::platform::Fs> = Arc::new(HostFs::new(&root).unwrap());
        let core = 0x0004_0000_0BAC_0300;
        let jump = Jump { core, at: 14_156_640, launches: Some(0), path: "/roms/nes/Star Quest.nes".into() };
        assert!(started::note(sd.as_ref(), jump).is_empty());
        let system = Arc::new(HostSystem::default());
        *system.plays.locked() = Some(Vec::new());
        let state = State::new(Settings::default());
        let storages = Arc::new(Storages::new(sd.clone()));
        let installer = Installer::start(system.clone(), sd.clone(), state.clone()).unwrap();
        let runtime = Runtime::new(system.clone(), storages, state.clone(), installer, 8080);
        let file = root.join(crate::storage::PLAYS_FILE.trim_start_matches('/'));
        // Reboot does not touch waiting jumps.
        assert!(power(&runtime, Power::Reboot, Note::reboot_requested()).is_ok());
        assert!(std::fs::read_to_string(&file).unwrap().contains("\njump\t"));
        state.reopen();
        let events = [
            PlayEvent { title: core, kind: PlayKind::Launch, minutes: 14_156_641 },
            PlayEvent { title: core, kind: PlayKind::Exit, minutes: 14_156_679 },
        ];
        // Launch settles waiting jumps before the menu run.
        assert!(power(&runtime, Power::Launch(core, Media::Sd), Note::title_launched("000400000BAC0300")).is_ok());
        assert!(!std::fs::read_to_string(&file).unwrap().contains("\njump\t"));
        let (_, after) = started::close(sd.as_ref(), 14_156_700, |each| {
            events.iter().copied().for_each(each);
            Ok(())
        });
        assert!(after.records.is_empty());
        // A damaged play file is replaced and logged on Launch.
        state.reopen();
        std::fs::write(&file, b"cut").unwrap();
        assert!(power(&runtime, Power::Launch(core, Media::Sd), Note::title_launched("000400000BAC0300")).is_ok());
        let expected = Note::play_record_not_read(Failure::InvalidData).text(lang::Language::DEFAULT.locale());
        let logged: Vec<String> = state
            .with_log_since(0, |fresh| fresh.lines.map(|line| line.text(lang::Language::DEFAULT.locale())).collect());
        assert!(logged.contains(&expected), "{logged:?}");
    }
}
