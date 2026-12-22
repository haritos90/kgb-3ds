use super::*;
use crate::store::bounds::LOOKS;

fn pattern(text: &str) -> Pattern {
    Pattern::parse(text).unwrap_or_else(|| panic!("{text:?} is not taken"))
}

/// What follows the match of `text` in `name`.
fn after<'a>(text: &str, name: &'a str) -> Option<&'a str> {
    pattern(text).after(name, &Looks::of(LOOKS)).unwrap()
}

fn is_whole(text: &str, name: &str) -> bool {
    pattern(text).is_whole(name, &Looks::of(LOOKS)).unwrap()
}

#[test]
fn plain_text_is_found_where_it_first_is() {
    assert_eq!(after("^3ds", "3ds/Sample/Sample.3dsx"), Some("/Sample/Sample.3dsx"));
    assert_eq!(after("^3ds", "a/3ds/Sample.3dsx"), None);
    assert_eq!(after("a", "banana"), Some("nana"));
    assert_eq!(after("sample.cia", "out/sample.cia"), Some(""));
    assert_eq!(after("^Sample", "sample"), None);
    assert_eq!(after("^sample/", "sample"), None);
}

#[test]
fn an_empty_pattern_is_found_before_every_name() {
    assert_eq!(after("", "3ds/a.3dsx"), Some("3ds/a.3dsx"));
    assert_eq!((after("", ""), after("^", "a")), (Some(""), Some("a")));
    assert!(is_whole("", "") && !is_whole("", "a"));
}

#[test]
fn a_dot_takes_any_letter_but_a_line_break() {
    assert_eq!(after("^a.c", "abc/d"), Some("/d"));
    assert_eq!(after("^a.c", "a漢c"), Some(""));
    assert_eq!((after("^a.c", "ac"), after("^a.c", "a\nc")), (None, None));
}

#[test]
fn an_escaped_letter_is_itself() {
    assert!(is_whole(r"sample\.zip", "sample.zip") && !is_whole(r"sample\.zip", "sample-zip"));
    assert!(is_whole(r"a\\b\+\(1\)\[\]\$\^\-", r"a\b+(1)[]$^-"));
}

#[test]
fn repeats_take_as_much_as_they_can_and_give_back() {
    assert_eq!(after("^a.*b", "aXbYb/c"), Some("/c"));
    assert_eq!(after("^ab*", "abbbc"), Some("c"));
    assert_eq!(after("^ab*c", "ac"), Some(""));
    assert_eq!((after("^ab+c", "ac"), after("^ab+c", "abbc")), (None, Some("")));
    assert_eq!((after("^ab?c", "ac"), after("^ab?c", "abc"), after("^ab?c", "abbc")), (Some(""), Some(""), None));
    assert!(is_whole("sample-.*-3ds.zip", "sample-1.0-3ds-3ds.zip"));
    assert!(is_whole(".*漢.*", "a漢漢b") && !is_whole(".*漢", "a漢漢b"));
    assert!(is_whole("a+a+a", "aaa") && !is_whole("a+a+a", "aa"));
}

#[test]
fn the_end_mark_holds_to_the_end() {
    assert_eq!((after("a$", "aba"), after("a$", "ab"), after("^$", "")), (Some(""), None, Some("")));
    assert_eq!(after("^a.*$", "abc"), Some(""));
}

#[test]
fn a_set_takes_its_letters_or_all_others() {
    assert_eq!(after("^sample-[^/]+/a", "sample-main/a.cia"), Some(".cia"));
    assert_eq!(after("^sample-[^/]+/a", "sample-main/b/a.cia"), None);
    assert!(is_whole("[a-c]+", "abcab") && !is_whole("[a-c]+", "abd"));
    assert!(is_whole(r"v[\d.]*", "v1.20.3") && !is_whole(r"v[\d.]*", "v1b"));
    assert!(is_whole("[a-]", "-") && is_whole("[-a]", "-") && is_whole(r"[\]\\]+", r"]\"));
    assert!(is_whole("[^a-z]", "漢") && !is_whole("[^a-z]", "k"));
}

#[test]
fn class_escapes_take_digits_words_and_spaces() {
    assert!(is_whole(r"sample\d+\.zip", "sample20.zip") && !is_whole(r"sample\d+\.zip", "sample.zip"));
    assert!(is_whole(r"\w+", "Sample_1") && !is_whole(r"\w+", "a-b"));
    assert!(is_whole(r"a\sb", "a b") && !is_whole(r"a\sb", "a_b"));
}

#[test]
fn what_it_cannot_match_is_not_taken() {
    let refused = [
        "(a)",
        "a|b",
        "a{2}",
        "a}",
        "a]",
        "a*?",
        "a+?",
        "a??",
        "a**",
        "*a",
        "+",
        "?",
        "a^b",
        "a$b",
        "$a",
        "^*",
        "[]",
        "[^]",
        "[a",
        "[z-a]",
        "[[:alpha:]]",
        "[[a]",
        r"[a-\d]",
        "\\",
        r"\b",
        r"\D",
        r"\1",
        r"\n",
        r"[\D]",
        r"[\",
        "a$*",
    ];
    for text in refused {
        assert_eq!(Pattern::parse(text), None, "{text:?}");
    }
    assert!(Pattern::parse(&"a".repeat(MOST_PATTERN_BYTES)).is_some());
    assert!(Pattern::parse(&"a".repeat(MOST_PATTERN_BYTES + 1)).is_none());
}

#[test]
fn a_pattern_that_never_ends_is_given_up() {
    let hostile = pattern("^.*.*.*.*.*.*x");
    let failed = hostile.after(&"a".repeat(200), &Looks::of(LOOKS)).unwrap_err();
    assert_eq!(Failure::of_io(&failed), Failure::ScriptPattern);
    assert_eq!(
        Failure::of_io(&pattern(".*.*.*.*b").is_whole(&"a".repeat(240), &Looks::of(LOOKS)).unwrap_err()),
        Failure::ScriptPattern
    );
    // A long name that nearly matches is no trouble.
    let usual = pattern("sample-.*-3ds.*/3dsx/sample.3dsx");
    assert_eq!(usual.after(&"sample-3ds".repeat(12), &Looks::of(LOOKS)).unwrap(), None);
}

#[test]
fn the_names_of_a_run_share_one_bound() {
    let (slow, name, looks) = (pattern("a*a*a*a*b"), "a".repeat(19), Looks::of(1_000_000));
    let matched = (0..1000).take_while(|_| slow.after(&name, &looks).is_ok()).count();
    assert!((10..200).contains(&matched), "{matched}");
    let failed = slow.after(&name, &looks).unwrap_err();
    assert_eq!(Failure::of_io(&failed), Failure::ScriptLooks);
    // What real scripts ask stays far below it.
    let (usual, looks) = (pattern("^3ds"), Looks::of(LOOKS));
    assert!((0..20_000).all(|_| usual.after("3ds/Sample/romfs/file.bin", &looks).is_ok()));
    assert!(looks.0.get() > LOOKS / 10 * 9);
}
