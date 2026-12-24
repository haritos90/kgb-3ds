//! Web pages with table texts and server constants spliced in.

#![expect(clippy::panic, reason = "invalid page template stops the build or test")]

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;
use std::fs;

use crate::app;
use crate::case::capitalized;
use crate::table;
use crate::themes::{self, Value};

const TRANSLATIONS: &str = "../lang/translations.tsv";
const THEMES: &str = "../ui/themes.tsv";
/// The style line the page colours replace.
const PALETTE_MARK: &str = "{{palette}}";
/// The themes the browser's schemes show; the first by default.
const SCHEMES: [&str; 2] = ["light", "dark"];
/// The root's attribute naming a theme; else the browser's.
const THEME_ATTRIBUTE: &str = "data-theme";
/// The role whose brightness makes a theme light or dark.
const GROUND: &str = "surface";
/// Rec. 601 weights of red, green and blue, in thousandths.
const BRIGHTNESS_WEIGHTS: [u32; 3] = [299, 587, 114];
const WEIGHTS_TOTAL: u32 = 1000;
/// Grounds darker than this, of 255, make dark themes.
const DARK_BELOW: u32 = 128;
/// Shares are of 255; styles mix by percent.
const SHARE_WHOLE: u32 = 255;
const PERCENT: u32 = 100;
/// The markup an option per theme replaces.
const THEME_OPTIONS_MARK: &str = "{{theme_options}}";
/// A theme's label row is this prefix and its key.
const THEME_LABEL: &str = "value_";
/// A colour a style reads, such as `var(--accent)`.
const COLOUR_MARK: &str = "var(--";
const COLOUR_END: char = ')';
/// The language the pages carry.
const ENGLISH: &str = "en";
/// A text in markup, such as `{{t.tab_files}}`.
const TEXT_MARK: &str = "{{t.";
/// A constant in markup, such as `{{c.name}}`.
const CONSTANT_MARK: &str = "{{c.";
const MARK_END: &str = "}}";
/// The script line the tables replace.
const TABLES_MARK: &str = "{{tables}}";
/// The names a script reads each table by.
const TEXTS: &str = "T";
const FAILURES: &str = "F";
const CONSTANTS: &str = "C";
/// Constants the pages read: name, Rust source, constant.
pub const SOURCES: [(&str, &str, &str); 12] = [
    ("api", "src/api/mod.rs", "PREFIX"),
    ("page_header", "src/auth.rs", "PAGE_HEADER"),
    ("nand_field", "src/failure.rs", "NAND_PIN_FIELD"),
    ("form_type", "src/http/media.rs", "FORM_TYPE"),
    ("json_media", "src/http/media.rs", "JSON_MEDIA"),
    ("internet_file", "src/api/debug/probe.rs", "INTERNET_FILE"),
    ("max_pause_ms", "src/platform/pacing.rs", "MAX_PAUSE_MS"),
    ("max_call_bytes", "src/platform/pacing.rs", "MAX_CALL_BYTES"),
    ("max_socket_bytes", "src/platform/pacing.rs", "MAX_SOCKET_BYTES"),
    ("browser_theme", "src/config/web_theme.rs", "BROWSER"),
    ("undo_header", "src/dav/mod.rs", "UNDO_HEADER"),
    ("unlisted_header", "src/http/request.rs", "UNLISTED_HEADER"),
];
/// The launcher's folder, which holds the app's.
pub const HOMEBREW: (&str, &str) = ("src/card.rs", "HOMEBREW");

/// One row of `failures.tsv`, by translation keys.
pub struct Failure {
    pub key: String,
    pub message: String,
    pub fix: String,
}

/// A constant as its Rust source writes it.
enum Constant {
    Text(String),
    Number(u64),
}

impl Constant {
    fn script(&self) -> String {
        match self {
            Constant::Text(text) => quoted(text),
            Constant::Number(n) => n.to_string(),
        }
    }

    fn markup(&self) -> String {
        match self {
            Constant::Text(text) => escaped(text),
            Constant::Number(n) => n.to_string(),
        }
    }
}

/// A theme as the pages name it.
struct PageTheme {
    key: String,
    /// Its `color-scheme`: light or dark, by its ground.
    scheme: &'static str,
}

/// The page colours of every theme.
struct Palette {
    /// In the table's order.
    themes: Vec<PageTheme>,
    /// The themes the browser's schemes show, by place.
    browser: [usize; SCHEMES.len()],
    /// Values by style name, one per theme.
    colours: HashMap<String, Vec<String>>,
}

/// What a page may splice in.
pub struct Known {
    texts: HashMap<String, String>,
    failures: Vec<Failure>,
    constants: HashMap<String, Constant>,
    palette: Palette,
}

impl Known {
    /// Texts, failures, constants and title ID halves.
    pub fn read(failures: Vec<Failure>, highs: &[(&str, u32, &str)]) -> Known {
        let table = table::read(TRANSLATIONS);
        let english = table.codes.iter().position(|code| code == ENGLISH);
        let english = english.unwrap_or_else(|| panic!("{TRANSLATIONS}: no `{ENGLISH}` column"));
        let numbered = |row: table::Row| {
            let text = table::numbered(&row.texts[english], &row.names());
            (row.key, text)
        };
        let texts = table.rows.into_iter().map(numbered).collect();
        let sourced = SOURCES.iter().map(|(name, file, constant)| (name.to_string(), value(file, constant)));
        let halves = highs.iter().map(|(name, high, _)| (name.to_lowercase(), Constant::Text(format!("{high:08X}"))));
        let constants = sourced.chain(halves).chain(named()).collect();
        Known { texts, failures, constants, palette: palette() }
    }

    /// `page` with its marks filled; unknown names stop the build.
    pub fn splice(&self, name: &str, page: &str) -> String {
        let page = marks(name, page, TEXT_MARK, &|key| escaped(self.text(name, key)));
        let page = marks(name, &page, CONSTANT_MARK, &|key| self.constant(name, key).markup());
        let page =
            if page.contains(TABLES_MARK) { page.replacen(TABLES_MARK, &self.tables(name, &page), 1) } else { page };
        let has_options = page.contains(THEME_OPTIONS_MARK);
        let page = if has_options { page.replacen(THEME_OPTIONS_MARK, &self.theme_options(name), 1) } else { page };
        let is_coloured = page.contains(COLOUR_MARK);
        assert!(!is_coloured || page.contains(PALETTE_MARK), "{name}: reads colours but has no `{PALETTE_MARK}`");
        if is_coloured { page.replacen(PALETTE_MARK, &self.palette(name, &page), 1) } else { page }
    }

    /// The colours `text` reads: the browser's, then each theme's.
    fn palette(&self, page: &str, text: &str) -> String {
        let read = text
            .match_indices(COLOUR_MARK)
            .filter_map(|(at, _)| text[at + COLOUR_MARK.len()..].split(COLOUR_END).next());
        let names: BTreeSet<&str> = read.collect();
        let colour = |name: &str| {
            self.palette.colours.get(name).unwrap_or_else(|| panic!("{page}: no page value `{name}` in {THEMES}"))
        };
        let values = |theme: usize| {
            let values: Vec<String> = names.iter().map(|name| format!("--{name}: {};", colour(name)[theme])).collect();
            values.join(" ")
        };
        let [light, dark] = self.palette.browser;
        let themes: Vec<String> = self
            .palette
            .themes
            .iter()
            .enumerate()
            .map(|(at, PageTheme { key, scheme })| {
                format!("\n    :root[{THEME_ATTRIBUTE}=\"{key}\"] {{ color-scheme: {scheme}; {} }}", values(at))
            })
            .collect();
        format!(
            ":root {{ color-scheme: {}; {} }}\n    @media (prefers-color-scheme: {}) {{\n      :root {{ {} }}\n    }}{}",
            SCHEMES.join(" "),
            values(light),
            SCHEMES[1],
            values(dark),
            themes.concat()
        )
    }

    /// An option per theme: its key, named by its label.
    fn theme_options(&self, page: &str) -> String {
        let option = |theme: &PageTheme| {
            let label = self.text(page, &format!("{THEME_LABEL}{}", theme.key));
            format!("<option value=\"{}\">{}</option>", theme.key, escaped(label))
        };
        self.palette.themes.iter().map(option).collect::<Vec<_>>().concat()
    }

    fn text(&self, page: &str, key: &str) -> &str {
        self.texts.get(key).unwrap_or_else(|| panic!("{page}: no text `{key}` in {TRANSLATIONS}"))
    }

    fn constant(&self, page: &str, name: &str) -> &Constant {
        self.constants.get(name).unwrap_or_else(|| panic!("{page}: no constant `{name}`"))
    }

    /// The texts, failures and constants the script reads.
    fn tables(&self, page: &str, text: &str) -> String {
        let pair = |key: &str, value: String| format!("{}:{value}", quoted(key));
        let texts = names(text, TEXTS).into_iter().map(|key| pair(key, quoted(self.text(page, key))));
        let failures = names(text, FAILURES).into_iter().map(|key| {
            let found = self.failures.iter().find(|failure| failure.key == key);
            let failure = found.unwrap_or_else(|| panic!("{page}: no failure `{key}`"));
            let [message, fix] = [&failure.message, &failure.fix].map(|key| quoted(&capitalized(self.text(page, key))));
            pair(key, format!("[{message},{fix}]"))
        });
        let constants = names(text, CONSTANTS).into_iter().map(|name| pair(name, self.constant(page, name).script()));
        let table = |name: &str, items: Vec<String>| format!("const {name} = {{{}}};", items.join(","));
        [table(TEXTS, texts.collect()), table(FAILURES, failures.collect()), table(CONSTANTS, constants.collect())]
            .join("\n    ")
    }
}

/// The table's page colours by style name, per theme.
fn palette() -> Palette {
    let table = themes::read(THEMES);
    let rows: Vec<&themes::Row> = table.on(themes::PAGE).collect();
    let ground = rows.iter().find(|row| row.role == GROUND);
    let ground = ground.unwrap_or_else(|| panic!("{THEMES}: no page `{GROUND}`"));
    let themes: Vec<PageTheme> = table
        .keys
        .iter()
        .zip(&ground.values)
        .map(|(key, value)| PageTheme { key: key.clone(), scheme: scheme(&ground.at, *value) })
        .collect();
    let column = |name: &str| {
        let at = themes.iter().position(|theme| theme.key == name);
        let at = at.unwrap_or_else(|| panic!("{THEMES}: no `{name}` theme for the pages"));
        assert_eq!(themes[at].scheme, name, "{THEMES}: the `{name}` theme's page {GROUND} is not {name}");
        at
    };
    let browser = SCHEMES.map(column);
    let style = |row: &&themes::Row| (row.role.replace('_', "-"), row.values.iter().map(|value| css(*value)).collect());
    // Roles without a page row take the screen's value.
    let is_new = |row: &&themes::Row| rows.iter().all(|page| page.role != row.role);
    let screen: Vec<&themes::Row> = table.on(themes::SCREEN).filter(is_new).collect();
    Palette { colours: rows.iter().chain(&screen).map(style).collect(), themes, browser }
}

/// Dark when a ground of `value` is dark, else light.
fn scheme(at: &str, value: Value) -> &'static str {
    let Value::Colour { rgb, .. } = value else { panic!("{at}: a page takes a colour, not a share") };
    let [_, red, green, blue] = rgb.to_be_bytes();
    let channels = [red, green, blue].map(u32::from);
    let weighed: u32 = channels.iter().zip(BRIGHTNESS_WEIGHTS).map(|(channel, weight)| channel * weight).sum();
    if weighed / WEIGHTS_TOTAL < DARK_BELOW { SCHEMES[1] } else { SCHEMES[0] }
}

/// A value as a style writes it.
fn css(value: Value) -> String {
    match value {
        Value::Colour { rgb, alpha: None } => format!("#{rgb:06x}"),
        Value::Colour { rgb, alpha: Some(alpha) } => format!("#{rgb:06x}{alpha:02x}"),
        Value::Share(share) => format!("{}%", (u32::from(share) * PERCENT + SHARE_WHOLE / 2) / SHARE_WHOLE),
    }
}

/// `page` with each `mark`…`}}` replaced by `fill` of its name.
fn marks(page_name: &str, page: &str, mark: &str, fill: &dyn Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(page.len());
    let mut rest = page;
    while let Some(start) = rest.find(mark) {
        let after = &rest[start + mark.len()..];
        let end = after.find(MARK_END).unwrap_or_else(|| panic!("{page_name}: `{mark}` is not closed"));
        out.push_str(&rest[..start]);
        out.push_str(&fill(&after[..end]));
        rest = &after[end + MARK_END.len()..];
    }
    out + rest
}

/// The names a script reads from `table`, such as `T.key`.
fn names<'a>(text: &'a str, table: &str) -> BTreeSet<&'a str> {
    let mark = format!("{table}.");
    let is_word = |character: char| character.is_ascii_alphanumeric() || character == '_';
    let starts_name = |at: &usize| {
        !text[..*at].ends_with(|character: char| is_word(character) || character == '.' || character == '$')
    };
    let name = |at: usize| {
        let rest = &text[at + mark.len()..];
        &rest[..rest.find(|character: char| !is_word(character)).unwrap_or(rest.len())]
    };
    text.match_indices(&mark).map(|(at, _)| at).filter(starts_name).map(name).collect()
}

/// The app's name, folder, upload header and part ending.
fn named() -> [(String, Constant); 4] {
    let Constant::Text(homebrew) = value(HOMEBREW.0, HOMEBREW.1) else { panic!("{}: not a path", HOMEBREW.0) };
    let folder = format!("{homebrew}/{}", app::ID);
    let upload = format!("x-{}-upload", app::ID);
    [
        ("name".into(), Constant::Text(app::NAME.into())),
        ("app_dir".into(), Constant::Text(folder)),
        ("upload_header".into(), Constant::Text(upload)),
        ("part_ending".into(), Constant::Text(format!(".{}-part", app::ID))),
    ]
}

/// The literal of `const name` in `file`, else a stop.
fn value(file: &str, name: &str) -> Constant {
    let text = fs::read_to_string(file).unwrap();
    let head = format!("const {name}: ");
    let mut found = text.match_indices(&head).map(|(at, _)| &text[at + head.len()..]);
    let declared = found.next().unwrap_or_else(|| panic!("{file}: no `{head}`"));
    assert!(found.next().is_none(), "{file}: two `{head}`");
    let declared = &declared[..declared.find(';').unwrap_or_else(|| panic!("{file}: `{name}` has no end"))];
    let (_, literal) = declared.split_once(" = ").unwrap_or_else(|| panic!("{file}: `{name}` has no value"));
    let digits = literal.replace('_', "");
    let number = match digits.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => digits.parse().ok(),
    };
    let text =
        literal.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')).filter(|inner| !inner.contains(['\\', '"']));
    match (text, number) {
        (Some(text), _) => Constant::Text(text.to_string()),
        (None, Some(n)) => Constant::Number(n),
        (None, None) => panic!("{file}: `{name}` is not a plain string or number"),
    }
}

/// `text` as a script string.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '"' | '\\' => write!(out, "\\{character}").unwrap(),
            '<' => out.push_str("\\u003c"),
            character if character.is_control() => write!(out, "\\u{:04x}", u32::from(character)).unwrap(),
            character => out.push(character),
        }
    }
    out + "\""
}

/// `text` as markup.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
