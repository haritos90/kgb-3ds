//! The web pages and the PIN page before them.

use std::sync::OnceLock;

use lang::{Label, Language, capitalized};
use miniz_oxide::inflate::decompress_to_vec;
use sha2::{Digest, Sha256};

use crate::auth::base64;
use crate::bytes;
use crate::config::WebTheme;
use crate::failure::{Failure, Result};
use crate::http::media::HTML_TYPE;
use crate::http::{Reply, Request, Status};
use crate::state::Realm;

const GZIP_HEAD_BYTES: usize = 10;
const GZIP_TRAILER_BYTES: usize = 8;
const LOGIN: &str = include_str!(concat!(env!("OUT_DIR"), "/login.html"));
pub const POLICY_HEADER: &str = "Content-Security-Policy";
/// What every page and refusal carries besides its policy.
pub const GUARD_HEADERS: [(&str, &str); 1] = [("Referrer-Policy", "no-referrer")];
/// Tags whose inline text a policy names by hash.
const INLINE_TAGS: [&str; 2] = ["script", "style"];

/// A page as `build.rs` gzips it.
pub struct Page {
    gzipped: &'static [u8],
    /// Its `Content-Security-Policy`, made at first use.
    policy: OnceLock<String>,
}

/// Files, titles, log and installs.
pub static INDEX: Page = Page::new(include_bytes!(concat!(env!("OUT_DIR"), "/index.html.gz")));
/// The transfer speed tests, behind `debug=on`.
pub static SPEED: Page = Page::new(include_bytes!(concat!(env!("OUT_DIR"), "/speed.html.gz")));
static LOGIN_POLICY: OnceLock<String> = OnceLock::new();

/// What the PIN page says above its field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    Nothing,
    WrongPin,
    /// A page PIN of the minutes before.
    Expired,
    /// Too many wrong PINs, in the refusal's own words.
    Held(&'static str),
}

/// What the PIN page says for one realm.
struct Wording {
    prompt: Label,
    /// How a file app signs in.
    apps: Label,
    /// The field's type and what a browser may fill in.
    field: (&'static str, &'static str),
}

impl Wording {
    fn of(realm: Realm) -> Wording {
        match realm {
            // On screen for a minute: neither hidden nor saved.
            Realm::Normal => {
                Wording { prompt: Label::WebPinPrompt, apps: Label::SignInApps, field: ("text", "one-time-code") }
            }
            Realm::Nand => Wording {
                prompt: Label::PinPadTitle,
                apps: Label::SignInAppsNand,
                field: ("password", "current-password"),
            },
        }
    }
}

impl Page {
    const fn new(gzipped: &'static [u8]) -> Page {
        Page { gzipped, policy: OnceLock::new() }
    }

    /// It gzipped, or whole if gzip is refused.
    pub fn serve(&'static self, request: &Request) -> Result<Reply<'static>> {
        let tag = self.etag();
        let unchanged = request.header("if-none-match").is_some_and(|tags| matches_tag(tags, &tag));
        let accepts_gzip = request.header("accept-encoding").is_some_and(accepts_gzip);
        let fields = |status| {
            Reply::new(status)
                .header("Content-Type", HTML_TYPE)
                .header("ETag", tag)
                .header("Cache-Control", "private, no-cache")
                .header("Vary", "Accept-Encoding")
                .header(POLICY_HEADER, self.policy())
                .with(GUARD_HEADERS)
        };
        Ok(if unchanged {
            fields(Status::NOT_MODIFIED)
        } else if accepts_gzip {
            fields(Status::OK).header("Content-Encoding", "gzip").bytes(self.gzipped)
        } else {
            fields(Status::OK).bytes(self.whole().map_err(|_| Failure::Failed)?)
        })
    }

    /// The page unpacked.
    fn whole(&self) -> std::result::Result<Vec<u8>, miniz_oxide::inflate::DecompressError> {
        decompress_to_vec(&self.gzipped[GZIP_HEAD_BYTES..self.gzipped.len() - GZIP_TRAILER_BYTES])
    }

    /// Its checksum, quoted.
    fn etag(&self) -> String {
        let crc = bytes::u32_le(self.gzipped, self.gzipped.len() - GZIP_TRAILER_BYTES).unwrap_or_default();
        format!("\"{crc:08x}\"")
    }

    /// What it may run and load; nothing inline if unreadable.
    fn policy(&self) -> &str {
        let text = || self.whole().ok().and_then(|bytes| String::from_utf8(bytes).ok()).unwrap_or_default();
        self.policy.get_or_init(|| policy(&text()))
    }
}

/// The policy of the PIN page.
pub(crate) fn login_policy() -> &'static str {
    LOGIN_POLICY.get_or_init(|| policy(LOGIN))
}

/// A policy allowing `page`'s own inline script and style only.
fn policy(page: &str) -> String {
    let [script, style] = INLINE_TAGS.map(|tag| hashes(page, tag));
    format!(
        "default-src 'none'; script-src {script}; style-src {style}; connect-src 'self'; img-src data:; \
         form-action 'self'; base-uri 'none'; frame-ancestors 'none'"
    )
}

/// The `'sha256-…'` sources of `tag`'s inline texts, or `'none'`.
fn hashes(page: &str, tag: &str) -> String {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut found = Vec::new();
    let mut rest = page;
    while let Some(start) = rest.find(&open).map(|at| at + open.len()) {
        let Some(length) = rest[start..].find(&close) else { break };
        found.push(format!("'sha256-{}'", base64::encode(&Sha256::digest(&rest[start..start + length]))));
        rest = &rest[start + length + close.len()..];
    }
    if found.is_empty() { "'none'".to_string() } else { found.join(" ") }
}

/// Whether an `If-None-Match` value names `tag`.
fn matches_tag(listed: &str, tag: &str) -> bool {
    listed.split(',').map(|item| item.trim().trim_start_matches("W/")).any(|item| item == tag || item == "*")
}

/// Whether an `Accept-Encoding` value takes gzip.
fn accepts_gzip(listed: &str) -> bool {
    listed.split(',').any(|item| {
        let (name, quality) = item.split_once(';').unwrap_or((item, ""));
        name.trim().eq_ignore_ascii_case("gzip") && quality.replace(' ', "") != "q=0"
    })
}

/// The PIN page for `realm`'s PIN, in `theme` if named.
pub(crate) fn login(realm: Realm, notice: Notice, language: Language, theme: WebTheme) -> String {
    let words = Wording::of(realm);
    let error = match notice {
        Notice::Nothing => String::new(),
        Notice::WrongPin => format!("<p class=\"error\">{}</p>", language.text(Label::PinPadWrong)),
        Notice::Expired => format!("<p class=\"error\">{}</p>", language.text(Label::WebPinExpired)),
        // Tickets are never held: name that way in.
        Notice::Held(cause) if realm == Realm::Normal => {
            let (cause, way_in) = (capitalized(cause), language.text(Label::WebPinHeld));
            format!("<p class=\"error\">{cause}</p><p>{way_in}</p>")
        }
        Notice::Held(cause) => format!("<p class=\"error\">{}</p>", capitalized(cause)),
    };
    LOGIN
        .replace("<!--error-->", &error)
        .replace("<!--prompt-->", language.text(words.prompt))
        .replace("<!--field-->", realm.field())
        .replace("<!--type-->", words.field.0)
        .replace("<!--fill-->", words.field.1)
        .replace("<!--apps-->", language.text(words.apps))
        .replace("<!--theme-->", theme.theme().map_or("", |theme| theme.key()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gzipped_pages_unpack_whole_with_every_mark_filled() {
        for page in [&INDEX, &SPEED] {
            let text = String::from_utf8(page.whole().unwrap()).unwrap();
            assert!(!text.contains("{{"), "a mark is left");
            assert_eq!(bytes::u32_le(page.gzipped, page.gzipped.len() - 4), Some(text.len() as u32));
            assert_eq!(page.etag().len(), 10);
            assert_eq!(page.policy(), policy(&text));
        }
        assert_ne!(INDEX.etag(), SPEED.etag());
    }

    #[test]
    fn the_pages_show_the_kept_theme_before_drawing_and_list_every_one() {
        let whole = |page: &Page| String::from_utf8(page.whole().unwrap()).unwrap();
        for text in [whole(&INDEX), whole(&SPEED)] {
            let kept = text.find("localStorage.getItem").unwrap();
            assert!(kept < text.find("<style>").unwrap() && kept < text.find("<main>").unwrap());
        }
        let index = whole(&INDEX);
        let (_, select) = index.split_once("<select id=\"webTheme\">").unwrap();
        let (themes, _) = select.split_once("</select>").unwrap();
        let options: Vec<&str> = themes.match_indices("<option ").map(|(at, _)| &themes[at..]).collect();
        assert_eq!(options.len(), WebTheme::ALL.len());
        for (option, theme) in options.iter().zip(WebTheme::ALL) {
            let label = Language::DEFAULT.text(theme.label());
            assert!(option.starts_with(&format!("<option value=\"{}\">{label}</option>", theme.key())), "{option}");
        }
    }

    #[test]
    fn the_page_names_every_storage_folder() {
        let index = String::from_utf8(INDEX.whole().unwrap()).unwrap();
        for folder in crate::storage::SHARED_FOLDERS {
            assert!(index.contains(&format!("\"{}\"", folder.name())), "{}", folder.name());
        }
    }

    #[test]
    fn the_page_pin_shows_as_typed_and_the_nand_pin_stays_hidden() {
        let page = |realm| login(realm, Notice::Nothing, Language::DEFAULT, WebTheme::default());
        let (page_pin, nand_pin) = (page(Realm::Normal), page(Realm::Nand));
        assert!(page_pin.contains("type=\"text\"") && page_pin.contains("autocomplete=\"one-time-code\""));
        assert!(nand_pin.contains("type=\"password\"") && nand_pin.contains("autocomplete=\"current-password\""));
        assert!(!page_pin.contains("<!--") && !nand_pin.contains("<!--"), "a mark is left");
    }

    #[test]
    fn the_pin_page_keeps_its_origin_on_the_form() {
        // Under no-referrer, browsers post the form as `Origin: null`.
        assert!(LOGIN.contains("<meta name=\"referrer\" content=\"same-origin\" />"), "{LOGIN}");
    }

    #[test]
    fn a_policy_names_each_inline_text_by_its_hash() {
        let page = "<style>a</style><p>x</p><script>a</script><script>b</script>";
        let policy = policy(page);
        let a_hash = "'sha256-ypeBEsobvcr6wjGzmiPcTaeG7/gUfE5yuYB3ha/uSLs='";
        let b_hash = "'sha256-PiPoFgA5WUoziU9lZOGxNIu9egCI1CxKy3PurtWcAJ0='";
        assert!(
            policy.contains(&format!("script-src {a_hash} {b_hash};"))
                && policy.contains(&format!("style-src {a_hash};")),
            "{policy}"
        );
        assert!(policy.starts_with("default-src 'none';") && policy.ends_with("frame-ancestors 'none'"), "{policy}");
        assert!(super::policy("<p>plain</p><script>unclosed").contains("script-src 'none'; style-src 'none';"));
        assert!(login_policy().contains("script-src 'none'; style-src 'sha256-"), "{}", login_policy());
    }

    #[test]
    fn tags_and_encodings_are_read_from_their_lists() {
        assert!(matches_tag("\"a\", W/\"b\"", "\"b\"") && matches_tag("*", "\"b\""));
        assert!(!matches_tag("\"a\"", "\"b\""));
        assert!(accepts_gzip("br, GZip;q=0.5") && accepts_gzip("gzip"));
        assert!(!accepts_gzip("gzip; q=0, br") && !accepts_gzip("identity"));
    }
}
