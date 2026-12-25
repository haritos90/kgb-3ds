//! Pictures of both screens, saved with every PIN covered.

use std::io;
use std::time::Instant;

use server::card::Gathered;
use server::config::Screenshots;
use server::failure::{Failure, Fault};
use server::paths;
use server::platform::{Fs, Worker};
use server::screenshot::{self, Part, Press};
use server::state::{Note, State};
use server::time;
use server::toast::Toast;
use server::undo::{Cluster, Room};
use ui::model::{BottomScreen, TopScreen};
use ui::palette::MATTE;
use ui::picture::Picture;
use ui::{Canvas, bmp, screens};

use super::Screens;
use crate::app::App;
use crate::language;
use crate::nav::starred;
use crate::remote::Source;
use crate::toast::Shown;
use crate::whole::FsExt;

/// A withheld screen's pixels, as watching pages get them.
const NOTHING: u32 = 0;

/// The toast of a finished screenshot.
pub(super) fn toast(saved: &io::Result<Vec<String>>) -> Shown {
    let now = Instant::now();
    match saved {
        Ok(paths) => {
            let toast = if paths.len() > 1 { Toast::ScreenshotsSaved } else { Toast::ScreenshotSaved };
            Shown::raise(toast, &[paths.first().map_or("", |path| paths::parent(path))], now)
        }
        Err(error) => Shown::raise(Toast::ScreenshotNotSaved, &[&Fault::of_io(error).cause(language::current())], now),
    }
}

/// One screen alone as a picture.
fn alone(canvas: &Canvas) -> io::Result<Picture> {
    Picture::from_screens(canvas, &Canvas::new(canvas.w, 0), MATTE)
}

/// The pictures `layout` saves, as `screenshot::parts` orders them.
fn pictures(layout: Screenshots, top: &Canvas, bottom: &Canvas) -> io::Result<Vec<Picture>> {
    let picture = |part: &Part| match part {
        Part::Both => Picture::from_screens(top, bottom, MATTE),
        Part::Top => alone(top),
        Part::Bottom => alone(bottom),
    };
    screenshot::parts(layout).iter().map(picture).collect()
}

/// Writes the pictures into `folder`; gives the paths.
fn save(
    sd: &dyn Fs,
    state: &State,
    folder: &str,
    layout: Screenshots,
    pictures: &[Picture],
) -> io::Result<Vec<String>> {
    sd.mkdirs(folder)?;
    let stamp = time::file_stamp(time::now());
    let path = |name: &str| paths::join(folder, name);
    let names = screenshot::free_names(&stamp, layout, |name| sd.stat(&path(name)).is_ok())?;
    let paths: Vec<String> = names.iter().map(|name| path(name)).collect();
    let held = Cluster::of(sd).all(&mut pictures.iter().map(|picture| Some(bmp::file_bytes(picture))));
    let room = Room::plan(sd, state, held, 0)?;
    for (path, picture) in paths.iter().zip(pictures) {
        let mut file = room.open(sd, path, 0, bmp::file_bytes(picture))?;
        let mut gathered = Gathered::new(file.as_mut());
        bmp::write(picture, |row| gathered.write(row))?;
        gathered.finish()?;
        file.finish()?;
    }
    Ok(paths)
}

impl Screens {
    /// Asks for a picture of the screens, for `by`'s keys.
    pub fn shoot(&mut self, by: Source) {
        self.asked = Some(by);
    }

    /// Saves the picture asked for once both screens are drawn.
    pub fn save_shot(&mut self, app: &App) {
        // Undrawn, nothing tells where a canvas shows a PIN.
        let Some(by) = self.asked.take_if(|_| self.shown_top.is_some() && self.shown_bottom.is_some()) else { return };
        if self.progress.press(Instant::now()) == Press::Busy {
            return;
        }
        let (layout, folder) = {
            let settings = app.state.settings();
            (settings.screenshots, settings.screenshot_folder)
        };
        self.pose(by);
        let started = pictures(layout, &self.top, &self.bottom).and_then(|pictures| {
            let (sd, state) = (app.sd.clone(), app.state.clone());
            let job = move || {
                let began = Instant::now();
                let paths = save(sd.as_ref(), &state, folder.as_str(), layout, &pictures);
                let took = began.elapsed();
                match &paths {
                    Ok(paths) => state.log(Note::screenshot_saved(took, paths)),
                    Err(error) => state.log(Note::screenshot_not_saved(error)),
                }
                paths
            };
            let is_started = self.screenshot.start_as(app, Worker::Screenshot, job);
            is_started.then_some(()).ok_or_else(|| Failure::NoThread.io(io::ErrorKind::Other))
        });
        if let Err(refused) = started {
            self.progress.finish();
            app.state.log(Note::screenshot_not_saved(&refused));
            self.note = Some(toast(&Err(refused)));
        }
    }

    /// Draws both canvases as `by`'s picture may hold them.
    fn pose(&mut self, by: Source) {
        let (Some(top), Some(bottom)) = (self.shown_top.take(), self.shown_bottom.take()) else { return };
        // Notes and lights stay out of the picture.
        self.note = None;
        let (mut top, mut bottom) = (TopScreen { held: None, ..top }, BottomScreen { held: None, ..bottom });
        starred::star(&mut top.body, &mut bottom.body, self.judged.reads);
        screens::draw_top(&mut self.top, &top);
        if let Some(cover) = screens::pin_cover(&self.top, &top) {
            cover.draw(&mut self.top);
        }
        screens::draw_bottom(&mut self.bottom, &bottom);
        if by == Source::Page {
            let withheld = self.judged.withheld;
            let kept = [(withheld.top, &mut self.top), (withheld.bottom, &mut self.bottom)];
            kept.into_iter().filter(|(is_withheld, _)| *is_withheld).for_each(|(_, canvas)| canvas.clear(NOTHING));
        }
        // The next frame draws the screens themselves again.
        self.mirror.unshown();
        self.forget();
    }
}
