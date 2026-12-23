use super::*;

#[test]
fn markup_reads_as_plain_lines() {
    let notes = "## What's new?\n\n- **Fast** scrolling, _at last_\n  * Nested `*.sav` item\n1. Step\n---\n\
        > [!WARNING]\n> Back up first\n```ini\nkey_name = 1\n```\nA<br/>B &amp; C\n";
    let lines = [
        "What's new?",
        "• Fast scrolling, at last",
        "• Nested *.sav item",
        "1. Step",
        "Back up first",
        "key_name = 1",
        "A B & C",
    ];
    assert_eq!(plain(notes), lines);
}

#[test]
fn links_keep_their_names_and_pictures_go() {
    let told = [
        ("See [the guide](https://example.com/a_(b)) now", "See the guide) now"),
        ("### [Channel][2]", "Channel"),
        ("[**Bold** link][0].", "Bold link."),
        ("Menu ![menu](https://example.com/a.png) here", "Menu  here"),
        ("[![shot](https://example.com/a.png)](https://example.com)Text", "Text"),
        ("<img width=\"1\" src=\"https://example.com/a.png\" />Text", "Text"),
        ("<https://example.com>", "https://example.com"),
        ("Not [a link] (here)", "Not [a link] (here)"),
    ];
    for (raw, shown) in told {
        assert_eq!(plain(raw), [shown], "{raw}");
    }
    assert!(plain("[0]: https://example.com\n<!-- one\ntwo -->\n<p align=\"center\">\n</p>").is_empty());
}

#[test]
fn names_paths_and_sums_keep_their_signs() {
    for text in ["/_nds/a_b/c_d.nds", "_nds/TWiLightMenu", "2*3 * 4", "Language/<Language.txt>", "a < b > c", "C# 1"] {
        assert_eq!(plain(text), [text]);
    }
    assert_eq!(plain(r"Not \*here\*"), ["Not *here*"]);
    assert_eq!(plain("snake_case and *one*, `_two_`"), ["snake_case and one, _two_"]);
}

#[test]
fn what_github_adds_is_left_out() {
    let notes = "* Fix a leak by @sample in https://example.com/pull/7\n* Made by @sample\n## New Contributors\n\
        * @sample made their first contribution in https://example.com/pull/7\n\
        **Full Changelog**: https://example.com/compare/a...b";
    assert_eq!(plain(notes), ["• Fix a leak", "• Made by @sample"]);
}

#[test]
fn tables_read_row_by_row() {
    assert_eq!(plain("| File | Use |\n|---|:-:|\n| a.cia | HOME Menu |"), ["File · Use", "a.cia · HOME Menu"]);
}

#[test]
fn long_notes_end_with_a_sign() {
    let lines = plain(&"word ".repeat(2 * MOST_BYTES));
    assert_eq!((lines.len(), lines[1].as_str()), (2, MORE));
    assert!(lines[0].len() <= MOST_BYTES);
    let many = plain(&"- line\n".repeat(MOST_BYTES));
    assert_eq!(many.last().map(String::as_str), Some(MORE));
    assert!(many.iter().map(String::len).sum::<usize>() <= MOST_BYTES + MORE.len());
    assert!(plain("").is_empty());
}

#[test]
fn unfinished_markup_never_stops_the_reading() {
    for text in
        ["[", "![", "[a](", "<", "<a", "`", "``a`", "*", "**", "_", "\\", "&", "[[a]", "|", "a <!-- b", "é*", "日_本_"]
    {
        plain(text);
    }
}

#[test]
fn links_within_links_read_as_their_innermost_words() {
    assert_eq!(plain("[a [b *c*](u) d](v) *e [f](w)*!"), ["a b c d e f!"]);
    let deep = 1000;
    let nested = format!("{}core{} end", "[".repeat(deep), "](u)".repeat(deep));
    assert_eq!(plain(&nested), ["core end"]);
    // Nothing closes: read once, and cut.
    let open = plain(&"[".repeat(1 << 20));
    assert_eq!((open.len(), open[1].as_str()), (2, MORE));
}
