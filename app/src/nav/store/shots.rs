//! An app's screenshots, fetched one at a time.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::failure::Fault;
use server::homebrew::fetch::Trust;
use server::store::details::Shot;
use ui::Label;
use ui::model::controls::picture::{BACK, SCREENS};
use ui::model::{Bottom, Line, Notice, PictureControls, PictureSwitch, ShotScreen, StoreSection, Tone, Top};
use ui::palette::MATTE;
use ui::picture::{self, Picture, PictureError};
use ui::screens::TOP;

use super::placing::Source;
use super::{Page, State, orders};
use crate::app::App;
use crate::language;
use crate::nav::{Keys, Lane};

/// The largest screenshot fetched, in bytes.
const MOST_PICTURE_BYTES: usize = 1 << 20;
/// Screenshots held: the one shown and those beside it.
const KEPT: usize = 3;

/// Why a screenshot does not show.
#[derive(Clone, Debug)]
enum Unshown {
    Fetch(Fault),
    Picture(PictureError),
}

impl Unshown {
    fn cause(&self) -> String {
        match self {
            Unshown::Fetch(fault) => language::cause(fault),
            Unshown::Picture(error) => language::string(error.label()),
        }
    }
}

/// A screenshot as the screens show it.
struct View {
    width: usize,
    height: usize,
    /// Whole on the top screen.
    fitted: Arc<[u16]>,
    /// The top and bottom screens of a picture of both.
    screens: Option<[Arc<[u16]>; 2]>,
}

impl View {
    fn of(picture: Picture) -> View {
        let (width, height) = (picture.width, picture.height);
        let fitted = picture.fit(TOP.0 as usize, TOP.1 as usize, MATTE).into();
        let screens = picture.into_screens().ok().map(|screens| [screens.top, screens.bottom]);
        View { width, height, fitted, screens }
    }
}

struct Fetched {
    link: String,
    view: Result<View, Unshown>,
}

/// The screenshots page.
#[derive(Default)]
pub struct Shots {
    /// The one shown, of the app's list.
    at: usize,
    /// Y shows a picture of both screens on one.
    is_whole: bool,
    kept: Vec<Fetched>,
    lane: Lane<Fetched>,
    /// Ends the fetch under way.
    is_closed: Arc<AtomicBool>,
}

impl Source {
    fn picture(&self, link: &str) -> Result<View, Unshown> {
        let mut web = self.plat.downloads(Trust::Public);
        let bytes = self.fetched(web.as_mut(), link, MOST_PICTURE_BYTES).map_err(Unshown::Fetch)?;
        picture::decode(&bytes, MATTE).map(View::of).map_err(Unshown::Picture)
    }
}

impl Shots {
    /// Starts at the first screenshot; those held go.
    fn open(&mut self) {
        self.close();
        (self.at, self.is_whole) = (0, false);
    }

    fn close(&mut self) {
        self.is_closed.store(true, Ordering::Release);
        self.kept.clear();
    }

    fn view(&self, link: &str) -> Option<&Result<View, Unshown>> {
        self.kept.iter().find(|fetched| fetched.link == link).map(|fetched| &fetched.view)
    }

    /// Fetches the one shown, then the one after it.
    fn follow(&mut self, app: &App, shots: &[Shot]) {
        self.at = self.at.min(shots.len().saturating_sub(1));
        let near = shots.iter().skip(self.at.saturating_sub(1)).take(KEPT);
        self.kept.extend(self.lane.take());
        self.kept.retain(|fetched| near.clone().any(|shot| shot.link == fetched.link));
        let next = shots.iter().skip(self.at).take(2).map(|shot| &shot.link);
        let Some(link) = next.into_iter().find(|link| self.view(link).is_none()) else { return };
        if !self.lane.is_free() {
            return;
        }
        self.is_closed = Arc::default();
        let (source, link) = (orders::source(app, self.is_closed.clone()), link.clone());
        self.lane.start(app, move || Fetched { view: source.picture(&link), link });
    }
}

impl State {
    /// Whether the cursor is on an app, not a game.
    pub(super) fn has_app(&self) -> bool {
        self.section == StoreSection::Homebrew && self.has_item()
    }

    /// Opens the opened app's screenshots, read or not.
    pub(super) fn open_shots(&mut self) {
        self.shots.open();
        self.page = Page::Shots { is_from_options: self.page == Page::Options };
    }

    /// Fetches the page's screenshot; a closed page keeps none.
    pub(super) fn follow_shots(&mut self, app: &App) {
        if !matches!(self.page, Page::Shots { .. }) {
            self.shots.close();
            return;
        }
        self.shots.follow(app, self.extras.shots());
    }

    /// The screenshot shown, once fetched.
    fn shown_shot(&self) -> Option<&Result<View, Unshown>> {
        self.shots.view(&self.extras.shots().get(self.shots.at)?.link)
    }

    /// Both its screens, while each shows on its own.
    fn split_shot(&self) -> Option<&[Arc<[u16]>; 2]> {
        let view = self.shown_shot()?.as_ref().ok()?;
        view.screens.as_ref().filter(|_| !self.shots.is_whole)
    }

    /// The pad steps, Y turns the screens, B goes back.
    pub(super) fn shots_input(&mut self, keys: &Keys, is_from_options: bool) {
        let last = self.extras.shots().len().saturating_sub(1);
        if keys.is_pressed(BACK.key) {
            self.page = Page::behind(is_from_options);
        } else if keys.is_pressed(SCREENS.key) {
            self.shots.is_whole = !self.shots.is_whole;
        } else {
            self.shots.at = self.shots.at.saturating_add_signed(keys.side as isize).min(last);
        }
    }

    /// What stands in for a screenshot not fetched.
    fn why_no_shot(&self) -> String {
        match self.extras.found() {
            Some(Err(fault)) => language::cause(fault),
            Some(Ok(extra)) if extra.shots.is_empty() => language::string(Label::EmptyNoShots),
            Some(Ok(_)) | None => language::string(Label::EmptyLoading),
        }
    }

    pub(super) fn shots_top(&self) -> Top {
        if let Some([top, _]) = self.split_shot() {
            return Top::Picture(top.clone());
        }
        let (title, line) = match self.shown_shot() {
            Some(Ok(view)) => return Top::Picture(view.fitted.clone()),
            Some(Err(why)) => (Label::ShotNotShown, why.cause()),
            None => (Label::StoreShots, self.why_no_shot()),
        };
        let lines = vec![Line::new(line, Tone::Muted)];
        Top::Notice(Notice {
            title: language::string(title),
            lines,
            progress: None,
            actions: Vec::new(),
            pressed: None,
        })
    }

    pub(super) fn shots_bottom(&self) -> Bottom {
        if let Some([_, bottom]) = self.split_shot() {
            return Bottom::Shot(ShotScreen { rows: bottom.clone() });
        }
        let (at, shots) = (self.shots.at, self.extras.shots());
        let view = self.shown_shot().and_then(|view| view.as_ref().ok());
        let caption = shots.get(at).map_or_default(|shot| shot.caption.clone());
        let place = [at + 1, shots.len()].map(|count| language::count(count as u64));
        let position = language::fill(Label::PositionOf, &[&place[0], &place[1]]);
        Bottom::Picture(PictureControls {
            name: caption,
            position: if shots.is_empty() { String::new() } else { position },
            facts: view.map(|view| format!("{} × {}", view.width, view.height)).into_iter().collect(),
            folder: self.options_head(),
            has_previous: at > 0,
            has_next: at + 1 < shots.len(),
            has_options: false,
            switch: view.and_then(|view| view.screens.as_ref()).map(|_| PictureSwitch::Screens),
            zoom: None,
        })
    }
}
