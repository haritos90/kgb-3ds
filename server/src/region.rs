//! The regions a title is locked to.

/// Region codes by console number and by icon file bit.
pub const CODES: [&str; 7] = ["JPN", "USA", "EUR", "AUS", "CHN", "KOR", "TWN"];
const ALL_BITS: u32 = 0x7F;
const EUROPE_BIT: u32 = 1 << 2;
const AUSTRALIA_BIT: u32 = 1 << 3;
/// Position of the destination letter, as in `CTR-P-AMKE`.
const CODE_LETTER_AT: usize = 3;
const CODE_LETTERS: usize = 4;
/// The destination letter of copies sold for every region.
const FREE_LETTER: u8 = b'A';

/// Codes a title is locked to; none when open.
pub fn locks(bits: u32) -> Vec<&'static str> {
    if bits & ALL_BITS == ALL_BITS {
        return Vec::new();
    }
    let europe_pair = bits & ALL_BITS == EUROPE_BIT | AUSTRALIA_BIT;
    let wanted = if europe_pair { EUROPE_BIT } else { bits };
    CODES.iter().enumerate().filter(|(i, _)| wanted & (1 << i) != 0).map(|(_, code)| *code).collect()
}

/// The letter of a product code that tells its destination.
fn destination(code: &str) -> Option<u8> {
    let letters = code.trim().rsplit('-').next().filter(|tail| tail.len() == CODE_LETTERS)?;
    letters.as_bytes().get(CODE_LETTER_AT).copied()
}

/// Whether a product code's last letter stands for every region.
pub(crate) fn is_free(code: &str) -> bool {
    destination(code) == Some(FREE_LETTER)
}

/// The code a product code's last letter names.
pub(crate) fn of_product_code(code: &str) -> Option<&'static str> {
    // Only the letters 3dbrew confirms.
    match destination(code)? {
        b'J' => Some("JPN"),
        b'E' => Some("USA"),
        b'P' => Some("EUR"),
        _ => None,
    }
}

/// The product code without its region letter, such as `CTR-P-AMK`.
pub(crate) fn game_code(code: &str) -> Option<&str> {
    let code = code.trim();
    let (_, letters) = code.rsplit_once('-').filter(|(_, letters)| letters.len() == CODE_LETTERS)?;
    code.get(..code.len() - letters.len() + CODE_LETTER_AT)
}

/// Such as "EUR" or "JPN/USA"; the product code fills in.
pub fn label(icon_bits: Option<u32>, product_code: Option<&str>) -> Option<String> {
    let from_icon = icon_bits.filter(|bits| bits & ALL_BITS != 0).map(|bits| locks(bits).join("/"));
    from_icon.or_else(|| product_code.and_then(of_product_code).map(String::from)).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_follow_fbi_region_order() {
        // Bit 0 is Japan, bit 6 Taiwan.
        assert_eq!(locks(0x01), ["JPN"]);
        assert_eq!(locks(0x02), ["USA"]);
        assert_eq!(locks(0x40), ["TWN"]);
        assert_eq!(locks(0x13), ["JPN", "USA", "CHN"]);
        assert!(locks(0x7F).is_empty());
        assert!(locks(0xFFFF_FFFF).is_empty());
        assert!(locks(0).is_empty());
    }

    #[test]
    fn europe_with_australia_reads_europe() {
        assert_eq!(locks(0x0C), ["EUR"]);
        assert_eq!(locks(0x04), ["EUR"]);
        assert_eq!(locks(0x08), ["AUS"]);
        assert_eq!(locks(0x0E), ["USA", "EUR", "AUS"]);
    }

    #[test]
    fn labels_join_with_slashes() {
        assert_eq!(label(Some(0x0C), None).as_deref(), Some("EUR"));
        assert_eq!(label(Some(0x03), None).as_deref(), Some("JPN/USA"));
        assert_eq!(label(Some(0x7F), None), None);
    }

    #[test]
    fn product_code_fills_in_without_a_lock() {
        assert_eq!(label(None, Some("CTR-P-AMKE")).as_deref(), Some("USA"));
        assert_eq!(label(Some(0), Some("CTR-P-AMKP")).as_deref(), Some("EUR"));
        assert_eq!(label(None, Some("CTR-N-AREJ")).as_deref(), Some("JPN"));
        assert_eq!(label(None, Some("CTR-P-ALGA")), None);
        assert_eq!(label(None, Some("CTR-P-AMKK")), None);
        assert_eq!(label(None, Some("CTR-P-AMK")), None);
        assert_eq!(label(None, Some("")), None);
        assert_eq!(label(None, None), None);
    }

    #[test]
    fn a_region_free_copy_names_no_region() {
        assert!(is_free("CTR-P-ALGA") && is_free(" KTR-N-BNEA "));
        assert!(!["CTR-P-AMKE", "CTR-P-AMKK", "CTR-P-AMA", "A", ""].into_iter().any(is_free));
    }

    #[test]
    fn regional_copies_share_a_game_code() {
        assert_eq!(game_code("CTR-P-AMKE"), Some("CTR-P-AMK"));
        assert_eq!(game_code(" KTR-N-BNEP "), Some("KTR-N-BNE"));
        assert_eq!((game_code("CTR-P-AMK"), game_code("AMKE"), game_code("")), (None, None, None));
    }

    #[test]
    fn an_icon_lock_wins_over_the_product_code() {
        assert_eq!(label(Some(0x01), Some("CTR-P-AMKE")).as_deref(), Some("JPN"));
        assert_eq!(label(Some(0x7F), Some("CTR-P-AMKE")), None);
    }
}
