//! The app started on a card, and its screens.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use server::card::dirs;
use server::config::{Answer, Question, Settings};
use server::host::HostFs;
use server::period::PIN_TURN;
use server::platform::{Fs, Media};
use server::storage::{SETTINGS_FILE, STORE_FILE};
use server::time::Formats;
use server::titles::kept::Build;
use server::titles::listing::{Details, TitleSource};
use ui::Language;
use ui::model::{BottomScreen, Key, TopScreen, Touch};

use super::{Fake, trusted};
use crate::app::App;
use crate::buttons::Buttons;
use crate::nav::tests::keep_guard;
use crate::nav::{Flow, Frame, Keys, Nav};
use crate::platform::Platform;
use crate::view::View;
use crate::whole::FsExt;

/// Where the card of the test `name` lives.
pub fn root(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/app-unit").join(name)
}

/// An empty card for the test `name`, apart from others.
pub fn card(name: &str) -> Arc<dyn Fs> {
    let root = root(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    Arc::new(HostFs::new(&root).unwrap())
}

/// Writes the Store's note `text`, each file as it stands.
pub fn write_note(sd: &dyn Fs, text: &str) {
    let line = |line: &str| match line.strip_prefix("+\t").map(|path| sd.stat(path).unwrap()) {
        Some(found) => format!("{line}\t{}/{}\n", found.size, found.mtime.unwrap()),
        None => format!("{line}\n"),
    };
    sd.mkdirs(server::paths::parent(STORE_FILE)).unwrap();
    sd.write_all(STORE_FILE, text.lines().map(line).collect::<String>().as_bytes()).unwrap();
}

/// Settings with every first-start question answered.
pub fn answered() -> Settings {
    let mut settings = Settings::default();
    Question::ALL.into_iter().for_each(|question| settings.answer(question, Answer::Keep));
    settings
}

/// A draw that spells `pin`.
fn spelling(pin: &str) -> impl FnMut(&mut [u8]) -> io::Result<()> {
    let number: u32 = pin.parse().unwrap();
    move |bytes| {
        bytes.fill(0);
        bytes[..4].copy_from_slice(&number.to_be_bytes());
        Ok(())
    }
}

/// A title manager holding `builds`.
struct Manager(Vec<Build>);

impl TitleSource for Manager {
    fn builds(&self, media: Media) -> io::Result<Vec<Build>> {
        Ok(self.0.iter().copied().filter(|build| build.media == media).collect())
    }

    fn build(&self, id: u64, media: Media) -> io::Result<Option<Build>> {
        Ok(self.0.iter().find(|build| build.id == id && build.media == media).copied())
    }

    fn named(&self, _build: &Build) -> io::Result<server::platform::Named> {
        Err(io::ErrorKind::NotFound.into())
    }

    fn details(&self, _build: &Build) -> Details {
        Details::default()
    }
}

/// The app started on a card, and its screens.
pub struct Bench {
    pub app: App,
    pub view: View,
    pub nav: Nav,
    /// The console under the app.
    pub fake: Arc<Fake>,
}

impl Bench {
    /// Starts on the card `name`, holding `settings` if any.
    pub fn new(name: &str, settings: Option<&Settings>) -> Bench {
        let sd = card(name);
        if let Some(settings) = settings {
            sd.mkdirs(dirs::APP).unwrap();
            settings.save(sd.as_ref(), Formats::default()).unwrap();
        }
        Bench::on(sd)
    }

    /// Starts on a card whose settings file cannot be read.
    pub fn unreadable(name: &str) -> Bench {
        let sd = card(name);
        let huge = vec![b'#'; 0x2_0000];
        sd.mkdirs(dirs::APP).unwrap();
        sd.write_all(SETTINGS_FILE, &huge).unwrap();
        Bench::on(sd)
    }

    pub fn on(sd: Arc<dyn Fs>) -> Bench {
        Bench::on_fake(sd, Fake::new())
    }

    pub fn on_fake(sd: Arc<dyn Fs>, fake: Fake) -> Bench {
        let fake = Arc::new(fake);
        Bench::with(App::new(fake.clone(), sd), fake)
    }

    /// Starts answered with `settings` on an old 3DS.
    pub fn old_3ds(name: &str, settings: &Settings) -> Bench {
        let sd = card(name);
        sd.mkdirs(dirs::APP).unwrap();
        settings.save(sd.as_ref(), Formats::default()).unwrap();
        Bench::on_fake(sd, Fake { is_new_3ds: false, ..Fake::new() })
    }

    /// Starts answered, games' saves as folders in `saves`.
    pub fn keeping_saves(name: &str, saves: PathBuf) -> Bench {
        let sd = card(name);
        sd.mkdirs(dirs::APP).unwrap();
        answered().save(sd.as_ref(), Formats::default()).unwrap();
        let mut fake = Fake::new();
        fake.host.saves = Some(saves);
        Bench::on_fake(sd, fake)
    }

    /// The app on `fake`, trusting the tests' keys.
    pub fn on_console(name: &str, settings: &Settings, fake: Fake) -> Bench {
        Bench::on_card(card(name), settings, fake)
    }

    /// The console on `sd`, which holds `settings`.
    pub fn on_card(sd: Arc<dyn Fs>, settings: &Settings, fake: Fake) -> Bench {
        sd.mkdirs(dirs::APP).unwrap();
        settings.save(sd.as_ref(), Formats::default()).unwrap();
        let fake = Arc::new(fake);
        Bench::with(App::trusting(fake.clone(), sd, trusted()), fake)
    }

    /// The screens of `app`, which runs on `fake`.
    pub fn with(mut app: App, fake: Arc<Fake>) -> Bench {
        // Other tests' jobs must not wake this app.
        app.signals = Box::leak(Box::default());
        // The console starts lit.
        app.state.show_screens(true);
        let view = View::new(app.plat.as_ref());
        let nav = Nav::starting(&app);
        Bench { app, view, nav, fake }
    }

    /// Lists the titles `ids` as installed on `media`.
    pub fn list_titles(&self, ids: impl IntoIterator<Item = u64>, media: Media) {
        self.list_versioned(ids.into_iter().map(|id| (id, 0)), media);
    }

    /// Lists `(id, version)` titles as installed on `media`.
    pub fn list_versioned(&self, titles: impl IntoIterator<Item = (u64, u16)>, media: Media) {
        let builds = titles.into_iter().map(|(id, version)| Build { id, media, version, size: 0 }).collect();
        self.fake.listing().list(&Manager(builds), None).unwrap();
    }

    pub fn list_versions(&self, items: impl IntoIterator<Item = (u64, u16)>, media: Media) {
        self.list_versioned(items, media);
    }

    pub fn keys(&mut self, keys: &Keys) -> Flow {
        keep_guard(&mut self.nav);
        self.nav.handle(&mut self.app, &self.view, keys)
    }

    /// A button pressed and let go, as nav sees it.
    pub fn press(&mut self, key: Key) -> Flow {
        let bit = Buttons::from(key);
        self.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), 0), None))
    }

    pub fn tap(&mut self, touch: Touch) -> Flow {
        let none = Buttons::empty();
        self.keys(&Keys::new(none, none, none, (none, 0), Some(touch)))
    }

    pub fn screens(&mut self) -> (TopScreen, BottomScreen) {
        self.screens_at(self.app.state.now())
    }

    /// No time passes for the app from here on.
    pub fn hold_clock(&self) {
        self.app.state.hold_clock(Some(Instant::now()));
    }

    /// Both screens as a frame built at `now` shows them.
    pub fn screens_at(&mut self, now: Instant) -> (TopScreen, BottomScreen) {
        let frame = Frame { now, ..Frame::new(&self.app, &self.view) };
        self.nav.screens(&frame)
    }

    /// Both screens once every reading not held back is shown.
    pub fn screens_at_rest(&mut self) -> (TopScreen, BottomScreen) {
        loop {
            let screens = self.screens();
            self.fake.workers.settle_lanes(&self.fake.lane_pause);
            // One that ended since the last look may be unseen.
            if !self.app.signals.take_finished() {
                return screens;
            }
        }
    }

    /// The newest log line.
    pub fn logged(&self) -> String {
        self.app.state.with_log_since(0, |mut fresh| {
            fresh.lines.next_back().map_or_default(|line| line.text(Language::DEFAULT.locale()))
        })
    }

    /// Home shows `pin` until a window past the next.
    pub fn show_pin(&self, pin: &str) {
        let shown = self.app.state.page_pin(Instant::now() + PIN_TURN, spelling(pin));
        assert_eq!(shown.unwrap().map(|shown| shown.pin.to_string()), Some(pin.to_string()));
    }

    /// Home shows `pin` as the NAND PIN, taken now.
    pub fn show_nand_pin(&self, pin: &str) {
        let shown = self.app.state.nand_pin(Instant::now() + PIN_TURN, spelling(pin));
        assert_eq!(shown.unwrap().map(|shown| shown.pin.to_string()), Some(pin.to_string()));
    }

    /// The text of the toast raised last, if any.
    pub fn toast(&self) -> Option<String> {
        self.app.refusals.take_toast().map(|raised| raised.text())
    }
}
