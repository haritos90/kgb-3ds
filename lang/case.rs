//! A capital first letter, shared with the build scripts.

/// Marks inside the name of a file or site.
const NAME_MARKS: [char; 3] = ['.', '_', '/'];

/// `text` with a capital; a name such as `boot.firm` stays.
pub fn capitalized(text: &str) -> String {
    let word = text.split(' ').next().unwrap_or_default();
    if word.trim_end_matches('.').contains(NAME_MARKS) {
        return text.to_string();
    }
    let mut chars = text.chars();
    chars.next().map_or_default(|first| first.to_uppercase().chain(chars).collect())
}
