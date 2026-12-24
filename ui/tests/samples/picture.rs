//! The picture view, and the note a screenshot leaves.

use std::io::Write;
use std::sync::{Arc, OnceLock};

use ui::Canvas;
use ui::bmp;
use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Command, Hint, Key, Line, Notice, PictureControls, PictureSwitch, Seen, ShotScreen, Tab,
    Tone, Top, TopScreen, Zooming,
};
use ui::palette::MATTE;
use ui::picture::{Pan, Picture, Scale, View, Zoom};
use ui::screens::{BOTTOM, PICTURE_WINDOW, TOP};

use super::{browse, browse_bottom, home, home_top, own, settings, status};

/// A 24-bit BMP, bottom row first.
fn bmp(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut file = b"BM".to_vec();
    file.extend([0; 8]);
    file.extend(54u32.to_le_bytes());
    file.extend(40u32.to_le_bytes());
    file.extend(width.to_le_bytes());
    file.extend(height.to_le_bytes());
    file.extend([1, 0, 24, 0]);
    file.extend([0; 24]);
    let stride = (width * 3).next_multiple_of(4) - width * 3;
    let pixel = &pixel;
    let row = |y: u32| (0..width).flat_map(move |x| pixel(x, y)).chain((0..stride).map(|_| 0));
    file.extend((0..height).flat_map(row));
    file
}

/// `rows` over the whole top screen.
pub(super) fn whole(rows: Arc<[u16]>) -> TopScreen {
    TopScreen {
        status: status(),
        body: Top::Picture(rows),
        hints: Vec::new(),
        has_tabs: false,
        screenshot: None,
        held: None,
    }
}

fn shown(file: &[u8], scale: Scale) -> TopScreen {
    whole(ui::picture::decode(file, MATTE).unwrap().scaled(400, 240, scale, MATTE).into())
}

/// A photo-sized gradient, through the real decoder.
fn top() -> TopScreen {
    whole(photo().scaled(400, 240, Scale::Real, MATTE).into())
}

/// The 640 by 480 photo, decoded once for every sample.
fn photo() -> &'static Picture {
    static PHOTO: OnceLock<Picture> = OnceLock::new();
    PHOTO.get_or_init(|| {
        let (width, height) = (640, 480);
        let file = bmp(width, height, |x, y| [(x * 255 / width) as u8, (y * 255 / height) as u8, 96]);
        ui::picture::decode(&file, MATTE).unwrap()
    })
}

fn decode_file(file: &[u8]) -> Picture {
    ui::picture::decode(file, MATTE).unwrap()
}

/// The key line under a zoomed picture.
fn zoomed_hints() -> Vec<Hint> {
    let pad = vec![Key::Up, Key::Down, Key::Left, Key::Right];
    vec![Hint::new(vec![Key::A], own("Zoom")), Hint::new(pad, own("Pan")), Hint::new(vec![Key::B], own("Back"))]
}

/// What `view` shows of `picture`, the key line below.
fn window(picture: &Picture, view: View) -> TopScreen {
    let rows = picture.window(view, PICTURE_WINDOW, MATTE);
    TopScreen { hints: zoomed_hints(), has_tabs: true, ..whole(rows.into()) }
}

/// The zoom of `picture` at `view`, as controls carry it.
pub fn zooming(picture: &Picture, view: View) -> Zooming {
    let seen = picture.seen(view, PICTURE_WINDOW);
    Zooming { percent: view.zoom.percent(), width: picture.width, height: picture.height, seen }
}

/// The photo's zoom while fitted.
pub fn fitted_zoom() -> Zooming {
    zooming(photo(), View::default())
}

fn zoom_view(zoom: Zoom, x: i32, y: i32) -> View {
    View { zoom, pan: Pan { x, y } }
}

/// A GBA screenshot: a sky, a ground and a sun.
fn screenshot() -> Vec<u8> {
    let (width, height) = (240, 160);
    let pixel = |x: u32, y: u32| {
        let (dx, dy) = (x as i32 - 180, y as i32 - 110);
        match y {
            _ if dx * dx + dy * dy < 18 * 18 => [40, 210, 250],
            0..48 => [40, 150, 60],
            _ => [230 - (y as u8 / 2), 160, 90],
        }
    };
    bmp(width, height, pixel)
}

fn small_top(scale: Scale) -> TopScreen {
    shown(&screenshot(), scale)
}

/// A game on both screens, saved and read back.
pub(super) struct Shot {
    pub top: Arc<[u16]>,
    pub bottom: Arc<[u16]>,
    /// The whole picture on the top screen.
    pub fitted: Arc<[u16]>,
}

/// A sky with a sun over two hills.
fn hills() -> Canvas {
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    (0..12).for_each(|band| canvas.rect(0, band * 20, TOP.0, 20, 0x3070C0 + band as u32 * 0x060402));
    canvas.circle(318, 58, 24, 0xF8D048);
    canvas.circle(96, 330, 170, 0x3C8C3C);
    canvas.circle(316, 360, 180, 0x2E7A34);
    canvas.rect(0, 206, TOP.0, 34, 0x7A5A3A);
    canvas
}

/// A map of rooms, the one held marked.
fn rooms() -> Canvas {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.clear(0x182030);
    for (i, (column, row)) in (0..5).flat_map(|row| (0..6).map(move |column| (column, row))).enumerate() {
        let color = if i == 15 { 0xF8D048 } else { 0x40608C };
        canvas.round_rect(14 + column * 50, 14 + row * 44, 42, 36, 6, color);
    }
    canvas
}

pub(super) fn shot() -> &'static Shot {
    static SHOT: OnceLock<Shot> = OnceLock::new();
    SHOT.get_or_init(|| {
        let mut file = Vec::new();
        let picture = Picture::from_screens(&hills(), &rooms(), MATTE).unwrap();
        bmp::write(&picture, |strip| file.write_all(strip)).unwrap();
        let decoded = || ui::picture::decode(&file, MATTE).unwrap();
        let screens = decoded().into_screens().unwrap();
        Shot { top: screens.top, bottom: screens.bottom, fitted: decoded().fit(400, 240, MATTE).into() }
    })
}

fn files(body: Bottom) -> BottomScreen {
    BottomScreen { tab: Tab::Files, body, prompt: None, flow: None, held: None }
}

/// The controls under a picture of both, shown fitted.
fn shot_controls() -> PictureControls {
    PictureControls {
        name: own("20261127-101500.bmp"),
        position: own("2 of 5"),
        facts: ["400 × 480", "BMP", "562.6 KB"].iter().map(|fact| own(fact)).collect(),
        folder: own("/3ds/kgb/screenshots"),
        has_previous: true,
        has_next: true,
        has_options: true,
        switch: Some(PictureSwitch::Screens),
        zoom: Some(Zooming {
            percent: None,
            width: 400,
            height: 480,
            seen: Seen { left: 0, top: 0, right: 400, bottom: 480 },
        }),
    }
}

/// The controls of a zoomed picture: stepping and Y wait.
fn zoomed_controls(name: &str, facts: [&str; 3], folder: &str, zoom: Zooming) -> BottomScreen {
    files(Bottom::Picture(PictureControls {
        name: own(name),
        position: own("7 of 12"),
        facts: facts.iter().map(|fact| own(fact)).collect(),
        folder: own(folder),
        has_previous: false,
        has_next: false,
        has_options: true,
        switch: None,
        zoom: Some(zoom),
    }))
}

/// The viewer's top screens, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("picture", top()),
        ("picture-zoomed", window(photo(), zoom_view(Zoom::Real, 120, 100))),
        ("picture-zoomed-double", window(&decode_file(&screenshot()), zoom_view(Zoom::Double, 40, 60))),
        ("picture-small", small_top(Scale::Real)),
        ("picture-filled", small_top(Scale::Fill)),
        ("picture-screens", whole(shot().top.clone())),
        ("picture-screens-fitted", whole(shot().fitted.clone())),
    ]
}

/// The viewer's touch screens, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("picture", bottom()),
        ("picture-screens", files(Bottom::Shot(ShotScreen { rows: shot().bottom.clone() }))),
        ("picture-screens-fitted", files(Bottom::Picture(shot_controls()))),
        (
            "picture-zoomed",
            zoomed_controls(
                "HNI_0007.JPG",
                ["640 × 480", "JPEG", "182.4 KB"],
                "/DCIM/100NIN03",
                zooming(photo(), zoom_view(Zoom::Real, 120, 100)),
            ),
        ),
        (
            "picture-zoomed-double",
            zoomed_controls(
                "Green Gem 0003.bmp",
                ["240 × 160", "BMP", "75.1 KB"],
                "/gba/screenshots",
                zooming(&decode_file(&screenshot()), zoom_view(Zoom::Double, 40, 60)),
            ),
        ),
    ]
}

fn bottom() -> BottomScreen {
    let lines = vec![Line::new(own("640 × 480"), Tone::Muted), Line::new(own("900.1 KB"), Tone::Muted)];
    let body = Notice {
        title: own("photo.bmp"),
        lines,
        progress: None,
        actions: vec![Command::new(Key::B, own("Back"))],
        pressed: None,
    };
    BottomScreen { tab: Tab::Files, body: Bottom::Notice(body), prompt: None, flow: None, held: None }
}

/// Both screens and the note drawn over each.
pub struct Noted {
    pub top: TopScreen,
    pub bottom: BottomScreen,
    pub text: String,
    pub tone: Tone,
}

const FOLDER: &str = "/3ds/kgb/screenshots";
/// A folder too long for the note.
const LONG_FOLDER: &str = "/pictures/consoles/nintendo/3ds/kgb/screenshots";
const PLANNED: &str = "Exit planned. See or cancel it in the Home tab.";

fn saying(label: Label, fill: &str) -> String {
    super::fill(label, &[fill])
}

/// As a screenshot or a planned exit leaves both screens.
pub fn noted() -> Vec<(&'static str, Noted)> {
    let mut all = shots();
    all.extend(super::refusals::noted());
    all.extend(super::editor::noted());
    all.extend(super::sweep::noted());
    all.extend(super::updates::noted());
    all
}

/// The screenshot's notes, and those of a planned exit.
fn shots() -> Vec<(&'static str, Noted)> {
    let list = browse::tops().into_iter().find(|(name, _)| *name == "browse").unwrap().1;
    let waiting = |label| Noted { top: home_top(), bottom: home::bottom(), text: saying(label, ""), tone: Tone::Muted };
    let saved = |top, bottom, label, folder| Noted { top, bottom, text: saying(label, folder), tone: Tone::Good };
    vec![
        ("shot-saved", saved(home_top(), home::bottom(), Label::ScreenshotSaved, FOLDER)),
        ("shot-saved-pair", saved(home_top(), home::bottom(), Label::ScreenshotsSaved, FOLDER)),
        ("shot-saved-long", saved(home_top(), home::bottom(), Label::ScreenshotSaved, LONG_FOLDER)),
        (
            "shot-saved-list",
            saved(
                list,
                settings::page(settings::SCREENSHOTS, settings::top_at(settings::SCREENSHOTS, 5)),
                Label::ScreenshotSaved,
                FOLDER,
            ),
        ),
        ("shot-saved-picture", saved(small_top(Scale::Fill), bottom(), Label::ScreenshotSaved, FOLDER)),
        ("shot-saving", waiting(Label::ScreenshotSaving)),
        ("shot-busy", waiting(Label::ScreenshotBusy)),
        (
            "shot-not-saved",
            Noted {
                top: home_top(),
                bottom: home::bottom(),
                text: saying(Label::ScreenshotNotSaved, "storage full"),
                tone: Tone::Bad,
            },
        ),
        (
            "when-done-planned",
            Noted {
                top: super::job_options::planned(Label::WhenDoneExit).0,
                bottom: super::job_options::planned(Label::WhenDoneExit).1,
                text: PLANNED.to_string(),
                tone: Tone::Plain,
            },
        ),
        (
            "when-done-planned-server",
            Noted {
                top: super::job_options::planned(Label::WhenDoneControlServer).0,
                bottom: super::job_options::planned(Label::WhenDoneControlServer).1,
                text: super::text(Label::WhenDonePlannedServer),
                tone: Tone::Plain,
            },
        ),
    ]
}

pub(super) fn viewer(name: &str, has_previous: bool, has_next: bool, folder: &str) -> BottomScreen {
    let facts = ["640 × 480", "JPEG", "182.4 KB"].iter().map(|fact| own(fact)).collect();
    let controls = PictureControls {
        name: own(name),
        position: own("7 of 12"),
        facts,
        folder: own(folder),
        has_previous,
        has_next,
        has_options: true,
        switch: None,
        zoom: Some(fitted_zoom()),
    };
    browse_bottom::files(Bottom::Picture(controls))
}

/// A GBA screenshot, which Y can enlarge.
pub(super) fn small_viewer(scale: Scale) -> BottomScreen {
    let facts = ["240 × 160", "BMP", "75.1 KB"].iter().map(|fact| own(fact)).collect();
    let controls = PictureControls {
        name: own("Green Gem 0003.bmp"),
        position: own("3 of 9"),
        facts,
        folder: own("/gba/screenshots"),
        has_previous: true,
        has_next: true,
        has_options: true,
        switch: Some(PictureSwitch::Scale(scale)),
        zoom: Some(Zooming {
            percent: None,
            width: 240,
            height: 160,
            seen: Seen { left: 0, top: 0, right: 240, bottom: 160 },
        }),
    };
    browse_bottom::files(Bottom::Picture(controls))
}
