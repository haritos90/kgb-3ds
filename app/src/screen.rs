//! Both screens: the first frame, then only what changed.

use std::io;
use std::time::Instant;

use server::config::{Screenshots, Theme};
use server::failure::{Failure, Fault};
use server::paths;
use server::platform::{Fs, Worker};
use server::screenshot::{self, Part, Press, Progress};
use server::state::{Note, State};
use server::time;
use server::toast::Toast;
use ui::bmp;
use ui::model::{Bottom, BottomScreen, Home, HomeControls, Serve, Tab, Tone, Top, TopScreen};
use ui::palette::{MATTE, ThemePalette};
use ui::picture::Picture;
use ui::screens::{self, Cover};
use ui::slide::{self, Rows, Run, Slide};
use ui::{Canvas, Label};

use crate::app::App;
use crate::language;
use crate::mirror::{Mirror, Seen};
use crate::nav::Lane;
use crate::period::NOTE_SHOWN;
use crate::toast::{self, Raised, Shown};
use crate::update::{self, Phase};
use crate::whole::FsExt;
use server::mirror::Withheld;

/// One of the two screens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Bottom,
}

/// Where pictures are shown: the console's screens, or a test's.
pub trait Glass {
    /// Copies `runs` to `side`'s buffer, then shows it.
    fn show<'a>(&self, side: Side, runs: impl Iterator<Item = Run<'a>>);
}

/// Shows all of `canvas` on `side`.
fn present(glass: &impl Glass, side: Side, canvas: &Canvas) {
    glass.show(side, std::iter::once(Run { pixels: canvas.pixels(), at: 0 }));
}

/// The background of `theme` as a screen pixel.
pub fn background(theme: Theme) -> u16 {
    let mut dot = Canvas::new(1, 1);
    dot.clear(theme.palette().surface);
    dot.pixel(0, 0)
}

/// The first frame: an empty Home, or the update notice.
fn boot(is_updated: bool) -> (TopScreen, BottomScreen) {
    let status = ui::model::Status { version: server::VERSION.into(), ..Default::default() };
    if is_updated {
        return update::screens(&Phase::Starting, status, Tab::Home);
    }
    let home = Home {
        serve: Serve::Waiting,
        note: String::new(),
        address: language::string(Label::BootStarting),
        second: String::new(),
        pin: None,
        nand_pin: None,
        clock: None,
        facts: Vec::new(),
        log: std::sync::Arc::new([]),
    };
    let controls = HomeControls {
        is_serving: false,
        stops_server: false,
        is_online: true,
        detail: language::string(Label::BootStarting),
        detail_tone: Tone::Muted,
        model: String::new(),
        devices: Vec::new(),
    };
    let top =
        TopScreen { status, body: Top::Home(home), hints: Vec::new(), has_tabs: false, screenshot: None, held: None };
    (top, BottomScreen { tab: Tab::Home, body: Bottom::Home(controls), prompt: None, flow: None, held: None })
}

/// The toast of a finished screenshot.
fn of_screenshot(saved: &io::Result<Vec<String>>) -> Shown {
    let now = Instant::now();
    match saved {
        Ok(paths) => {
            let toast = if paths.len() > 1 { Toast::ScreenshotsSaved } else { Toast::ScreenshotSaved };
            Shown::raise(toast, &[paths.first().map_or("", |path| paths::parent(path))], now)
        }
        Err(error) => Shown::raise(Toast::ScreenshotNotSaved, &[&language::cause(&Fault::of_io(error))], now),
    }
}

/// One screen alone as a picture.
fn alone(canvas: &Canvas) -> Picture {
    Picture::from_screens(canvas, &Canvas::new(canvas.w, 0), MATTE)
}

/// The pictures `layout` saves, as `screenshot::parts` orders them.
fn pictures(layout: Screenshots, top: &Canvas, bottom: &Canvas) -> Vec<Picture> {
    let picture = |part: &Part| match part {
        Part::Both => Picture::from_screens(top, bottom, MATTE),
        Part::Top => alone(top),
        Part::Bottom => alone(bottom),
    };
    screenshot::parts(layout).iter().map(picture).collect()
}

/// Writes the pictures into `folder`; gives the paths.
fn save(sd: &dyn Fs, folder: &str, layout: Screenshots, pictures: &[Picture]) -> io::Result<Vec<String>> {
    sd.mkdirs(folder)?;
    let stamp = time::file_stamp(time::now());
    let path = |name: &str| paths::join(folder, name);
    let names = screenshot::free_names(&stamp, layout, |name| sd.stat(&path(name)).is_ok())?;
    let paths: Vec<String> = names.iter().map(|name| path(name)).collect();
    for (path, picture) in paths.iter().zip(pictures) {
        let mut file = sd.create(path, Some(bmp::file_bytes(picture)))?;
        file.write(&bmp::encode(picture))?;
        file.finish()?;
    }
    Ok(paths)
}

/// The old pictures, kept while a tab change slides.
struct Sliding {
    slide: Slide,
    top: Vec<u16>,
    bottom: Vec<u16>,
    /// Whether the old top picture drew the status bar.
    was_barred: bool,
}

/// A copy of `canvas`'s pixels; none when memory runs short.
fn copied(canvas: &Canvas) -> Option<Vec<u16>> {
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(canvas.pixels().len()).ok()?;
    pixels.extend_from_slice(canvas.pixels());
    Some(pixels)
}

pub struct Screens {
    top: Canvas,
    bottom: Canvas,
    theme: Theme,
    /// Held only while a change of tab slides.
    sliding: Option<Sliding>,
    /// What each screen shows; none forces a redraw.
    shown_top: Option<TopScreen>,
    shown_bottom: Option<BottomScreen>,
    /// The screenshot being written, then where it went.
    screenshot: Lane<io::Result<Vec<String>>>,
    progress: Progress,
    note: Option<Shown>,
    mirror: Mirror,
    /// The screens are dark: drawn for a page, never shown.
    is_unseen: bool,
    /// What the canvases keep from pages; none while unwatched.
    withheld: Option<Withheld>,
    /// What hides the PIN the top canvas holds from them.
    cover: Option<Cover>,
}

const _: () = assert!(size_of::<Screens>() <= 2048);

impl Default for Screens {
    fn default() -> Screens {
        let ((top_w, top_h), (bottom_w, bottom_h)) = (screens::TOP, screens::BOTTOM);
        Screens {
            top: Canvas::new(top_w, top_h),
            bottom: Canvas::new(bottom_w, bottom_h),
            theme: Theme::default(),
            sliding: None,
            shown_top: None,
            shown_bottom: None,
            screenshot: Lane::default(),
            progress: Progress::default(),
            note: None,
            mirror: Mirror::default(),
            is_unseen: false,
            withheld: None,
            cover: None,
        }
    }
}

impl Screens {
    /// Draws the top screen; only what changed when it can.
    fn draw_top(&mut self, glass: &impl Glass, screen: &TopScreen) {
        // Under a note the screen is drawn whole.
        let shown = self.shown_top.as_ref().filter(|_| self.note.is_none());
        if !shown.is_some_and(|shown| screens::redraw_top(&mut self.top, shown, screen)) {
            screens::draw_top(&mut self.top, screen);
        }
        if let Some(note) = &self.note {
            screens::draw_note(&mut self.top, &note.text, note.tone);
        }
        let is_judged = self.withheld.is_some();
        // Measured and kept only while pages may get it.
        self.cover = if is_judged { screens::pin_cover(&self.top, screen) } else { None };
        self.mirror.drawn(Side::Top, is_judged);
        if self.sliding.is_none() && !self.is_unseen {
            present(glass, Side::Top, &self.top);
        }
    }

    /// Draws the bottom screen; only what changed when it can.
    fn draw_bottom(&mut self, glass: &impl Glass, screen: &BottomScreen) {
        let shown = self.shown_bottom.as_ref().filter(|_| self.note.is_none());
        if !shown.is_some_and(|shown| screens::redraw_bottom(&mut self.bottom, shown, screen)) {
            screens::draw_bottom(&mut self.bottom, screen);
        }
        if let Some(note) = &self.note {
            screens::draw_note(&mut self.bottom, &note.text, note.tone);
        }
        self.mirror.drawn(Side::Bottom, self.withheld.is_some());
        if self.sliding.is_none() && !self.is_unseen {
            present(glass, Side::Bottom, &self.bottom);
        }
    }

    /// Shows the first frame; the loop's first one replaces it.
    pub fn boot(&mut self, glass: &impl Glass, is_updated: bool) {
        self.follow_language();
        let (top, bottom) = boot(is_updated);
        self.draw_top(glass, &top);
        self.draw_bottom(glass, &bottom);
    }

    /// Draws each screen that differs from what it shows.
    pub fn show(&mut self, glass: &impl Glass, top: TopScreen, bottom: BottomScreen) {
        let started = Instant::now();
        self.follow_language();
        self.follow_note(started);
        if self.shown_top.as_ref() != Some(&top) {
            self.draw_top(glass, &top);
            self.shown_top = Some(top);
        }
        if self.shown_bottom.as_ref() != Some(&bottom) {
            self.draw_bottom(glass, &bottom);
            self.shown_bottom = Some(bottom);
        }
        self.mirror.drew(started.elapsed());
    }

    /// Darkens both screens as last drawn by `share` of 255.
    pub fn dim(&mut self, glass: &impl Glass, share: u32) {
        self.top.dim(share);
        self.bottom.dim(share);
        present(glass, Side::Top, &self.top);
        present(glass, Side::Bottom, &self.bottom);
        self.mirror.faded();
        // The canvases no longer show their models.
        self.forget();
    }

    /// Draws in `theme` from the next frame on.
    pub fn set_theme(&mut self, theme: Theme) {
        if theme != self.theme {
            self.theme = theme;
            self.top.set_palette(theme.palette());
            self.bottom.set_palette(theme.palette());
            self.forget();
        }
    }

    /// Draws in the current language and marks; a change redraws.
    fn follow_language(&mut self) {
        let locale = language::locale();
        if locale != self.top.locale() {
            self.top.set_locale(locale);
            self.bottom.set_locale(locale);
            self.forget();
        }
    }

    /// Makes the next frame draw both screens again, unslid.
    pub fn forget(&mut self) {
        self.shown_top = None;
        self.shown_bottom = None;
        self.sliding = None;
    }

    /// Slides the shown pictures out as the next come in.
    pub fn slide(&mut self, slide: Option<Slide>) {
        if let Some(slide) = &slide {
            self.mirror.slid(slide.toward());
        }
        let was_barred = self.shown_top.as_ref().is_some_and(screens::has_status_bar);
        let sliding =
            |slide| Some(Sliding { slide, top: copied(&self.top)?, bottom: copied(&self.bottom)?, was_barred });
        self.sliding = slide.filter(|_| !self.is_unseen).and_then(sliding);
    }

    /// Draws for watching pages alone: the screens are dark.
    pub fn set_unseen(&mut self, is_unseen: bool) {
        // Lit again: the screens missed what was drawn meanwhile.
        if self.is_unseen && !is_unseen {
            self.forget();
        }
        self.is_unseen = is_unseen;
    }

    /// Whether both canvases hold what they last drew.
    pub fn holds_pictures(&self) -> bool {
        self.shown_top.is_some() && self.shown_bottom.is_some()
    }

    /// Keeps the screens next drawn from pages; none while unwatched.
    pub fn withhold(&mut self, withheld: Option<Withheld>) {
        self.withheld = withheld;
    }

    /// Judges the screens next drawn, only while pages may watch.
    pub fn judge(&mut self, state: &State, withheld: impl FnOnce() -> Withheld) {
        self.withhold(state.keeps_pictures().then(withheld));
    }

    /// Bytes held for pages: the mirror's and the cover's.
    #[cfg(test)]
    pub fn held_bytes(&self) -> usize {
        self.mirror.held_bytes() + self.cover.as_ref().map_or(0, Cover::bytes)
    }

    /// Hands watching pages the canvases when a picture is due.
    pub fn publish(&mut self, state: &State, seen: Seen, now: Instant, is_forced: bool) {
        // Canvases drawn before the page PIN changed are drawn again.
        if self.mirror.follow_pin(state) {
            self.forget();
        }
        if !state.keeps_pictures() {
            // Nobody may watch: the verdict and cover go too.
            (self.withheld, self.cover) = (None, None);
            self.mirror.unjudged();
        } else if self.withheld.is_none() {
            // Judged and covered from the next frame's draw.
            self.forget();
        }
        let seen = Seen { withheld: self.withheld.unwrap_or_default(), ..seen };
        let screens = [self.top.pixels(), self.bottom.pixels()];
        self.mirror.publish(state, screens, self.cover.as_ref(), seen, now, is_forced);
    }

    /// Shows the slide's next frame; a press ends it.
    pub fn step(&mut self, glass: &impl Glass, is_pressed: bool) {
        let Some(sliding) = &mut self.sliding else { return };
        if is_pressed {
            sliding.slide.stop();
        }
        let Some(step) = sliding.slide.next() else { return self.settle(glass) };
        let kept = self.shown_bottom.as_ref().map_or(Rows::NONE, screens::slide_kept);
        let kept_top =
            self.shown_top.as_ref().map_or(Rows::NONE, |top| screens::slide_kept_top(sliding.was_barred, top));
        let top = slide::runs(&sliding.top, &self.top, kept_top, step.offset(self.top.w));
        glass.show(Side::Top, top);
        let bottom = slide::runs(&sliding.bottom, &self.bottom, kept, step.offset(self.bottom.w));
        glass.show(Side::Bottom, bottom);
    }

    /// Ends a slide, showing the new pictures whole.
    fn settle(&mut self, glass: &impl Glass) {
        if self.sliding.take().is_some() {
            present(glass, Side::Top, &self.top);
            present(glass, Side::Bottom, &self.bottom);
        }
    }

    /// Whether a note or a screenshot changes the screens soon.
    pub fn is_moving(&self) -> bool {
        self.note.is_some() || !self.screenshot.is_free()
    }

    /// The bottom screen as shown, to place a tap on.
    pub fn shown_bottom(&self) -> Option<&BottomScreen> {
        self.shown_bottom.as_ref()
    }

    /// Whether a held key lights either screen.
    fn is_lit(&self) -> bool {
        self.shown_top.as_ref().is_some_and(|top| top.held.is_some())
            || self.shown_bottom.as_ref().is_some_and(|bottom| bottom.held.is_some())
    }

    /// Draws the screens again as last shown, with no light.
    fn redraw(&mut self, glass: &impl Glass) {
        if let Some(top) = self.shown_top.take() {
            let top = TopScreen { held: None, ..top };
            self.draw_top(glass, &top);
            self.shown_top = Some(top);
        }
        if let Some(bottom) = self.shown_bottom.take() {
            let bottom = BottomScreen { held: None, ..bottom };
            self.draw_bottom(glass, &bottom);
            self.shown_bottom = Some(bottom);
        }
    }

    /// Shows `label` over both screens for a moment.
    pub fn note(&mut self, label: Label) {
        self.note = Some(Shown::plain(label, NOTE_SHOWN, Instant::now()));
        self.forget();
    }

    /// Shows `raised` over both screens for its time.
    pub fn raise(&mut self, raised: &Raised) {
        self.note = Some(Shown::raised(raised, Instant::now()));
        self.forget();
    }

    /// Follows the screenshot; puts an old note away.
    fn follow_note(&mut self, now: Instant) {
        if let Some(saved) = self.screenshot.take() {
            self.progress.finish();
            self.note = Some(of_screenshot(&saved));
            return self.forget();
        }
        let mut changed = self.note.as_ref().is_some_and(|note| note.is_over(now));
        if changed {
            self.note = None;
        }
        if self.note.as_ref().is_none_or(Shown::is_pending) {
            let wanted = self.progress.wait(now).map(toast::of_wait);
            if self.note.as_ref().and_then(|note| note.toast) != wanted {
                self.note = wanted.map(|wanted| Shown::raise(wanted, &[], now));
                changed = true;
            }
        }
        if changed {
            self.forget();
        }
    }

    /// Saves both screens as drawn; the card is written meanwhile.
    pub fn shoot(&mut self, glass: &impl Glass, app: &App) {
        if self.progress.press(Instant::now()) == Press::Busy {
            return;
        }
        // Notes and lights stay out of the picture.
        if self.note.take().is_some() || self.is_lit() {
            self.redraw(glass);
        }
        let (layout, folder) = {
            let settings = app.state.settings();
            (settings.screenshots, settings.screenshot_folder)
        };
        let pictures = pictures(layout, &self.top, &self.bottom);
        let (sd, state) = (app.sd.clone(), app.state.clone());
        let job = move || {
            let began = Instant::now();
            let paths = save(sd.as_ref(), folder.as_str(), layout, &pictures);
            let took = began.elapsed();
            match &paths {
                Ok(paths) => state.log(Note::screenshot_saved(took, paths)),
                Err(error) => state.log(Note::screenshot_not_saved(error)),
            }
            paths
        };
        if !self.screenshot.start_as(app, Worker::Screenshot, job) {
            self.progress.finish();
            let refused = Failure::NoThread.io(io::ErrorKind::Other);
            app.state.log(Note::screenshot_not_saved(&refused));
            self.note = Some(of_screenshot(&Err(refused)));
            self.forget();
        }
    }
}

#[cfg(test)]
mod tests;
