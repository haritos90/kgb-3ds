//! The pages' colours: the browser's, every theme's, unknown names.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

#[path = "../../lang/src/app.rs"]
mod app;
#[path = "../../lang/case.rs"]
mod case;
#[path = "../pages.rs"]
mod pages;
#[path = "../parts.rs"]
#[expect(dead_code, reason = "the conventions test lists the parts")]
mod parts;
#[path = "../../lang/table.rs"]
#[expect(dead_code, reason = "the build scripts use the rest")]
mod table;
#[path = "../../ui/themes.rs"]
mod themes;
#[path = "../../tools/tsv.rs"]
#[expect(dead_code, clippy::panic, clippy::print_stdout, reason = "build table helper")]
mod tsv;

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use pages::Known;
use themes::{Themes, Value};

const THEMES: &str = "../ui/themes.tsv";
/// The pages, in the crate's folder.
const WEB: &str = "web";
const PAGES: [&str; 3] = ["index.html", "login.html", "speed.html"];
const THEME_SELECTOR: &str = ":root[data-theme=\"";
const ROOT: &str = ":root";
const DARK_MEDIA: &str = "@media (prefers-color-scheme: dark)";
/// The themes the browser's light and dark schemes show.
const BROWSER_THEMES: [&str; 2] = ["light", "dark"];
/// The browser's choice while no theme is named.
const BOTH_SCHEMES: &str = "light dark";
const SCHEME: &str = "color-scheme";
/// Unknown names; the PIN page writes the empty one.
const UNKNOWN: [&str; 3] = ["sepia", "browser", ""];
/// Least contrast for page text, and in Contrast.
const READABLE: f64 = 4.5;
const STRONG: f64 = 7.0;
const STRONG_THEME: &str = "contrast";
/// A mark against the fill it sits on.
const MARK: f64 = 3.0;
/// A held face's share over the ground.
const HELD: f64 = 0.9;
/// A pointed-at row shows this much of a selection.
const POINTED: f64 = 0.55;
/// A failed line's tint toward the error.
const FAILED: f64 = 0.07;
const GROUNDS: [&str; 2] = ["surface", "panel"];
/// Inks the pages draw on their grounds.
const GROUND_INKS: [&str; 7] = ["text", "muted_text", "accent", "success", "warning", "error", "check_job"];
/// Text on a pointed-at row or a failed line.
const ROW_INKS: [&str; 2] = ["text", "muted_text"];
/// Inks over fills of their own, by role.
const OVER: [(&str, &str); 17] = [
    ("text", "inset"),
    ("muted_text", "inset"),
    ("text", "target_wash"),
    ("muted_text", "target_wash"),
    ("accent", "target_wash"),
    ("button_text", "button"),
    ("button_muted", "button"),
    ("on_primary", "primary"),
    ("on_danger", "danger"),
    ("on_chosen", "chosen"),
    ("open_tab_text", "open_tab"),
    ("selected_text", "selected_row"),
    ("selected_muted", "selected_row"),
    ("selected_accent", "selected_row"),
    ("selected_text", "selected_option"),
    ("on_nand", "nand"),
    ("on_error", "error"),
];
/// Kind label fills: the jobs' colours, grey and warning.
const JOB_FILLS: [&str; 9] = [
    "upload_job",
    "download_job",
    "install_job",
    "update_job",
    "check_job",
    "scan_job",
    "files_job",
    "muted_text",
    "warning",
];
/// The ink of a kind label's word.
const JOB_INK: &str = "on_job";
/// What those fills sit on, and a chosen row.
const FILL_FACES: [&str; 3] = ["surface", "panel", "selected_row"];
/// Faces whose held look must keep their labels readable.
const HELD_FACES: [(&str, &str); 4] =
    [("button_text", "button"), ("button_muted", "button"), ("on_primary", "primary"), ("on_danger", "danger")];
/// Targeted marks and tick boxes on their fills.
const MARKS: [(&str, &str); 3] = [("target", "panel"), ("target", "selected_row"), ("chosen", "selected_row")];

/// A `:root` rule of a style.
struct Rule {
    /// It holds only while the browser prefers dark.
    is_dark_only: bool,
    /// The theme its selector names; none for `:root` alone.
    theme: Option<String>,
    declarations: Vec<(String, String)>,
}

/// The `:root` rules of `style`, in their order.
fn rules(style: &str) -> Vec<Rule> {
    let mut found = Vec::new();
    let mut open: Vec<&str> = Vec::new();
    let mut start = 0;
    for (at, character) in style.char_indices() {
        match character {
            '{' => open.push(style[start..at].trim()),
            '}' => {
                let selector = open.pop().unwrap();
                let theme = selector.strip_prefix(THEME_SELECTOR).map(|rest| rest.trim_end_matches("\"]").to_string());
                if selector == ROOT || theme.is_some() {
                    assert!(open.iter().all(|media| *media == DARK_MEDIA), "{selector} under {open:?}");
                    let declarations = style[start..at].split(';').filter_map(|pair| pair.split_once(':'));
                    let declarations = declarations.map(|(name, value)| (name.trim().into(), value.trim().into()));
                    found.push(Rule { is_dark_only: !open.is_empty(), theme, declarations: declarations.collect() });
                }
            }
            _ => continue,
        }
        start = at + 1;
    }
    found
}

/// The root's values for a theme attribute and browser scheme.
fn resolved(rules: &[Rule], attribute: Option<&str>, is_dark: bool) -> HashMap<String, String> {
    let applies = |rule: &&Rule| {
        (is_dark || !rule.is_dark_only) && rule.theme.as_deref().is_none_or(|theme| Some(theme) == attribute)
    };
    let mut held: Vec<&Rule> = rules.iter().filter(applies).collect();
    // A named theme outranks `:root`; later rules win ties.
    held.sort_by_key(|rule| rule.theme.is_some());
    held.into_iter().flat_map(|rule| rule.declarations.iter().cloned()).collect()
}

/// A value as a style writes it.
fn css(value: Value) -> String {
    match value {
        Value::Colour { rgb, alpha: None } => format!("#{rgb:06x}"),
        Value::Colour { rgb, alpha: Some(alpha) } => format!("#{rgb:06x}{alpha:02x}"),
        Value::Share(share) => format!("{}%", (f64::from(share) * 100.0 / 255.0).round()),
    }
}

/// The style blocks of a page, put together and spliced.
fn styles(known: &Known, path: &str) -> String {
    let page = parts::assembled(Path::new(WEB), path);
    let blocks = page.split("<style>").skip(1).filter_map(|rest| rest.split("</style>").next());
    blocks.map(|style| known.splice(path, style)).collect()
}

/// The roles `style` reads as `var(--role)`.
fn read_roles(style: &str) -> BTreeSet<String> {
    let reads = style.split("var(--").skip(1).filter_map(|rest| rest.split(')').next());
    reads.map(|role| role.replace('-', "_")).collect()
}

/// Asserts each root `style` can have reads its theme's colours.
fn holds_every_theme(table: &Themes, name: &str, style: &str) {
    let rules = rules(style);
    let named: Vec<&str> = rules.iter().filter_map(|rule| rule.theme.as_deref()).collect();
    assert_eq!(named, table.keys, "{name}: a rule per theme, in the table's order");
    let column = |key: &str| table.keys.iter().position(|known| known == key).unwrap();
    let roles = read_roles(style);
    assert!(!roles.is_empty(), "{name} reads no colour");
    let page: Vec<&themes::Row> = table.on(themes::PAGE).collect();
    // Roles without a page row take the screen's.
    let screen = table.on(themes::SCREEN).filter(|row| page.iter().all(|known| known.role != row.role));
    let read: Vec<&themes::Row> = page.iter().copied().chain(screen).filter(|row| roles.contains(&row.role)).collect();
    let attributes = table.keys.iter().map(String::as_str).chain(UNKNOWN).map(Some).chain([None]);
    for attribute in attributes {
        for is_dark in [false, true] {
            let held = resolved(&rules, attribute, is_dark);
            let browser = BROWSER_THEMES[usize::from(is_dark)];
            let theme = attribute.filter(|key| table.keys.iter().any(|known| known == key)).unwrap_or(browser);
            let case = format!("{name}, theme {attribute:?}, dark browser {is_dark}");
            for row in &read {
                let role = format!("--{}", row.role.replace('_', "-"));
                let expected = css(row.values[column(theme)]);
                assert_eq!(held.get(&role), Some(&expected), "{case}: {role}");
            }
            let scheme = held.get(SCHEME).map(String::as_str);
            if attribute == Some(theme) {
                let named = BROWSER_THEMES.contains(&theme).then_some(theme);
                assert!(scheme.is_some_and(|scheme| BROWSER_THEMES.contains(&scheme)), "{case}: {scheme:?}");
                assert!(named.is_none_or(|named| scheme == Some(named)), "{case}: {scheme:?}");
            } else {
                assert_eq!(scheme, Some(BOTH_SCHEMES), "{case}");
            }
        }
    }
}

#[test]
fn every_page_takes_each_theme_and_else_the_browsers() {
    let (table, known) = (themes::read(THEMES), Known::read(Vec::new(), &[]));
    for path in PAGES {
        holds_every_theme(&table, path, &styles(&known, path));
    }
    assert!(read_roles(&styles(&known, PAGES[0])).contains("folder_kind"), "kinds reach the page");
    let every: Vec<String> =
        table.on(themes::PAGE).map(|row| format!("a: var(--{});", row.role.replace('_', "-"))).collect();
    let every = every.join(" ");
    let all = known.splice("every role", &format!("{{{{palette}}}} b {{ {every} }}"));
    assert_eq!(read_roles(&all).len(), table.on(themes::PAGE).count());
    holds_every_theme(&table, "every role", &all);
    let share = table.on(themes::SCREEN).find(|row| matches!(row.values[0], Value::Share(_))).unwrap();
    let style = format!("{{{{palette}}}} b {{ a: var(--{}); }}", share.role.replace('_', "-"));
    holds_every_theme(&table, "a share", &known.splice("a share", &style));
}

#[test]
fn the_rule_reader_follows_the_cascade() {
    let style = ":root { a: 1; b: 1; } @media (prefers-color-scheme: dark) { :root { a: 2; } } \
        :root[data-theme=\"x\"] { b: 3; } @media (max-width: 4px) { p { a: 9; } }";
    let rules = rules(style);
    let held = |attribute, is_dark| {
        let held = resolved(&rules, attribute, is_dark);
        [held["a"].clone(), held["b"].clone()]
    };
    assert_eq!(held(None, false), ["1", "1"]);
    assert_eq!(held(None, true), ["2", "1"]);
    assert_eq!(held(Some("x"), true), ["2", "3"]);
    assert_eq!(held(Some("y"), false), ["1", "1"]);
}

/// An ink over its fill, and its floor.
struct Drawn {
    name: String,
    ink: u32,
    fill: u32,
    floor: f64,
}

/// Page colours per theme: page row, else screen.
fn page_colours(table: &Themes) -> Vec<(String, HashMap<String, u32>)> {
    let page: Vec<&themes::Row> = table.on(themes::PAGE).collect();
    let screen = table.on(themes::SCREEN).filter(|row| page.iter().all(|known| known.role != row.role));
    let rows: Vec<&themes::Row> = page.iter().copied().chain(screen).collect();
    let theme = |(at, key): (usize, &String)| {
        let colours = rows.iter().filter_map(|row| match row.values[at] {
            Value::Colour { rgb, .. } => Some((row.role.clone(), rgb)),
            Value::Share(_) => None,
        });
        (key.clone(), colours.collect())
    };
    table.keys.iter().enumerate().map(theme).collect()
}

fn luminance(rgb: u32) -> f64 {
    let channel = |shift: u32| {
        let value = f64::from((rgb >> shift) & 0xFF) / 255.0;
        if value <= 0.03928 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn contrast(first: u32, second: u32) -> f64 {
    let (high, low) = (luminance(first).max(luminance(second)), luminance(first).min(luminance(second)));
    (high + 0.05) / (low + 0.05)
}

/// `share` of `first` over `second`, as `color-mix(in srgb)` mixes.
fn mixed(first: u32, share: f64, second: u32) -> u32 {
    let channel = |shift: u32| {
        let (one, other) = (f64::from((first >> shift) & 0xFF), f64::from((second >> shift) & 0xFF));
        ((one * share + other * (1.0 - share)).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// What a page draws in a theme's colours.
#[expect(clippy::large_unopt_stack_frames, reason = "host-only test gathers theme contrast pairs")]
#[expect(clippy::panic, reason = "missing page colour fails the test")]
fn drawn(key: &str, colours: &HashMap<String, u32>) -> Vec<Drawn> {
    let colour = |role: &str| *colours.get(role).unwrap_or_else(|| panic!("{key}: no page colour `{role}`"));
    let text = if key == STRONG_THEME { STRONG } else { READABLE };
    let pair = |ink: &str, fill: u32, name: String, floor: f64| Drawn { name, ink: colour(ink), fill, floor };
    let over = OVER.map(|(ink, fill)| pair(ink, colour(fill), format!("{ink} on {fill}"), text));
    let held = HELD_FACES.map(|(ink, face)| {
        pair(ink, mixed(colour(face), HELD, colour(GROUNDS[0])), format!("{ink} on held {face}"), text)
    });
    let marks = MARKS.map(|(mark, fill)| pair(mark, colour(fill), format!("{mark} on {fill}"), MARK));
    let tint = mixed(colour("error"), FAILED, colour(GROUNDS[1]));
    let failed = ["error"].iter().chain(&ROW_INKS).map(|ink| pair(ink, tint, format!("{ink} on a failed line"), text));
    let labels = JOB_FILLS.map(|fill| pair(JOB_INK, colour(fill), format!("{JOB_INK} on {fill}"), text));
    let faces: Vec<(&str, u32)> =
        FILL_FACES.iter().map(|face| (*face, colour(face))).chain([("a failed line", tint)]).collect();
    let fills: Vec<Drawn> = JOB_FILLS
        .iter()
        .flat_map(|fill| faces.iter().map(move |(face, rgb)| pair(fill, *rgb, format!("{fill} on {face}"), MARK)))
        .collect();
    let grounds = GROUNDS.iter().flat_map(|ground| {
        let pointed = mixed(colour("selected_row"), POINTED, colour(ground));
        let plain = GROUND_INKS.map(|ink| pair(ink, colour(ground), format!("{ink} on {ground}"), text));
        let pointed = ROW_INKS.map(|ink| pair(ink, pointed, format!("{ink} on a pointed-at row over {ground}"), text));
        plain.into_iter().chain(pointed)
    });
    grounds.chain(over).chain(held).chain(marks).chain(failed).chain(labels).chain(fills).collect()
}

#[test]
fn page_text_reads_on_its_fill_in_every_theme() {
    let (table, known) = (themes::read(THEMES), Known::read(Vec::new(), &[]));
    let read = read_roles(&styles(&known, PAGES[0]));
    let named = OVER.iter().chain(&HELD_FACES).chain(&MARKS).flat_map(|(ink, fill)| [*ink, *fill]);
    let every = named.chain(GROUNDS).chain(GROUND_INKS).chain(JOB_FILLS).chain([JOB_INK]);
    let unread: Vec<&str> = every.filter(|role| !read.contains(*role)).collect();
    assert!(unread.is_empty(), "the page reads none of {unread:?}");
    let faults = |(key, colours): &(String, HashMap<String, u32>)| {
        let low = |drawn: Drawn| {
            let ratio = contrast(drawn.ink, drawn.fill);
            (ratio < drawn.floor).then(|| format!("{key} {}: {ratio:.2}", drawn.name))
        };
        drawn(key, colours).into_iter().filter_map(low).collect::<Vec<_>>()
    };
    let all: Vec<String> = page_colours(&table).iter().flat_map(faults).collect();
    assert!(all.is_empty(), "{all:#?}");
}
