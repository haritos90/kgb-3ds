//! The packed pages' squeeze: tokens, needed breaks and texts survive.

#[path = "../parts.rs"]
#[expect(dead_code, reason = "the conventions test lists the parts")]
mod parts;
#[path = "../strip.rs"]
mod strip;

use std::path::Path;

use strip::{Gap, Token, script, strip, style, tokens};

/// The pages, in the crate's folder.
const WEB: &str = "web";
const PAGES: [&str; 3] = ["index.html", "login.html", "speed.html"];
/// Tags and markers the squeeze must keep in number.
const KEPT: [&str; 6] = ["<script>", "</script>", "<style>", "</style>", "<main>", "<!--"];

/// The text inside each `<tag>` of `page`.
fn blocks<'a>(page: &'a str, tag: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    page.split(open.as_str()).skip(1).filter_map(|rest| rest.split(close.as_str()).next()).collect()
}

fn texts<'a>(found: &[Token<'a>]) -> Vec<&'a str> {
    found.iter().map(|token| token.text).collect()
}

/// Whether a statement could end between these two tokens.
fn could_end(last: &str, next: &str) -> bool {
    let ends = last.ends_with(|character: char| character.is_alphanumeric() || "_$)]}'\"`+-".contains(character));
    let starts =
        next.starts_with(|character: char| character.is_alphanumeric() || "_$([{'\"`+-/!~".contains(character));
    ends && starts
}

#[test]
fn scripts_keep_strings_patterns_and_templates() {
    let source = "const a = \"x // y\" + 'z' ; // gone\nconst b = s.replace(/\\/+/g, \"/\") / 2;\nreturn /=x/.test(c)\n\
        const t = `a ${b ? `c${d}e` : \"}\"} f`;\n/* gone */ x = a + +b - -c; y++\nz";
    let expected = "const a=\"x // y\"+'z';const b=s.replace(/\\/+/g,\"/\")/2;return/=x/.test(c)\n\
        const t=`a ${b?`c${d}e`:\"}\"} f`;x=a+ +b- -c;y++\nz";
    assert_eq!(script(source), expected);
}

#[test]
fn page_scripts_keep_every_token_and_each_break_a_statement_may_need() {
    for path in PAGES {
        let page = parts::assembled(Path::new(WEB), path);
        for block in blocks(&page, "script") {
            let squeezed = script(block);
            let (before, after) = (tokens(block), tokens(&squeezed));
            assert_eq!(texts(&after), texts(&before), "{path}");
            assert_eq!(script(&squeezed), squeezed, "{path}: squeezing twice changes it");
            for (at, (old, new)) in before.iter().zip(&after).enumerate().skip(1) {
                let needed = old.gap == Gap::LineBreak && could_end(before[at - 1].text, old.text);
                assert!(new.gap != Gap::LineBreak || old.gap == Gap::LineBreak, "{path}: a break before {}", old.text);
                assert!(!needed || new.gap == Gap::LineBreak, "{path}: the break before {} is gone", old.text);
            }
        }
    }
}

#[test]
fn styles_lose_comments_and_blanks_but_keep_strings_and_colours() {
    let sample = "a { color: red; } /* x */ b > c , d { content: \" ↑ \"; margin: 0 calc(1px - 2px) }";
    assert_eq!(style(sample), "a{color:red}b>c,d{content:\" ↑ \";margin:0 calc(1px - 2px)}");
    for path in PAGES {
        let page = parts::assembled(Path::new(WEB), path);
        for block in blocks(&page, "style") {
            let squeezed = style(block);
            assert_eq!(squeezed.matches("var(--").count(), block.matches("var(--").count(), "{path}");
            for quoted in block.split('"').skip(1).step_by(2) {
                assert!(squeezed.contains(&format!("\"{quoted}\"")), "{path}: {quoted}");
            }
        }
    }
}

#[test]
fn pages_keep_their_tags_markers_and_inline_spaces() {
    let sample =
        "<p>\n    <b>a</b> <i>b</i>\n</p>\n<script>\n  let a = 1;\n</script>\n<style>\n  p { margin: 0 }\n</style>";
    assert_eq!(strip(sample), "<p>\n<b>a</b> <i>b</i>\n</p>\n<script>let a=1;</script>\n<style>p{margin:0}</style>");
    for path in PAGES {
        let page = parts::assembled(Path::new(WEB), path);
        let stripped = strip(&page);
        for tag in KEPT {
            assert_eq!(stripped.matches(tag).count(), page.matches(tag).count(), "{path}: {tag}");
        }
        assert!(stripped.len() < page.len(), "{path}");
    }
}
