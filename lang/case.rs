//! A capital first letter, shared with the build scripts.

/// `text` with its first letter capital, in any script.
pub fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_default(|first| first.to_uppercase().chain(chars).collect())
}
