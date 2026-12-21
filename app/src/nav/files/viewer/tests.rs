use server::config::Screenshots;
use server::screenshot::{self, Part};
use ui::Canvas;
use ui::bmp;
use ui::model::{Bottom, BottomScreen, Key, PictureSwitch, Tab, Top, TopScreen, Touch};
use ui::palette::MATTE;
use ui::picture::{self, Picture, Scale};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_top};

use crate::nav::tests::{on, select};
use crate::tests::Bench;
use crate::whole::FsExt;

const STAMP: &str = "20261127-101500";

/// Both screens drawn on fresh canvases, as the console does.
fn drawn((top, bottom): &(TopScreen, BottomScreen)) -> (Canvas, Canvas) {
    let (mut top_canvas, mut bottom_canvas) = (Canvas::new(TOP.0, TOP.1), Canvas::new(BOTTOM.0, BOTTOM.1));
    draw_top(&mut top_canvas, top);
    draw_bottom(&mut bottom_canvas, bottom);
    (top_canvas, bottom_canvas)
}

/// A picture of `w` by `h`, its colour changing everywhere.
pub(super) fn gradient(w: i32, h: i32) -> Vec<u8> {
    let mut canvas = Canvas::new(w, h);
    for (x, y) in (0..h).step_by(8).flat_map(|y| (0..w).step_by(8).map(move |x| (x, y))) {
        canvas.rect(x, y, 8, 8, (x as u32 * 255 / w as u32) << 16 | (y as u32 * 255 / h as u32) << 8 | 0x60);
    }
    bmp::encode(&Picture::from_screens(&canvas, &Canvas::new(w, 0), MATTE))
}

/// Home captured and saved as `layout` has it.
struct Captured {
    bench: Bench,
    screens: (Canvas, Canvas),
    names: Vec<String>,
    files: Vec<Vec<u8>>,
}

/// A screenshot of `top` and `bottom` as `layout` saves it.
fn saved(layout: Screenshots, top: &Canvas, bottom: &Canvas) -> Vec<Vec<u8>> {
    let alone = |canvas: &Canvas| Picture::from_screens(canvas, &Canvas::new(canvas.w, 0), MATTE);
    let picture = |part: &Part| match part {
        Part::Both => Picture::from_screens(top, bottom, MATTE),
        Part::Top => alone(top),
        Part::Bottom => alone(bottom),
    };
    screenshot::parts(layout).iter().map(|part| bmp::encode(&picture(part))).collect()
}

/// Captures Home as `layout`, then lists the card with `others`.
fn captured(card: &str, layout: Screenshots, others: &[(&str, Vec<u8>)]) -> Captured {
    let mut bench = on(card, Tab::Home);
    let screens = drawn(&bench.screens());
    let files = saved(layout, &screens.0, &screens.1);
    let names = screenshot::free_names(STAMP, layout, |_| false).unwrap();
    let sd = bench.app.sd.clone();
    let named = names.iter().map(String::as_str).zip(&files);
    named.chain(others.iter().map(|(name, file)| (*name, file))).for_each(|(name, file)| {
        sd.write_all(&format!("/{name}"), file).unwrap();
    });
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    Captured { bench, screens, names, files }
}

/// The screens once the picture asked for is decoded.
pub(super) fn settled(bench: &mut Bench) -> (TopScreen, BottomScreen) {
    bench.screens();
    bench.screens()
}

/// Opens `name` in the viewer.
pub(super) fn view(bench: &mut Bench, name: &str) -> (TopScreen, BottomScreen) {
    select(bench, name);
    bench.press(Key::A);
    settled(bench)
}

/// The picture fitted, and what Y switches under it.
fn fitted(shown: (TopScreen, BottomScreen)) -> (Vec<u16>, Option<PictureSwitch>) {
    let (Top::Picture(rows), Bottom::Picture(controls)) = (shown.0.body, shown.1.body) else { panic!("not fitted") };
    (rows.to_vec(), controls.switch)
}

/// The picture in `file` fitted to the top screen.
fn whole(file: &[u8]) -> Vec<u16> {
    picture::decode(file, MATTE).unwrap().fit(TOP.0 as usize, TOP.1 as usize, MATTE)
}

#[track_caller]
fn assert_as_captured(shown: &(TopScreen, BottomScreen), captured: &(Canvas, Canvas)) {
    let (top, bottom) = drawn(shown);
    assert!(top.pixels() == captured.0.pixels(), "the top screen differs from the one captured");
    assert!(bottom.pixels() == captured.1.pixels(), "the bottom screen differs from the one captured");
}

#[test]
fn a_screenshot_of_both_screens_shows_each_as_captured_and_y_fits_it() {
    let Captured { mut bench, screens, names, files } = captured("viewer-both", Screenshots::Merged, &[]);
    let shown = view(&mut bench, &names[0]);
    assert!(matches!(shown.1.body, Bottom::Shot(_)), "the bottom screen shows the picture");
    assert_as_captured(&shown, &screens);
    bench.press(Key::Y);
    let (_, bottom) = bench.screens();
    assert!(matches!(bottom.body, Bottom::Picture(_)), "Y brings the controls back at once");
    assert_eq!(fitted(settled(&mut bench)), (whole(&files[0]), Some(PictureSwitch::Screens)));
    // Y's button, tapped, splits it again.
    bench.tap(Touch::Key(Key::Y));
    assert_as_captured(&settled(&mut bench), &screens);
    bench.press(Key::B);
    assert!(matches!(bench.screens().0.body, Top::Files(_)), "B goes back to the list");
}

#[test]
fn a_tap_on_the_bottom_picture_shows_the_controls_and_neighbours_step() {
    let photo = [("photo.bmp", gradient(640, 480))];
    let Captured { mut bench, screens, names, .. } = captured("viewer-both-step", Screenshots::Merged, &photo);
    view(&mut bench, &names[0]);
    bench.tap(Touch::Key(Key::Y));
    assert!(matches!(settled(&mut bench).1.body, Bottom::Picture(_)));
    bench.tap(Touch::Key(Key::Y));
    bench.press(Key::Right);
    let (_, switch) = fitted(settled(&mut bench));
    assert_eq!(switch, None, "a photo keeps the fitted view");
    bench.press(Key::Left);
    assert_as_captured(&settled(&mut bench), &screens);
}

#[test]
fn other_pictures_keep_the_fitted_view() {
    let pictures = [("both-sized.bmp", gradient(400, 480)), ("photo.bmp", gradient(640, 480))];
    let small = ("small.bmp", gradient(240, 160));
    let mut bench = on("viewer-plain", Tab::Home);
    let sd = bench.app.sd.clone();
    pictures.iter().chain([&small]).for_each(|(name, file)| sd.write_all(&format!("/{name}"), file).unwrap());
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    for (name, file) in &pictures {
        assert_eq!(fitted(view(&mut bench, name)), (whole(file), None), "{name}");
        bench.press(Key::B);
    }
    // Y still fills a small picture.
    assert_eq!(fitted(view(&mut bench, small.0)).1, Some(PictureSwitch::Scale(Scale::Real)));
    bench.press(Key::Y);
    assert_eq!(fitted(settled(&mut bench)).1, Some(PictureSwitch::Scale(Scale::Fill)));
}

#[test]
fn a_pair_saved_apart_splits_from_either_picture_and_steps_as_one() {
    let photo = [("photo.bmp", gradient(640, 480))];
    let Captured { mut bench, screens, names, files } = captured("viewer-pair", Screenshots::Apart, &photo);
    assert_as_captured(&view(&mut bench, &names[1]), &screens);
    bench.press(Key::Right);
    assert_eq!(fitted(settled(&mut bench)).1, None, "Right steps past the other picture");
    bench.press(Key::Left);
    assert_as_captured(&settled(&mut bench), &screens);
    bench.press(Key::Y);
    assert_eq!(fitted(settled(&mut bench)), (whole(&files[0]), Some(PictureSwitch::Screens)));
    // Fitted, each picture of the pair shows on its own.
    bench.press(Key::Left);
    assert_eq!(fitted(settled(&mut bench)), (whole(&files[1]), Some(PictureSwitch::Screens)));
}
