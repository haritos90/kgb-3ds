//! An app's screenshots, fetched one at a time.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::failure::Fault;
use server::homebrew::fetch::Trust;
use server::store::details::{Shot, ShotLayout};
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
    fn of(picture: Picture, layout: ShotLayout) -> View {
        let (width, height) = (picture.width, picture.height);
        let fitted = picture.fit(TOP.0 as usize, TOP.1 as usize, MATTE).into();
        let split = match layout {
            ShotLayout::Auto => picture.into_screens(),
            ShotLayout::Ctr => picture.split_3ds(MATTE),
            ShotLayout::Ds => picture.split_ds(MATTE),
        };
        let screens = split.ok().map(|screens| [screens.top, screens.bottom]);
        View { width, height, fitted, screens }
    }
}

struct Fetched {
    link: String,
    layout: ShotLayout,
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
    fn picture(&self, link: &str, layout: ShotLayout) -> Result<View, Unshown> {
        let mut web = self.plat.downloads(Trust::Public);
        let bytes = self.fetched(web.as_mut(), link, MOST_PICTURE_BYTES).map_err(Unshown::Fetch)?;
        picture::decode(&bytes, MATTE).map(|picture| View::of(picture, layout)).map_err(Unshown::Picture)
    }
}

impl Shots {
    /// Starts at the first screenshot; those held go.
    fn open(&mut self) {
        self.close();
        (self.at, self.is_whole) = (0, false);
    }

    pub(super) fn close(&mut self) {
        self.is_closed.store(true, Ordering::Release);
        self.kept.clear();
    }

    fn view(&self, shot: &Shot) -> Option<&Result<View, Unshown>> {
        self.kept
            .iter()
            .find(|fetched| fetched.link == shot.link && fetched.layout == shot.layout)
            .map(|fetched| &fetched.view)
    }

    /// Fetches the one shown, then the one after it.
    fn follow(&mut self, app: &App, shots: &[Shot]) {
        self.at = self.at.min(shots.len().saturating_sub(1));
        let near = shots.iter().skip(self.at.saturating_sub(1)).take(KEPT);
        self.kept.extend(self.lane.take());
        self.kept.retain(|fetched| near.clone().any(|shot| shot.link == fetched.link && shot.layout == fetched.layout));
        if app.state.is_closing() {
            self.is_closed.store(true, Ordering::Release);
            return;
        }
        let next = shots.iter().skip(self.at).take(2);
        let Some(shot) = next.into_iter().find(|shot| self.view(shot).is_none()) else { return };
        if !self.lane.is_free() {
            return;
        }
        self.is_closed = Arc::default();
        let (source, link, layout) = (orders::source(app, self.is_closed.clone()), shot.link.clone(), shot.layout);
        self.lane.start(app, move || Fetched { view: source.picture(&link, layout), link, layout });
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
        let shots = self.active_shots().to_vec();
        self.shots.follow(app, &shots);
    }

    /// The screenshot shown, once fetched.
    fn shown_shot(&self) -> Option<&Result<View, Unshown>> {
        self.shots.view(self.active_shots().get(self.shots.at)?)
    }

    /// Both its screens, while each shows on its own.
    fn split_shot(&self) -> Option<&[Arc<[u16]>; 2]> {
        let view = self.shown_shot()?.as_ref().ok()?;
        view.screens.as_ref().filter(|_| !self.shots.is_whole)
    }

    /// The pad steps, Y turns the screens, B goes back.
    pub(super) fn shots_input(&mut self, keys: &Keys, is_from_options: bool) {
        let last = self.active_shots().len().saturating_sub(1);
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
        if self.section == StoreSection::Games {
            return self.why_no_game_shot();
        }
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
        let (at, shots) = (self.shots.at, self.active_shots());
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

#[cfg(test)]
mod tests {
    use std::io::Write;

    use ui::{Canvas, bmp};

    use super::*;
    use crate::tests::Bench;

    const SKY: u32 = 0x3070C0;
    const GRASS: u32 = 0x40A040;
    const SUN: u32 = 0xE0A020;

    fn pack_rgb(color: u32) -> u16 {
        let (red, green, blue) = ((color >> 16) & 0xFF, (color >> 8) & 0xFF, color & 0xFF);
        ((red >> 3) << 11 | (green >> 2) << 5 | blue >> 3) as u16
    }

    fn solid(width: usize, height: usize, color: u32) -> Picture {
        Picture::from_pixels(width, height, vec![pack_rgb(color); width * height]).unwrap()
    }

    /// A 400x480 picture whose sidebars carry unrelated pixels.
    fn noisy_ctr() -> Picture {
        let (mut top, mut bottom) = (Canvas::new(TOP.0, TOP.1), Canvas::new(320, 240));
        top.clear(SKY);
        bottom.clear(GRASS);
        let mut pixels = Picture::from_screens(&top, &bottom, MATTE).unwrap().pixels().to_vec();
        pixels[400 * 300 + 10] = pack_rgb(SUN);
        Picture::from_pixels(400, 480, pixels).unwrap()
    }

    fn bmp_bytes(picture: &Picture) -> Vec<u8> {
        let mut file = Vec::new();
        bmp::write(picture, |row| file.write_all(row)).unwrap();
        file
    }

    #[test]
    fn view_of_splits_each_shot_layout_by_provenance() {
        assert_eq!(ShotLayout::default(), ShotLayout::Auto);
        let (mut top, mut bottom) = (Canvas::new(TOP.0, TOP.1), Canvas::new(320, 240));
        top.clear(SKY);
        bottom.clear(GRASS);
        let clean = Picture::from_screens(&top, &bottom, MATTE).unwrap();
        assert!(View::of(clean, ShotLayout::Auto).screens.is_some());
        assert!(View::of(noisy_ctr(), ShotLayout::Auto).screens.is_none());
        let ctr = View::of(noisy_ctr(), ShotLayout::Ctr);
        assert!(ctr.screens.is_some());
        let thumb = View::of(solid(80, 96, SKY), ShotLayout::Ctr);
        let [thumb_top, thumb_bottom] = thumb.screens.expect("80x96 splits under Ctr");
        assert_eq!((thumb_top.len(), thumb_bottom.len()), (400 * 240, 320 * 240));
        let top_only = View::of(solid(400, 240, SKY), ShotLayout::Ctr);
        assert!((top_only.width, top_only.height) == (400, 240) && top_only.screens.is_none());
        assert!(View::of(solid(256, 384, SKY), ShotLayout::Auto).screens.is_none());
        let ds = View::of(solid(256, 384, SKY), ShotLayout::Ds);
        let [ds_top, ds_bottom] = ds.screens.expect("256x384 splits under Ds");
        assert_eq!((ds_top[0], ds_top[40], ds_top[360]), (pack_rgb(MATTE), pack_rgb(SKY), pack_rgb(MATTE)));
        assert_eq!((ds_bottom.len(), ds_bottom[0]), (320 * 240, pack_rgb(SKY)));
        let ds_single = View::of(solid(256, 192, SKY), ShotLayout::Ds);
        assert!((ds_single.width, ds_single.height) == (256, 192) && ds_single.screens.is_none());
    }

    #[test]
    fn shots_follow_fetches_and_splits_using_shot_layout() {
        let bench = Bench::new("store-shots-layout", None);
        let ctr_link = "https://example.com/ctr.bmp".to_string();
        let ds_link = "https://example.com/ds.bmp".to_string();
        bench.fake.serve(vec![
            (ctr_link.clone(), bmp_bytes(&noisy_ctr())),
            (ds_link.clone(), bmp_bytes(&solid(256, 384, SKY))),
        ]);
        let list = [
            Shot { link: ctr_link.clone(), caption: "CTR".into(), layout: ShotLayout::Ctr },
            Shot { link: ds_link, caption: "DS".into(), layout: ShotLayout::Ds },
        ];
        let mut shots = Shots::default();
        (0..3).for_each(|_| shots.follow(&bench.app, &list));
        assert!(shots.view(&list[0]).unwrap().as_ref().unwrap().screens.is_some());
        assert!(shots.view(&list[1]).unwrap().as_ref().unwrap().screens.is_some());
        let auto = [Shot { link: ctr_link, caption: "Auto".into(), layout: ShotLayout::Auto }];
        (0..2).for_each(|_| shots.follow(&bench.app, &auto));
        assert!(shots.view(&auto[0]).unwrap().as_ref().unwrap().screens.is_none());
    }

    #[test]
    fn shots_keeps_same_url_with_different_layouts_and_evicts_by_pair() {
        let bench = Bench::new("store-shots-same-url-layouts", None);
        let shared = "https://example.com/shared.bmp".to_string();
        let ds_link = "https://example.com/ds.bmp".to_string();
        let thumb_link = "https://example.com/thumb.bmp".to_string();
        bench.fake.serve(vec![
            (shared.clone(), bmp_bytes(&noisy_ctr())),
            (ds_link.clone(), bmp_bytes(&solid(256, 384, SKY))),
            (thumb_link.clone(), bmp_bytes(&solid(80, 96, GRASS))),
        ]);
        let list = [
            Shot { link: shared.clone(), caption: "CTR".into(), layout: ShotLayout::Ctr },
            Shot { link: shared, caption: "Auto".into(), layout: ShotLayout::Auto },
            Shot { link: ds_link, caption: "DS".into(), layout: ShotLayout::Ds },
            Shot { link: thumb_link, caption: "Thumb".into(), layout: ShotLayout::Ctr },
        ];
        let mut shots = Shots::default();
        // Both layouts of the shared URL coexist in cache.
        (0..3).for_each(|_| shots.follow(&bench.app, &list));
        assert_eq!(shots.kept.len(), 2);
        assert!(shots.view(&list[0]).unwrap().as_ref().unwrap().screens.is_some());
        assert!(shots.view(&list[1]).unwrap().as_ref().unwrap().screens.is_none());
        // Stepping once retains both shared layouts beside DS.
        shots.at = 1;
        (0..2).for_each(|_| shots.follow(&bench.app, &list));
        assert_eq!(shots.kept.len(), KEPT);
        assert!(shots.view(&list[0]).unwrap().as_ref().unwrap().screens.is_some());
        assert!(shots.view(&list[1]).unwrap().as_ref().unwrap().screens.is_none());
        assert!(shots.view(&list[2]).unwrap().as_ref().unwrap().screens.is_some());
        // Stepping past KEPT evicts Ctr while keeping Auto.
        shots.at = 2;
        (0..2).for_each(|_| shots.follow(&bench.app, &list));
        assert_eq!(shots.kept.len(), KEPT);
        assert!(shots.view(&list[0]).is_none());
        assert!(shots.view(&list[1]).unwrap().as_ref().unwrap().screens.is_none());
        assert!(shots.view(&list[2]).unwrap().as_ref().unwrap().screens.is_some());
        assert!(shots.view(&list[3]).unwrap().as_ref().unwrap().screens.is_some());
    }

    #[test]
    fn shots_follow_skips_fetches_while_closing() {
        let bench = Bench::new("store-shots-closing", None);
        let link = "https://example.com/gba.bmp".to_string();
        bench.fake.serve(vec![(link.clone(), bmp_bytes(&solid(240, 160, SKY)))]);
        let list = [Shot { link, caption: String::new(), layout: ShotLayout::Auto }];
        assert!(bench.app.state.begin_closing());
        let spawns = bench.fake.lane_spawns.load(Ordering::Acquire);
        let mut shots = Shots::default();
        shots.follow(&bench.app, &list);
        assert!(shots.is_closed.load(Ordering::Acquire));
        assert!(shots.view(&list[0]).is_none());
        assert_eq!(bench.fake.lane_spawns.load(Ordering::Acquire), spawns);
        assert!(bench.fake.host.sites.asked().is_empty());
    }
}
