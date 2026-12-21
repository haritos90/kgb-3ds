use super::*;

const ROOM: (usize, usize) = (400, 222);
const FIT: (usize, usize) = (400, 240);
const BACKGROUND: u32 = 0x102030;

/// The pixel at `x`, `y` holds its reading-order place.
fn place(width: usize, x: usize, y: usize) -> u16 {
    (y * width + x) as u16
}

fn numbered(width: usize, height: usize) -> Picture {
    Picture { width, height, pixels: (0..width * height).map(|at| at as u16).collect() }
}

fn view(zoom: Zoom, x: i32, y: i32) -> View {
    View { zoom, pan: Pan { x, y } }
}

fn at(area: &[u16], x: usize, y: usize) -> u16 {
    area[y * ROOM.0 + x]
}

#[test]
fn the_real_window_copies_pixels_from_the_pan() {
    let picture = numbered(600, 400);
    let area = picture.window(view(Zoom::Real, 10, 20), ROOM, BACKGROUND);
    assert_eq!(area.len(), ROOM.0 * ROOM.1);
    for (x, y) in [(0, 0), (399, 0), (0, 221), (399, 221), (123, 77)] {
        assert_eq!(at(&area, x, y), place(600, 10 + x, 20 + y), "{x},{y}");
    }
}

#[test]
fn the_double_and_quadruple_windows_repeat_each_pixel() {
    let picture = numbered(300, 200);
    let double = picture.window(view(Zoom::Double, 5, 7), ROOM, BACKGROUND);
    for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1), (398, 220), (399, 221), (201, 100)] {
        assert_eq!(at(&double, x, y), place(300, usize::midpoint(5, x), usize::midpoint(7, y)), "double {x},{y}");
    }
    let small = numbered(200, 120);
    let quad = small.window(view(Zoom::Quadruple, 3, 9), ROOM, BACKGROUND);
    for (x, y) in [(0, 0), (3, 3), (4, 0), (0, 3), (397, 221), (399, 221), (250, 111)] {
        assert_eq!(at(&quad, x, y), place(200, (3 + x) >> 2, (9 + y) >> 2), "quadruple {x},{y}");
    }
}

#[test]
fn the_pan_stops_at_every_edge_and_the_window_ends_with_the_picture() {
    let picture = numbered(600, 400);
    let start = view(Zoom::Real, 0, 0);
    assert_eq!(picture.panned(start, Pan { x: -50, y: -50 }, ROOM).pan, Pan { x: 0, y: 0 });
    let end = picture.panned(start, Pan { x: 5000, y: 5000 }, ROOM);
    assert_eq!(end.pan, Pan { x: 200, y: 178 });
    // One step back from the far corner.
    assert_eq!(picture.panned(end, Pan { x: -32, y: -32 }, ROOM).pan, Pan { x: 168, y: 146 });
    assert_eq!(picture.panned(end, Pan { x: 32, y: 32 }, ROOM), end);
    let area = picture.window(end, ROOM, BACKGROUND);
    assert_eq!(at(&area, 399, 221), place(600, 599, 399), "the last pixel sits in the corner");
    // A pan past the end is held at the end.
    assert_eq!(picture.window(view(Zoom::Real, 9999, 9999), ROOM, BACKGROUND), area);
    assert_eq!(picture.window(view(Zoom::Real, -9, -9), ROOM, BACKGROUND), picture.window(start, ROOM, BACKGROUND));
    let double = picture.panned(view(Zoom::Double, 0, 0), Pan { x: 9999, y: 9999 }, ROOM);
    assert_eq!(double.pan, Pan { x: 800, y: 578 });
    let quad = picture.panned(view(Zoom::Quadruple, 0, 0), Pan { x: 9999, y: 9999 }, ROOM);
    assert_eq!(quad.pan, Pan { x: 2000, y: 1378 });
}

#[test]
fn a_picture_smaller_than_the_window_sits_in_its_middle() {
    let picture = numbered(100, 60);
    let area = picture.window(view(Zoom::Real, 40, 40), ROOM, BACKGROUND);
    let matte = pack(BACKGROUND);
    // The picture covers columns 150..250, rows 81..141.
    assert_eq!(
        (at(&area, 149, 100), at(&area, 150, 81), at(&area, 249, 140), at(&area, 250, 100)),
        (matte, 0, 5999, matte)
    );
    assert_eq!((at(&area, 200, 80), at(&area, 200, 141)), (matte, matte));
    // Nothing to pan on a side that fits.
    assert_eq!(picture.panned(view(Zoom::Real, 0, 0), Pan { x: 30, y: 30 }, ROOM).pan, Pan { x: 0, y: 0 });
    // Four times over the height passes by 18.
    let quad = picture.panned(view(Zoom::Quadruple, 0, 0), Pan { x: 30, y: 30 }, ROOM);
    assert_eq!(quad.pan, Pan { x: 0, y: 18 });
    let area = picture.window(quad, ROOM, BACKGROUND);
    assert_eq!((usize::from(at(&area, 0, 0)), usize::from(at(&area, 399, 221))), (400, 5999));
}

#[test]
fn zoom_steps_offer_only_what_shows_more() {
    let next = |picture: &Picture, from: Zoom| picture.next_zoom(from, FIT);
    let large = numbered(1000, 800);
    let steps = [Zoom::Fit, Zoom::Real, Zoom::Double, Zoom::Quadruple, Zoom::Fit];
    assert!(steps.windows(2).all(|pair| next(&large, pair[0]) == pair[1]));
    // One that fits needs no step to its own size.
    let small = numbered(300, 200);
    let steps = [Zoom::Fit, Zoom::Double, Zoom::Quadruple, Zoom::Fit];
    assert!(steps.windows(2).all(|pair| next(&small, pair[0]) == pair[1]));
    // Taller than the room: its own size is a step.
    assert_eq!(next(&numbered(400, 241), Zoom::Fit), Zoom::Real);
    assert_eq!(next(&numbered(400, 240), Zoom::Fit), Zoom::Double);
    assert_eq!(
        [Zoom::Fit, Zoom::Real, Zoom::Double, Zoom::Quadruple].map(Zoom::percent),
        [None, Some(100), Some(200), Some(400)]
    );
}

#[test]
fn a_new_step_looks_where_the_last_looked() {
    let picture = numbered(1000, 800);
    // Fit looks at the middle of the picture.
    let real = picture.zoomed_to(View::default(), Zoom::Real, ROOM);
    assert_eq!(real, view(Zoom::Real, 300, 289));
    let double = picture.zoomed_to(real, Zoom::Double, ROOM);
    assert_eq!(double, view(Zoom::Double, 800, 689));
    let quad = picture.zoomed_to(double, Zoom::Quadruple, ROOM);
    assert_eq!(quad, view(Zoom::Quadruple, 1800, 1489));
    assert_eq!(picture.zoomed_to(quad, Zoom::Real, ROOM), real);
    // The pixel in the window's middle stays there.
    let moved = picture.panned(real, Pan { x: 120, y: -90 }, ROOM);
    let middle = |view: View| {
        let area = picture.window(view, ROOM, BACKGROUND);
        usize::from(at(&area, ROOM.0 / 2, ROOM.1 / 2))
    };
    let (row, column) = (middle(moved) / 1000, middle(moved) % 1000);
    let closer = middle(picture.zoomed_to(moved, Zoom::Double, ROOM));
    assert!((closer / 1000).abs_diff(row) <= 1 && (closer % 1000).abs_diff(column) <= 1, "{closer} {row} {column}");
    // A picture that fits shows centred, whatever the pan.
    let small = numbered(100, 60);
    assert_eq!(small.zoomed_to(View::default(), Zoom::Double, ROOM), view(Zoom::Double, 0, 0));
}

#[test]
fn the_window_names_the_picture_pixels_it_shows() {
    let picture = numbered(600, 400);
    let seen = |view: View| picture.seen(view, ROOM);
    assert_eq!(seen(View::default()), Seen { left: 0, top: 0, right: 600, bottom: 400 });
    assert_eq!(seen(view(Zoom::Real, 10, 20)), Seen { left: 10, top: 20, right: 410, bottom: 242 });
    // Two window pixels to a picture pixel, rounded outward.
    assert_eq!(seen(view(Zoom::Double, 5, 7)), Seen { left: 2, top: 3, right: 203, bottom: 115 });
    assert_eq!(seen(view(Zoom::Quadruple, 2000, 1378)), Seen { left: 500, top: 344, right: 600, bottom: 400 });
    // A picture that fits is seen whole.
    let small = numbered(100, 60);
    assert_eq!(small.seen(view(Zoom::Double, 0, 0), ROOM), Seen { left: 0, top: 0, right: 100, bottom: 60 });
}
