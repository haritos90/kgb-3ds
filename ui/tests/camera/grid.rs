//! Grids of camera cases: all read, or a held share.

use qrcodegen::QrCode;
use ui::qr::{Grey, Polarity, Scanner};

use super::{Picture, View, draw, link, smallest};
use ui::qr::Level;

/// The console camera's picture.
pub const WIDTH: usize = 400;
pub const HEIGHT: usize = 240;

/// One picture and the text it must give.
pub struct Case {
    pub name: String,
    pub picture: Picture,
    pub text: String,
    pub polarity: Polarity,
}

/// The grids' codes: a short link and a longer one.
pub fn codes() -> [(QrCode, String); 2] {
    [40, 100].map(|length| {
        let text = link(length, length as u64);
        (smallest(&text, Level::Medium).expect("fits"), text)
    })
}

/// A view of `code` filling `share` of the height.
pub fn view(code: &QrCode, share: f64) -> View {
    View { samples: 2, ..View::new(WIDTH, HEIGHT, code.size() as usize + 8, share) }
}

/// A case drawn from `view`, then changed by `effect`.
pub fn case(name: String, code: &QrCode, text: &str, view: View, effect: impl FnOnce(&mut Picture)) -> Case {
    let mut picture = draw(code, &view);
    effect(&mut picture);
    Case { name, picture, text: text.to_string(), polarity: Polarity::DarkOnLight }
}

/// Whether the case reads its text.
pub fn reads(scanner: &mut Scanner, case: &Case) -> bool {
    let pixels = case.picture.bytes();
    let grey = Grey { pixels: &pixels, width: case.picture.width, height: case.picture.height };
    scanner.scan(grey, case.polarity).is_ok_and(|code| code.text == case.text)
}

/// Every case must read.
#[expect(clippy::print_stdout, reason = "test helper reports camera scan counts")]
pub fn must_read(cases: &[Case]) {
    let mut scanner = Scanner::new(WIDTH, HEIGHT);
    let failed: Vec<&str> =
        cases.iter().filter(|case| !reads(&mut scanner, case)).map(|case| case.name.as_str()).collect();
    println!("{} of {} read", cases.len() - failed.len(), cases.len());
    assert!(failed.is_empty(), "{failed:#?}");
}

/// At least share `floor` of the cases must read.
#[expect(clippy::print_stdout, reason = "test helper reports camera scan counts")]
pub fn holds_floor(title: &str, cases: &[Case], floor: f64) {
    let mut scanner = Scanner::new(WIDTH, HEIGHT);
    let failed: Vec<&str> =
        cases.iter().filter(|case| !reads(&mut scanner, case)).map(|case| case.name.as_str()).collect();
    let share = (cases.len() - failed.len()) as f64 / cases.len() as f64;
    println!(
        "{title}: {} of {} read ({:.0} %), floor {:.0} %",
        cases.len() - failed.len(),
        cases.len(),
        share * 100.0,
        floor * 100.0
    );
    println!("{title} missed: {failed:?}");
    assert!(share >= floor, "{title}: {share:.3} under the floor {floor}: {failed:#?}");
}
