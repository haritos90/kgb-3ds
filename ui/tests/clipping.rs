//! No sample shortens, cuts or drops a label.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;
#[path = "../../tools/tsv.rs"]
#[expect(dead_code, clippy::panic, clippy::print_stdout, reason = "build table helper")]
mod tsv;

use std::collections::BTreeSet;

use support::samples::dates;
use support::{Area, rows, samples};
use ui::canvas::record::{self, Clip};
use ui::font::SMALL;
use ui::model::controls::screenshot;
use ui::model::{Status, Top, TopScreen};
use ui::palette::{Theme, ThemePalette};
use ui::screens::{BOTTOM, HOME_LOG_ROWS, TOP, draw_bottom, draw_note, draw_top};
use ui::{Canvas, Language};

/// The widest version the title version packs.
const VERSION: &str = "63.63.15";
/// Rows a longer language loses, where, and what needs room.
const LONGER: &str = "tests/longer_language.tsv";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Top,
    Bottom,
}

/// Text made to shorten: where its clip starts, and why.
struct Allowed {
    samples: &'static [&'static str],
    screen: Screen,
    area: Area,
    why: &'static str,
}

/// Names and paths the screens shorten on purpose.
const ALLOWED: [Allowed; 39] = [
    allow(
        &["home*", "log*", "qr*", "shot-*", "pin-home-*"],
        Screen::Top,
        (69, 45, 4, 165),
        "log lines cut their path midway",
    ),
    allow(&["browse*", "shot-saved-list"], Screen::Top, (46, 50, 5, 150), "file names in the Files list"),
    allow(
        &["browse-deleting", "browse-stopping", "browse-ask-cancel-delete"],
        Screen::Top,
        (23, 66, 4, 6),
        "names of files being deleted",
    ),
    allow(&["titles-list-*"], Screen::Top, (64, 66, 5, 92), "title names in the Titles list"),
    allow(&["jobs-list-*", "activity-*", "when-done-planned"], Screen::Top, (86, 52, 5, 150), "names in Activity"),
    allow(&["titles-tickets-*"], Screen::Top, (83, 27, 4, 4), "the title name over its tickets"),
    allow(
        &["titles-list*", "titles-strip-*", "titles-panel-held-*"],
        Screen::Top,
        (-400, 24, 715, 12),
        "pills cut at their room's ends",
    ),
    allow(&["titles-panel*"], Screen::Bottom, (72, 90, 16, 4), "a publisher wider than its cell ends in an ellipsis"),
    allow(
        &[
            "titles-panel*",
            "titles-flow-*",
            "titles-chips-*",
            "music-list*",
            "mini-player-*",
            "music-artists*",
            "music-albums",
            "music-playlists",
            "music-empty",
            "music-unplayable",
            "store-panel*",
            "store-games-card*",
            "store-games-empty",
            "store-games-search-*",
            "store-games-later-card*",
            "store-games-later-panel-empty",
        ],
        Screen::Bottom,
        (-400, 142, 700, 20),
        "filter chips cut at their row's ends",
    ),
    allow(&["mini-player-*"], Screen::Bottom, (-400, 90, 460, 26), "long mini-player title scrolls inside its clip"),
    allow(&["shot-saved-long"], Screen::Bottom, (15, 122, 4, 4), "a long screenshot folder, cut midway"),
    allow(&["settings-*"], Screen::Bottom, (130, 32, 30, 170), "a folder path too long for its row shows its tail"),
    allow(
        &["settings-folder-long"],
        Screen::Top,
        (23, 114, 4, 4),
        "a folder path too long for its card shows its tail",
    ),
    allow(&["picture-zoomed*"], Screen::Top, (212, 224, 2, 2), "screenshot keys give way to the pan keys"),
    allow(
        &["browse-*", "titles-*", "store-options*", "store-games-options*"],
        Screen::Bottom,
        (60, 5, 5, 5),
        "file, title, app and game names in the header",
    ),
    allow(
        &["jobs-panel-*", "activity-*", "titles-panel-*", "when-done-planned", "store-panel-*"],
        Screen::Bottom,
        (8, 5, 5, 13),
        "names",
    ),
    allow(
        &["browse-grid-*", "convert-page*", "card-actions", "activity-options"],
        Screen::Bottom,
        (190, 7, 8, 4),
        "names beside the header",
    ),
    allow(&["browse-panel-*"], Screen::Bottom, (68, 70, 4, 4), "title names among the file facts"),
    allow(
        &["jobs-panel-check-answered-host", "jobs-panel-check-answered-long"],
        Screen::Bottom,
        (66, 38, 8, 8),
        "a host's name gives way to the status",
    ),
    allow(&["home-*"], Screen::Bottom, (31, 97, 4, 40), "device names"),
    allow(&["browse-ask-*"], Screen::Bottom, (24, 42, 10, 60), "file names in prompts"),
    allow(&["home-link-*"], Screen::Bottom, (24, 40, 10, 80), "links shown by their host's end"),
    allow(
        &["titles-panel-icon-uninstall-long", "titles-panel-delete-listed-long"],
        Screen::Bottom,
        (24, 60, 17, 64),
        "a long path keeps its end",
    ),
    allow(&LONG, Screen::Bottom, (0, 0, BOTTOM.0, BOTTOM.1), "values far wider than the app makes"),
    allow(
        &["titles-list-search-long", "browse-search-long"],
        Screen::Top,
        (290, 30, 20, 12),
        "a long search shows its end",
    ),
    allow(
        &["browse*", "nand-folder", "shot-saved-list", "titles-list-search*"],
        Screen::Top,
        (150, 222, 100, 4),
        "the Screenshot keys give way to A, B and Search",
    ),
    allow(&["store-*"], Screen::Top, (28, 51, 28, 160), "app and game names in the Store list"),
    allow(&["store-list-*"], Screen::Top, (236, 51, 16, 160), "a version too long for its column"),
    allow(&["store-*"], Screen::Top, (-400, 24, 715, 12), "pills cut at their room's ends"),
    allow(&["store-*"], Screen::Top, (150, 222, 100, 4), "the Screenshot keys give way to A, SELECT and B"),
    allow(&["store-panel-*"], Screen::Bottom, (18, 42, 60, 13), "a long author on the card"),
    allow(&["store-panel-*"], Screen::Bottom, (236, 42, 10, 13), "a version wider than its box"),
    allow(&["store-shots-*"], Screen::Bottom, (18, 86, 5, 5), "a long app name over its screenshots"),
    allow(&["store-details-*"], Screen::Bottom, (76, 77, 5, 13), "the author under the name"),
    allow(
        &["store-panel-*", "store-added-panel", "store-forget", "store-run-added*"],
        Screen::Bottom,
        (18, 121, 5, 13),
        "the description ends in an ellipsis",
    ),
    allow(&["store-added-sections-*"], Screen::Bottom, (14, 40, 5, 160), "a long store's name among the sections"),
    allow(&["reader-*"], Screen::Top, (0, 224, TOP.0, 16), "the line at the hinge goes on below"),
    allow(&["reader-*"], Screen::Bottom, (0, -16, BOTTOM.0, 16), "the line at the hinge starts above"),
    allow(&["reader-*"], Screen::Bottom, (0, 224, BOTTOM.0, 16), "the column runs on past the foot"),
];

/// Samples whose values are made far too wide on purpose.
const LONG: [&str; 11] = [
    "browse-grid-long",
    "browse-panel-long",
    "browse-properties-long",
    "browse-viewer-long",
    "browse-text-long",
    "browse-ask-repack-long",
    "browse-ask-extract-long",
    "convert-page-long",
    "titles-properties-long",
    "store-games-card-long",
    "store-run-long",
];

const fn allow(samples: &'static [&'static str], screen: Screen, area: Area, why: &'static str) -> Allowed {
    Allowed { samples, screen, area, why }
}

/// What a sample lost while drawing.
struct Found {
    sample: String,
    screen: Screen,
    clip: Clip,
}

/// `name` equals `pattern`, or starts like it before `*`.
fn is_match(pattern: &str, name: &str) -> bool {
    pattern.strip_suffix('*').map_or(pattern == name, |start| name.starts_with(start))
}

impl Allowed {
    fn allows(&self, found: &Found) -> bool {
        let (x, y, w, h) = self.area;
        let is_inside = (x..x + w).contains(&found.clip.left) && (y..y + h).contains(&found.clip.top);
        self.screen == found.screen && is_inside && self.samples.iter().any(|sample| is_match(sample, &found.sample))
    }
}

fn widest(texts: impl Iterator<Item = String>) -> String {
    texts.max_by_key(|text| SMALL.width(text)).unwrap()
}

/// `top_screen` on a New 3DS: Screenshot, NAND access, widest bar.
fn console(top_screen: &TopScreen) -> TopScreen {
    let date = widest(dates::every().into_iter());
    let clock = widest(dates::every_time().into_iter());
    let status = Status { version: VERSION.into(), date, clock, has_nand_access: true, ..top_screen.status.clone() };
    // The wider pair of screenshot keys.
    let screenshot = (!matches!(top_screen.body, Top::Pad(_))).then_some(screenshot::ZL_ZR);
    TopScreen { status, screenshot, ..top_screen.clone() }
}

/// What drawing on a fresh `screen` loses.
fn drawn(screen: Screen, theme: Theme, draw: impl FnOnce(&mut Canvas)) -> Vec<Clip> {
    let (w, h) = if screen == Screen::Top { TOP } else { BOTTOM };
    let mut canvas = Canvas::new(w, h);
    canvas.set_palette(theme.palette());
    canvas.set_language(samples::texts::language());
    record::start();
    draw(&mut canvas);
    record::finish()
}

/// Losses of every sample in every language.
fn found(theme: Theme) -> Vec<Found> {
    Language::ALL.into_iter().flat_map(|language| found_in(theme, language)).collect()
}

/// Losses in `language`: plain, on a New 3DS, noted.
fn found_in(theme: Theme, language: Language) -> Vec<Found> {
    samples::texts::set_language(language);
    let mut all = Vec::new();
    let mut add = |sample: &str, screen: Screen, clips: Vec<Clip>| {
        all.extend(clips.into_iter().map(|clip| Found { sample: sample.into(), screen, clip }));
    };
    for (name, top_screen) in samples::tops() {
        add(name, Screen::Top, drawn(Screen::Top, theme, |canvas| draw_top(canvas, &top_screen)));
        add(name, Screen::Top, drawn(Screen::Top, theme, |canvas| draw_top(canvas, &console(&top_screen))));
    }
    for (name, bottom_screen) in samples::bottoms() {
        add(name, Screen::Bottom, drawn(Screen::Bottom, theme, |canvas| draw_bottom(canvas, &bottom_screen)));
    }
    for (name, noted) in samples::picture::noted() {
        let top = |canvas: &mut Canvas| {
            draw_top(canvas, &console(&noted.top));
            draw_note(canvas, &noted.text, noted.tone);
        };
        add(name, Screen::Top, drawn(Screen::Top, theme, top));
        let bottom = |canvas: &mut Canvas| {
            draw_bottom(canvas, &noted.bottom);
            draw_note(canvas, &noted.text, noted.tone);
        };
        add(name, Screen::Bottom, drawn(Screen::Bottom, theme, bottom));
    }
    all
}

fn describe(found: &Found) -> String {
    let Clip { loss, whole, shown, left, top, right, bottom } = &found.clip;
    format!("{} {:?}: {loss:?} {whole:?} as {shown:?} at {left},{top} to {right},{bottom}", found.sample, found.screen)
}

fn check(theme: Theme) {
    let found = found(theme);
    let lost: Vec<String> = found
        .iter()
        .filter(|clipped| !ALLOWED.iter().any(|allowance| allowance.allows(clipped)))
        .map(describe)
        .collect();
    assert!(lost.is_empty(), "{theme:?}: text lost outside the allowed names:\n{}", lost.join("\n"));
    let unused: Vec<&str> = ALLOWED
        .iter()
        .filter(|allowance| !found.iter().any(|clipped| allowance.allows(clipped)))
        .map(|allowance| allowance.why)
        .collect();
    assert!(unused.is_empty(), "{theme:?}: allowed areas no sample needs: {unused:?}");
}

#[test]
fn no_sample_loses_a_label_in_the_dark_theme() {
    check(Theme::Dark);
}

#[test]
fn no_sample_loses_a_label_in_the_light_theme() {
    check(Theme::Light);
}

#[test]
fn no_sample_loses_a_label_in_the_other_themes() {
    Theme::ALL.into_iter().filter(|theme| ![Theme::Dark, Theme::Light].contains(theme)).for_each(check);
}

#[test]
fn a_longer_language_loses_only_the_listed_rows() {
    let found = found_in(Theme::Dark, Language::PSEUDO);
    samples::texts::set_language(Language::DEFAULT);
    let outside = found.iter().filter(|clipped| !ALLOWED.iter().any(|allowed| allowed.allows(clipped)));
    let lost: BTreeSet<&str> = outside.filter_map(|clipped| rows::of(&clipped.clip.whole, Language::PSEUDO)).collect();
    let (_, rows) = tsv::read(LONGER);
    let listed: BTreeSet<&str> = rows.iter().map(|row| row.cells[0].as_str()).collect();
    let (new, kept) = (lost.difference(&listed).collect::<Vec<_>>(), listed.difference(&lost).collect::<Vec<_>>());
    assert!(new.is_empty() && kept.is_empty(), "lost but not in {LONGER}: {new:?}\nin {LONGER} but kept: {kept:?}");
}

#[test]
fn a_start_with_everything_on_fits_the_home_log() {
    for language in Language::ALL {
        samples::texts::set_language(language);
        let start = support::sample_top("home-start");
        let Top::Home(home) = &start.body else { panic!() };
        assert!(home.log.len() <= HOME_LOG_ROWS);
        let lost = drawn(Screen::Top, Theme::Dark, |canvas| draw_top(canvas, &console(&start)));
        assert!(
            lost.is_empty(),
            "{language:?}: a start line is shortened: {:?}",
            lost.iter().map(|clip| &clip.whole).collect::<Vec<_>>()
        );
    }
}
