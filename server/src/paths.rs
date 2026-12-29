//! Card paths: decoding, checking, comparing.

use std::cmp::Ordering;
use std::fmt;

/// The longest file name FAT stores, in UTF-16 units.
pub const MAX_NAME_UNITS: usize = 255;
/// Numbers tried beside a taken name.
const NUMBERS_MAX: u32 = 99;
/// What a FAT short name puts before its number.
const SHORT_NAME_MARK: char = '~';

/// Percent-decodes URL text; with `is_plus_space`, `+` is a space.
pub fn decode(raw: &str, is_plus_space: bool) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let digit = |at: usize| bytes.get(at).and_then(|byte| (*byte as char).to_digit(16));
                out.push(u8::try_from(digit(i + 1)? << 4 | digit(i + 2)?).ok()?);
                i += 3;
            }
            b'+' if is_plus_space => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// A character the card refuses in any name.
pub fn is_reserved(character: char) -> bool {
    character.is_control() || "/\\:*?\"<>|".contains(character)
}

/// `text`'s length as the card counts it.
pub fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Whether `name` is short enough for the card.
pub fn fits(name: &str) -> bool {
    units(name) <= MAX_NAME_UNITS
}

/// Why the card refuses a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameFault {
    /// It holds this reserved character.
    Reserved(char),
    /// It ends with a dot or a space.
    BadEnd,
    TooLong,
}

/// Why the card refuses `name`, which is not empty.
pub fn name_fault(name: &str) -> Option<NameFault> {
    let reserved = name.chars().find(|character| is_reserved(*character));
    let bad_end = || name.ends_with([' ', '.']).then_some(NameFault::BadEnd);
    let too_long = || (!fits(name)).then_some(NameFault::TooLong);
    reserved.map(NameFault::Reserved).or_else(bad_end).or_else(too_long)
}

/// Whether the card accepts `name` for a file or folder.
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty() && name_fault(name).is_none()
}

/// `name` as the card takes it: reserved letters as spaces.
pub fn clean_name(name: &str) -> String {
    let spaced: String = name.chars().map(|character| if is_reserved(character) { ' ' } else { character }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches(['.', ' ']).to_string()
}

/// Normalizes to `/` or `/a/b`; rejects `..` and bad names.
pub fn normalize(path: &str) -> Option<String> {
    let mut out = String::with_capacity(path.len() + 1);
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if !is_valid_name(part) {
            return None;
        }
        out.push('/');
        out.push_str(part);
    }
    if out.is_empty() {
        out.push('/');
    }
    Some(out)
}

#[inline(never)]
pub fn parent(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) | None => "/",
        Some(i) => &path[..i],
    }
}

#[inline(never)]
pub fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or("")
}

/// `name` without its last extension.
pub fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// `name` numbered before its extension; a folder's at the end.
pub fn numbered(name: &str, is_folder: bool, n: u32) -> String {
    let stem = if is_folder { name } else { stem(name) };
    let (stem, extension) = if stem.is_empty() { (name, "") } else { (stem, &name[stem.len()..]) };
    let number = format!(" ({n})");
    // An ending leaving the stem no room is cut too.
    let is_kept = units(&number) + units(extension) < MAX_NAME_UNITS;
    let (stem, extension) = if is_kept { (stem, extension) } else { (name, "") };
    let room = MAX_NAME_UNITS - units(&number) - units(extension);
    let head = cut(stem, room);
    // Without a stem, drop the leading space.
    let number = if head.is_empty() { number.trim_start() } else { number.as_str() };
    format!("{head}{number}{extension}")
}

/// The longest start of `text` of at most `most` units.
pub fn cut(text: &str, most: usize) -> &str {
    let mut used = 0;
    let past = text.char_indices().find(|(_, letter)| {
        used += letter.len_utf16();
        used > most
    });
    &text[..past.map_or(text.len(), |(at, _)| at)]
}

/// `name` without the last number `numbered` may have given it.
pub fn unnumbered(name: &str) -> Option<String> {
    let unmarked = |(at, mark): (usize, &str)| {
        let after = &name[at + mark.len()..];
        let digits = after.find(|character: char| !character.is_ascii_digit())?;
        let rest = after[digits..].strip_prefix(')').filter(|_| digits > 0)?;
        Some(format!("{}{rest}", &name[..at]))
    };
    name.rmatch_indices(" (").find_map(unmarked)
}

/// The first path beside `path` numbered from `first` that `is_free`.
pub fn free_numbered(path: &str, dir: bool, first: u32, is_free: impl Fn(&str) -> bool) -> Option<String> {
    let (folder, name) = (parent(path), name(path));
    (first..=NUMBERS_MAX).map(|n| join(folder, &numbered(name, dir, n))).find(|beside| is_free(beside))
}

/// `text` case-folded as an owned string.
#[inline(never)]
#[optimize(size)]
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        for upper in letter.to_uppercase() {
            out.extend(upper.to_lowercase());
        }
    }
    out
}

/// `text` with case gone, as the card compares names.
pub fn folded(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().flat_map(char::to_uppercase).flat_map(char::to_lowercase)
}

#[cfg(not(target_os = "horizon"))]
thread_local! {
    /// Paths this thread compared, for tests.
    pub static COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether the card takes `first` and `second` for one path.
pub fn is_same(first: &str, second: &str) -> bool {
    #[cfg(not(target_os = "horizon"))]
    COMPARED.set(COMPARED.get() + 1);
    if first.is_ascii() && second.is_ascii() {
        return first.eq_ignore_ascii_case(second);
    }
    folded(first).eq(folded(second))
}

/// Whether `name` may be a short FAT name: `GAME~1.CIA`, `GAM~A1B2.CIA`.
pub fn is_short_name(name: &str) -> bool {
    // FAT drops trailing dots and spaces before it looks.
    let name = name.trim_end_matches(['.', ' ']);
    let (primary, extension) = name.split_once('.').unwrap_or((name, ""));
    let is_shaped = primary.chars().count() <= 8 && extension.chars().count() <= 3 && !extension.contains('.');
    let is_numbered = |after: &str| after.starts_with(|character: char| character.is_ascii_hexdigit());
    is_shaped && primary.split(SHORT_NAME_MARK).skip(1).any(is_numbered)
}

/// Whether `inner` lies below the folder `outer`, in any case.
pub fn is_inside(outer: &str, inner: &str) -> bool {
    let mut rest = folded(inner);
    folded(outer).all(|character| rest.next() == Some(character)) && rest.next() == Some('/')
}

/// Relocates `path` from `from` to `to` case-insensitively.
pub fn remap_prefix(path: &str, from: &str, to: &str) -> Option<String> {
    let from = from.trim_end_matches('/');
    let to = to.trim_end_matches('/');
    if from.is_empty() || !to.starts_with('/') {
        return None;
    }
    if is_same(path, from) {
        return (path != to).then(|| to.to_string());
    }
    if !is_inside(from, path) {
        return None;
    }
    let prefix_slashes = from.bytes().filter(|&byte| byte == b'/').count();
    let mut seen = 0usize;
    let slash_at = path.bytes().enumerate().find_map(|(i, byte)| {
        if byte == b'/' {
            seen += 1;
            (seen == prefix_slashes + 1).then_some(i)
        } else {
            None
        }
    })?;
    let next = format!("{to}{}", &path[slash_at..]);
    (next != path).then_some(next)
}

/// Whether a part of `path` is a Mac's metadata file.
pub fn is_junk(path: &str) -> bool {
    path.split('/').any(|text| text.starts_with("._") || text == ".DS_Store")
}

/// Names compared whatever their case.
#[optimize(speed)]
pub fn compare_names(left: &str, right: &str) -> Ordering {
    let is_alike = |(left, right): &(u8, u8)| left.is_ascii() && left.eq_ignore_ascii_case(right);
    let alike = left.bytes().zip(right.bytes()).take_while(is_alike).count();
    match (left.as_bytes().get(alike), right.as_bytes().get(alike)) {
        (Some(left), Some(right)) if left.is_ascii() && right.is_ascii() => {
            left.to_ascii_lowercase().cmp(&right.to_ascii_lowercase())
        }
        _ => compare_letters(&left[alike..], &right[alike..]),
    }
}

/// The same for names whose letters may not be ASCII.
#[inline(never)]
fn compare_letters(left: &str, right: &str) -> Ordering {
    left.chars().flat_map(char::to_lowercase).cmp(right.chars().flat_map(char::to_lowercase))
}

/// Whether `name` ends in one of `extensions`, whatever the case.
pub fn has_extension(name: &str, extensions: &[&str]) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, found)| extensions.iter().any(|extension| found.eq_ignore_ascii_case(extension)))
}

#[inline(never)]
pub fn join(dir: &str, name: &str) -> String {
    if dir == "/" { format!("/{name}") } else { format!("{dir}/{name}") }
}

/// `text` with all but letters, digits and `safe` percent-encoded.
pub fn percent_encode<'a>(text: &'a str, safe: &'a [u8]) -> impl fmt::Display + 'a {
    let is_safe = |letter: char| u8::try_from(letter).is_ok_and(|byte| safe.contains(&byte));
    let is_coded = move |letter: char| !letter.is_ascii_alphanumeric() && !is_safe(letter);
    fmt::from_fn(move |formatter| {
        text.split_inclusive(is_coded).try_for_each(|piece| {
            let plain = piece.trim_end_matches(is_coded);
            formatter.write_str(plain)?;
            piece[plain.len()..].bytes().try_for_each(|byte| write!(formatter, "%{byte:02X}"))
        })
    })
}

/// A path as an href; folders end with `/`.
pub fn href(path: &str, is_folder: bool) -> impl fmt::Display + '_ {
    let slash = if is_folder && !path.ends_with('/') { "/" } else { "" };
    fmt::from_fn(move |formatter| write!(formatter, "{}{slash}", percent_encode(path, b"/-._~!$&'()+,;=@")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes() {
        assert_eq!(normalize("").as_deref(), Some("/"));
        assert_eq!(normalize("//a/./b/").as_deref(), Some("/a/b"));
        assert_eq!(normalize("/a/../b"), None);
        assert_eq!(normalize("/a:b"), None);
        assert_eq!(normalize("/a./b"), None);
        assert_eq!(normalize("/apps/x y.cia").as_deref(), Some("/apps/x y.cia"));
    }

    #[test]
    fn names_the_card_can_hold() {
        assert!(is_valid_name("New folder") && is_valid_name("a.b") && is_valid_name("日本"));
        for bad in
            ["", ".", "..", "a/b", "a\\b", "a:b", "what?", "tab\there", "del\u{7F}", "dot.", "space ", &"x".repeat(256)]
        {
            assert!(!is_valid_name(bad), "{bad:?}");
        }
        let faults = [".", "..", "dot.", "a/b.", "a\\b", "what?", &"x".repeat(256)].map(name_fault);
        let reserved = |character| Some(NameFault::Reserved(character));
        let bad_end = Some(NameFault::BadEnd);
        let expected =
            [bad_end, bad_end, bad_end, reserved('/'), reserved('\\'), reserved('?'), Some(NameFault::TooLong)];
        assert_eq!(faults, expected);
        assert_eq!(clean_name(" Dash:  Karts\n7 ?.."), "Dash Karts 7");
        assert_eq!((clean_name("Isle / Villa"), clean_name(" ..\n")), ("Isle Villa".into(), String::new()));
    }

    #[test]
    fn a_name_is_measured_in_the_cards_units() {
        let (wide, astral) = ("\u{6f22}".repeat(255), format!("{}a", "\u{1F600}".repeat(127)));
        assert_eq!((wide.len(), astral.chars().count(), units(&astral)), (765, 128, 255));
        for name in ["x".repeat(255), wide, astral] {
            assert!(is_valid_name(&name) && normalize(&format!("/d/{name}")).is_some(), "{}", units(&name));
        }
        for name in ["x".repeat(256), "\u{6f22}".repeat(256), "\u{1F600}".repeat(128)] {
            assert!(!is_valid_name(&name) && normalize(&format!("/d/{name}")).is_none(), "{}", units(&name));
        }
    }

    #[test]
    fn decodes_and_encodes() {
        let path = decode("/r%C3%B6ms/a%20b+c.sfc", false).unwrap();
        assert_eq!(path, "/röms/a b+c.sfc");
        assert_eq!(href(&path, false).to_string(), "/r%C3%B6ms/a%20b+c.sfc");
        assert_eq!(href("/dir", true).to_string(), "/dir/");
        assert_eq!(decode("%zz", false), None);
        assert_eq!(decode("a+b", true).as_deref(), Some("a b"));
    }

    #[test]
    fn decodes_two_hex_digits_only() {
        assert_eq!(decode("%2f%2F", false).as_deref(), Some("//"));
        for raw in ["%+f", "%-1", "%2", "%", "%2g", "%g2", "% 2"] {
            assert_eq!(decode(raw, false), None, "{raw}");
        }
    }

    #[test]
    fn splits() {
        assert_eq!(parent("/a/b"), "/a");
        assert_eq!(parent("/a"), "/");
        assert_eq!(name("/a/b.cia"), "b.cia");
        assert_eq!((stem("b.tar.gz"), stem("b"), stem(".cia")), ("b.tar", "b", ""));
        assert_eq!((compare_names("Zeta", "alpha"), compare_names("ÄB", "äb")), (Ordering::Greater, Ordering::Equal));
        assert_eq!(join("/", "x"), "/x");
        assert_eq!(join("/a", "x"), "/a/x");
        assert!(is_inside("/a", "/a/b") && is_inside("/a/b", "/a/b/c/d"));
        assert!(!is_inside("/a", "/a") && !is_inside("/a", "/ab") && !is_inside("/a/b", "/a"));
        assert!(is_inside("/Dir", "/dir/sub") && !is_inside("/", "/a") && !is_inside("/Dir", "/dirt/sub"));
        assert!(is_same("/Saves/ß", "/saves/SS") && !is_same("/saves", "/saves2"));
        assert_eq!(
            remap_prefix("/MUSIC/AlbumA/01.wav", "/music/albuma", "/music/Renamed").as_deref(),
            Some("/music/Renamed/01.wav")
        );
        assert_eq!(remap_prefix("/music/AlbumA/01.wav", "/music/Album", "/music/Other"), None);
        assert_eq!(remap_prefix("/music/ß/a.wav", "/music/SS", "/music/new").as_deref(), Some("/music/new/a.wav"));
        assert_eq!(remap_prefix("/music/a.wav", "/music/a.wav", "/music/a.wav"), None);
    }

    #[test]
    fn ascii_names_compare_as_any_other() {
        let small = |name: &str| name.chars().flat_map(char::to_lowercase).collect::<String>();
        let names = [
            "", "a", "A", "ab", "aB", "a b", "a_", "Z", "b", "é", "É", "aé", "aÉb", "aeb", "k", "\u{212A}", "İ", "i",
            "ſ", "s", "S", "ß", "ss",
        ];
        for (left, right) in names.iter().flat_map(|left| names.iter().map(move |right| (left, right))) {
            assert_eq!(compare_names(left, right), small(left).cmp(&small(right)), "{left:?} {right:?}");
            assert_eq!(is_same(left, right), folded(left).eq(folded(right)), "{left:?} {right:?}");
        }
    }

    #[test]
    fn short_names_carry_a_number_after_the_mark() {
        for name in
            ["GAME~1.CIA", "SECUR~12", "ho1a2b~1.sha", "A~B~3", "SEC~A1B2", "sec~f00d", "readme~a.txt", "SECUR~1. "]
        {
            assert!(is_short_name(name), "{name}");
        }
        let long = ["SECURE~12", "notes~final-version.txt", "backup~2026-12-03.bin", "GAME~1.CIAX", "a.b~1", "a~1.b.c"];
        for name in ["notes~x.txt", "~", "a~", "plain.txt", ""].iter().chain(&long) {
            assert!(!is_short_name(name), "{name}");
        }
    }

    #[test]
    fn numbers_a_name_before_its_extension() {
        assert_eq!(
            (numbered("a.tar.gz", false, 2), numbered("a.b", true, 3)),
            ("a.tar (2).gz".into(), "a.b (3)".into())
        );
        assert_eq!((numbered("notes", false, 2), numbered(".cia", false, 2)), ("notes (2)".into(), ".cia (2)".into()));
        let taken = ["/d/a (2).txt", "/d/a (3).txt"];
        let free = |path: &str| !taken.contains(&path);
        assert_eq!(free_numbered("/d/a.txt", false, 2, free).as_deref(), Some("/d/a (4).txt"));
        assert_eq!(free_numbered("/a", true, 1, free).as_deref(), Some("/a (1)"));
        assert_eq!(free_numbered("/a", true, 1, |_| false), None);
    }

    #[test]
    fn a_number_comes_off_as_it_went_on() {
        for (name, is_folder) in
            [("a.tar.gz", false), ("a.b", true), ("notes", false), (".cia", false), ("x (1)", true)]
        {
            assert_eq!(unnumbered(&numbered(name, is_folder, 12)).as_deref(), Some(name), "{name}");
        }
        for name in ["notes", "a (x)", "a ()", "a (1", "a(1)", "a (1]"] {
            assert_eq!(unnumbered(name), None, "{name}");
        }
    }

    #[test]
    fn a_long_name_is_cut_to_take_its_number_and_keeps_its_ending() {
        for letter in ["x", "\u{6f22}", "\u{1f600}"] {
            let start = letter.repeat((MAX_NAME_UNITS - 4) / units(letter));
            let [file, folder] = [format!("{start}.bin"), letter.repeat(MAX_NAME_UNITS / units(letter))];
            for (name, is_folder, ending) in [(&file, false, ".bin"), (&folder, true, "")] {
                for n in [2, 99] {
                    let made = numbered(name, is_folder, n);
                    assert!(is_valid_name(&made) && units(&made) >= MAX_NAME_UNITS - 1, "{made}");
                    assert!(made.ends_with(&format!(" ({n}){ending}")), "{made}");
                    // Its number comes off, leaving the cut name.
                    let cut = unnumbered(&made).unwrap_or_default();
                    assert!(is_valid_name(&cut) && name.starts_with(stem(&cut)), "{cut}");
                }
            }
        }
        // An ending leaving no room is cut with the rest.
        let made = numbered(&format!("a.{}", "x".repeat(253)), false, 2);
        assert!(is_valid_name(&made) && made.ends_with(" (2)"), "{made}");
    }

    #[test]
    fn names_alike_until_the_cut_take_their_own_numbers() {
        let [first, second] = ["a", "b"].map(|last| format!("/d/{}{last}.bin", "x".repeat(250)));
        let mut taken = vec![first.clone(), second.clone()];
        for path in [&first, &second, &first] {
            let free = |beside: &str| !taken.iter().any(|path| is_same(path, beside));
            let beside = free_numbered(path, false, 2, free).unwrap();
            assert!(is_valid_name(name(&beside)), "{beside}");
            taken.push(beside);
        }
        assert!(taken[2..].iter().all(|path| taken.iter().filter(|other| is_same(path, other)).count() == 1));
    }

    #[test]
    fn a_cut_leaving_no_stem_starts_with_its_number() {
        // Two-unit stem dropped when one unit stays.
        let one_digit = numbered(&format!("\u{1f600}.{}", "x".repeat(249)), false, 2);
        assert_eq!(one_digit, format!("(2).{}", "x".repeat(249)));
        assert!(is_valid_name(&one_digit) && !one_digit.starts_with(' '), "{one_digit}");
        let two_digits = numbered(&format!("\u{1f600}.{}", "x".repeat(248)), false, 10);
        assert_eq!(two_digits, format!("(10).{}", "x".repeat(248)));
        assert!(is_valid_name(&two_digits) && !two_digits.starts_with(' '), "{two_digits}");
    }

    #[test]
    fn fold_matches_folded_for_ascii_and_unicode() {
        for sample in ["", "/3ds/App.3dsx", "/roms/Café/Straße.gba", "/MUSIC/Ёлка/İ.mp3"] {
            assert_eq!(fold(sample), folded(sample).collect::<String>(), "{sample}");
        }
    }
}
