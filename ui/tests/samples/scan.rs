//! The scan screen, as the outer camera sees a desk.

#[path = "../camera/mod.rs"]
#[expect(clippy::expect_used, reason = "the simulated camera stops a run so")]
mod camera;

use std::sync::Arc;

use qrcodegen::{QrCode, QrCodeEcc, QrSegment};
use ui::lang::Label;
use ui::model::{Bottom, BottomScreen, Command, Corner, Key, Line, ScanCard, Tab, Tone, Top, TopScreen, Viewfinder};
use ui::qr::{Grey, Level, NoCode, Polarity, Refusal, Scanner};

use self::camera::effects::{blur, clutter, cover, noise, slope};
use self::camera::{Picture, View, ground, place, smallest};
use super::status;
use super::texts::text;

const WIDTH: usize = 400;
const HEIGHT: usize = 240;
/// Made up, on the samples' home network.
const LINK: &str = "http://192.168.1.20/lantern-quest.cia";
/// Words, not a link: the screen keeps them to itself.
const WORDS: &str = "Meet at the north gate at noon";
/// Shift JIS, a character set the reader does not take.
const SHIFT_JIS: u32 = 20;
/// "QR code" in Japanese, in Shift JIS.
const JAPANESE: &[u8] = b"QR\x83\x52\x81\x5B\x83\x68";

/// The code before the camera, a little turned and tilted.
fn held(modules: usize) -> View {
    View {
        centre: (0.46, 0.5),
        turn: 7.0,
        yaw: 14.0,
        pitch: -9.0,
        dark: 34.0,
        light: 232.0,
        background: 150.0,
        ..View::new(WIDTH, HEIGHT, modules + 8, 0.84)
    }
}

/// A desk under a lamp; `code` on it, if any.
fn desk(code: Option<&QrCode>) -> Picture {
    let view = held(code.map_or(25, |code| code.size() as usize));
    let mut picture = ground(&view);
    clutter(&mut picture, 7, 26);
    if let Some(code) = code {
        place(&mut picture, code, &view);
    }
    slope(&mut picture, 30.0, 0.8, 1.1);
    blur(&mut picture, 0.6);
    noise(&mut picture, 2.5, 11);
    picture
}

/// What the reader makes of `picture`, dark modules on light.
fn read(picture: &Picture) -> Result<[Corner; 4], NoCode> {
    let bytes = picture.bytes();
    let mut scanner = Scanner::new(WIDTH, HEIGHT);
    let grey = Grey { pixels: &bytes, width: WIDTH, height: HEIGHT };
    let code = scanner.scan(grey, Polarity::DarkOnLight)?;
    Ok(code.corners.map(|point| Corner { x: point.x.round() as i32, y: point.y.round() as i32 }))
}

/// Grey levels under a warm desk lamp, in RGB565.
fn lit(picture: &Picture) -> Arc<[u16]> {
    let warm = |shade: u8| {
        let level = f64::from(shade);
        let (red, green, blue) = ((level * 1.06 + 6.0).min(255.0), level, level * 0.84);
        (red as u16 >> 3) << 11 | (green as u16 >> 2) << 5 | blue as u16 >> 3
    };
    picture.bytes().into_iter().map(warm).collect()
}

fn top(picture: &Picture, outline: Option<[Corner; 4]>) -> TopScreen {
    let viewfinder = Viewfinder { picture: Some(lit(picture)), outline };
    TopScreen {
        status: status(),
        body: Top::Scan(viewfinder),
        hints: Vec::new(),
        has_tabs: false,
        screenshot: None,
        held: None,
    }
}

fn bottom(hint: Option<(Label, Tone)>) -> BottomScreen {
    let card = ScanCard {
        title: text(Label::ScanTitle),
        aim: text(Label::ScanAim),
        hint: hint.map_or_else(|| Line::new("", Tone::Muted), |(label, tone)| Line::new(text(label), tone)),
        cancel: Command::new(Key::B, text(Label::ButtonCancel)),
    };
    BottomScreen { tab: Tab::Home, body: Bottom::Scan(card), prompt: None, flow: None, held: None }
}

/// The link's code, read for its corners.
fn found() -> (Picture, [Corner; 4]) {
    let code = smallest(LINK, Level::Medium).unwrap();
    let picture = desk(Some(&code));
    let corners = read(&picture).unwrap();
    (picture, corners)
}

/// The link's code, its middle in glare: marks, no text.
fn unreadable() -> Picture {
    let code = smallest(LINK, Level::Medium).unwrap();
    let mut picture = desk(Some(&code));
    cover(&mut picture, (0.46, 0.5), 46.0, 250.0);
    assert_eq!(read(&picture), Err(NoCode::Unreadable));
    picture
}

/// A code that reads, but holds words.
fn words() -> Picture {
    let code = smallest(WORDS, Level::Medium).unwrap();
    let picture = desk(Some(&code));
    assert!(read(&picture).is_ok());
    picture
}

/// A code whose text is in Shift JIS.
fn refused() -> Picture {
    let segments = [QrSegment::make_eci(SHIFT_JIS), QrSegment::make_bytes(JAPANESE)];
    let code = QrCode::encode_segments(&segments, QrCodeEcc::Medium).unwrap();
    let picture = desk(Some(&code));
    assert_eq!(read(&picture), Err(NoCode::Refused(Refusal::Eci(SHIFT_JIS))));
    picture
}

/// Every top screen of the scan samples, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let (picture, corners) = found();
    vec![
        ("scan-searching", top(&desk(None), None)),
        ("scan-found", top(&picture, Some(corners))),
        ("scan-unreadable", top(&unreadable(), None)),
        ("scan-refused", top(&refused(), None)),
        ("scan-no-link", top(&words(), None)),
    ]
}

/// Every touch screen of the scan samples, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("scan-searching", bottom(Some((Label::ScanNothing, Tone::Muted)))),
        ("scan-found", bottom(None)),
        ("scan-unreadable", bottom(Some((Label::ScanUnreadable, Tone::Warn)))),
        ("scan-refused", bottom(Some((Label::ScanRefused, Tone::Bad)))),
        ("scan-no-link", bottom(Some((Label::ScanNoLink, Tone::Warn)))),
    ]
}
