//! Where lines may break: at spaces, and between CJK characters.

/// Marks that never start a line: closers, stops, small kana.
const CLOSERS: &str =
    "、。，．・：；？！ー々〜）］｝〕〉》」』】ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ｡｣､･ｧｨｩｪｫｬｭｮｯｰ),.:;!?]}";
/// Openers that never end a line.
const OPENERS: &str = "（［｛〔〈《「『【｢([{";

/// A run kept whole, and whether a space comes before.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Piece<'a> {
    pub text: &'a str,
    pub is_spaced: bool,
}

/// Scripts written without spaces: CJK marks, kana, Han, full-width forms.
fn is_unspaced(character: char) -> bool {
    matches!(character, '\u{3000}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FFEF}')
}

pub fn stays_with_previous(character: char) -> bool {
    CLOSERS.contains(character)
}

/// Whether a line may break between `before` and `after`.
fn may_break(before: char, after: char) -> bool {
    (is_unspaced(before) || is_unspaced(after)) && !stays_with_previous(after) && !OPENERS.contains(before)
}

/// `word` cut where unspaced scripts allow a break.
fn runs(word: &str) -> impl Iterator<Item = &str> {
    let mut rest = word;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut pairs = rest.char_indices().zip(rest.chars().skip(1));
        let found = pairs.find(|&((_, before), after)| may_break(before, after));
        let (run, after) = rest.split_at(found.map_or(rest.len(), |((at, before), _)| at + before.len_utf8()));
        rest = after;
        Some(run)
    })
}

/// `text` cut wherever a line may break.
pub fn pieces(text: &str) -> impl Iterator<Item = Piece<'_>> {
    let words = text.split_whitespace().enumerate();
    words.flat_map(|(i, word)| {
        runs(word).enumerate().map(move |(n, run)| Piece { text: run, is_spaced: i > 0 && n == 0 })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str) -> Vec<&str> {
        pieces(text).map(|piece| piece.text).collect()
    }

    #[test]
    fn spaced_text_breaks_only_at_spaces() {
        assert_eq!(texts("  Save data  will be removed "), ["Save", "data", "will", "be", "removed"]);
        let spaced: Vec<bool> = pieces("a b").map(|piece| piece.is_spaced).collect();
        assert_eq!(spaced, [false, true]);
    }

    #[test]
    fn unspaced_text_breaks_between_characters_but_not_before_closers() {
        assert_eq!(texts("ゲーム、「冒険」。"), ["ゲー", "ム、", "「冒", "険」。"]);
        assert_eq!(texts("Name漢字!"), ["Name", "漢", "字!"]);
        let pieces: Vec<Piece> = pieces("ab 漢字").collect();
        assert_eq!(pieces[1], Piece { text: "漢", is_spaced: true });
        assert_eq!(pieces[2], Piece { text: "字", is_spaced: false });
    }
}
