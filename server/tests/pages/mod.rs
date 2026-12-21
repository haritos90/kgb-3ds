//! What the page sources spell instead of taking from tables.

#[path = "../../parts.rs"]
mod parts;

pub use parts::parts;

use crate::source::root;

/// The pages and their parts.
pub const WEB: &str = "server/web";
/// Pages whose words come from the text table.
pub const PAGES: [&str; 3] = ["index.html", "login.html", "speed.html"];
/// Attributes a person reads.
const READ_ATTRIBUTES: [&str; 4] = ["aria-label=\"", "placeholder=\"", "title=\"", "alt=\""];
/// Colour names a page may not spell; `#` colour lengths.
const COLOUR_NAMES: [&str; 4] = ["white", "black", "rgb(", "hsl("];
const HEX_COLOURS: [usize; 4] = [3, 4, 6, 8];

/// A page with its parts in, as built.
pub fn page(name: &str) -> String {
    parts::assembled(&root().join(WEB), name)
}

/// `text` without each part from `open` to `close`.
fn without(text: &str, open: &str, close: &str) -> String {
    let mut kept = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(open) {
        kept.push_str(&rest[..start]);
        rest = rest[start..].find(close).map_or("", |end| &rest[start + end + close.len()..]);
    }
    kept + rest
}

/// The string literals of a script, comment lines aside.
fn literals(script: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in script.lines().filter(|line| !line.trim_start().starts_with("//")) {
        let (mut quote, mut text, mut escaped) = (None, String::new(), false);
        for character in line.chars() {
            match quote {
                Some(_) if escaped => {
                    escaped = false;
                    text.push(character);
                }
                Some(_) if character == '\\' => escaped = true,
                Some(open) if character == open => {
                    quote = None;
                    found.push(std::mem::take(&mut text));
                }
                Some(_) => text.push(character),
                None => quote = ['"', '\''].contains(&character).then_some(character),
            }
        }
    }
    found
}

/// Whether a literal reads as words: `Cancel`, `Not found`.
fn is_words(text: &str) -> bool {
    let is_capital_word = |word: &str| {
        let mut letters = word.chars();
        letters.next().is_some_and(|character| character.is_ascii_uppercase())
            && word.len() > 1
            && letters.all(|character| character.is_ascii_lowercase())
    };
    let words: Vec<&str> = text.split(' ').collect();
    let starts_phrase = |pair: &[&str]| {
        is_capital_word(pair[0]) && pair[1].starts_with(|character: char| character.is_ascii_alphabetic())
    };
    is_capital_word(text) || text.ends_with('…') || words.windows(2).any(starts_phrase)
}

/// Words a page spells instead of marking them.
pub fn page_words(page: &str) -> Vec<String> {
    let is_spelled = |text: &str| without(text, "{{", "}}").chars().any(|character| character.is_ascii_alphabetic());
    let unstyled = without(page, "<style>", "</style>");
    let markup = without(&without(&unstyled, "<script>", "</script>"), "<!--", "-->");
    let texts = markup.split('<').filter_map(|part| part.split_once('>')).map(|(_, text)| text.trim());
    let attributes = READ_ATTRIBUTES
        .iter()
        .flat_map(|attribute| markup.split(attribute).skip(1).filter_map(|rest| rest.split('"').next()));
    let scripts = unstyled.split("<script>").skip(1).filter_map(|rest| rest.split("</script>").next());
    let spelled = texts.chain(attributes).filter(|text| is_spelled(text)).map(String::from);
    spelled.chain(scripts.flat_map(literals).filter(|text| is_words(text))).collect()
}

/// Colours `page` spells instead of taking them from the table.
pub fn page_colours(page: &str) -> Vec<String> {
    let is_word = |character: char| character.is_alphanumeric() || character == '-' || character == '_';
    let hex = page.match_indices('#').filter_map(|(at, _)| {
        let digits: String = page[at + 1..].chars().take_while(char::is_ascii_hexdigit).collect();
        let is_whole = !page[at + 1 + digits.len()..].starts_with(is_word) && !page[..at].ends_with('&');
        (is_whole && HEX_COLOURS.contains(&digits.len())).then(|| format!("#{digits}"))
    });
    let is_name =
        |(at, name): &(usize, &str)| !page[..*at].ends_with(is_word) && !page[at + name.len()..].starts_with(is_word);
    let names =
        COLOUR_NAMES.iter().flat_map(|name| page.match_indices(name).filter(is_name).map(|(_, name)| name.to_string()));
    hex.chain(names).collect()
}
