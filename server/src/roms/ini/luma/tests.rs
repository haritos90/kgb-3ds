use super::*;

/// The longest line Luma3DS reads, line break included.
const LONGEST: usize = 199;

/// What `section` holds in `text`: name, value, text there.
fn found<'a>(text: &'a str, section: &str) -> Vec<(&'a str, &'a str, &'a str)> {
    let list = settings(text, section).unwrap().unwrap_or_default();
    list.iter().map(|one| (one.name, one.value, &text[one.at..one.at + one.value.len()])).collect()
}

#[test]
fn a_value_is_found_where_luma_finds_it_and_its_place_holds_it() {
    let texts = [
        "[boot]\nkey = 1\n",
        "[boot]\r\n\tkey\t:\t1\t; note\r\n",
        "\u{feff}# note\n[boot] ; heading\nkey: 1 ;x",
        "[boot]\nkey=1;x\n",
        "[boot]\n   key   =   1   \n",
        "  [boot]  \n\n;key = 0\n#key = 0\nkey = 1",
    ];
    for text in texts {
        let all = found(text, "boot");
        assert_eq!(all.len(), 1, "{text:?}");
        assert_eq!(all[0].0, "key", "{text:?}");
        assert_eq!(all[0].2, all[0].1, "{text:?}: the place holds the value");
    }
    assert_eq!(found("[boot]\nkey = 1\n", "boot")[0].1, "1");
    assert_eq!(found("[boot]\nkey = 1 ; two\n", "boot")[0].1, "1");
    // With no blank before it, a semicolon is the value.
    assert_eq!(found("[boot]\nkey = 1;two\n", "boot")[0].1, "1;two");
    assert_eq!(found("[boot]\n\x0bkey\x0b=\x0b1\x0b; vt\n", "boot"), [("key", "1", "1")]);
    assert_eq!(found("[boot]\n\x0ckey\x0c=\x0c1\x0c; ff\n", "boot"), [("key", "1", "1")]);
}

#[test]
fn a_byte_order_mark_is_skipped_only_on_the_first_line() {
    assert_eq!(found("[boot]\n\u{feff}key = 1\n", "boot"), [("\u{feff}key", "1", "1")]);
    assert_eq!(settings("\n\u{feff}[boot]\nkey = 1\n", "boot"), Err(Unreadable));
}

#[test]
fn only_the_named_sections_settings_are_listed_and_all_of_them() {
    let text = "[meta]\nkey = 0\n[boot]\na = 1\n[other]\nkey = 0\n[boot]\nb = 2\nc : 3\n";
    let names: Vec<&str> = found(text, "boot").iter().map(|setting| setting.0).collect();
    assert_eq!(names, ["a", "b", "c"]);
    assert_eq!(settings(text, "missing"), Ok(None));
    assert_eq!(settings("[boot]\n; nothing\n", "boot"), Ok(Some(Vec::new())));
    assert_eq!(settings("key = 1\n", "boot"), Ok(None));
}

#[test]
fn a_section_name_is_matched_whole_and_by_case() {
    assert_eq!(settings("[Boot]\nkey = 1\n", "boot"), Ok(None));
    assert_eq!(settings("[ boot ]\nkey = 1\n", "boot"), Ok(None));
    assert_eq!(settings("[boot]x\nkey = 1\n", "boot").unwrap().map(|list| list.len()), Some(1));
}

#[test]
fn lines_luma_stops_at_or_reads_another_way_are_refused() {
    let long = format!("[boot]\nkey = {}\n", "x".repeat(LONGEST));
    let cases = [
        ("no separator", "[boot]\nkey\n".to_string()),
        ("a comment before the separator", "[boot]\nkey ; = 1\n".to_string()),
        ("a section without its bracket", "[boot\nkey = 1\n".to_string()),
        ("a comment before the bracket", "[boot ; ]\nkey = 1\n".to_string()),
        ("an indented line after a name", "[boot]\nother = 1\n  key = 1\n".to_string()),
        ("an indented section after a name", "[boot]\nother = 1\n  [x]\n".to_string()),
        ("a lone return", "[boot]\rkey = 1\n".to_string()),
        ("a return before a break", "[boot]\n\rkey = 1\n".to_string()),
        ("a line too long for Luma3DS", long),
    ];
    for (name, text) in cases {
        assert_eq!(settings(&text, "boot"), Err(Unreadable), "{name}");
    }
}

#[test]
fn an_indented_line_is_fine_where_no_name_goes_before_it() {
    let after_section = settings("[boot]\n  key = 1\n", "boot").unwrap().unwrap();
    assert_eq!((after_section[0].name, after_section[0].value), ("key", "1"));
    let after_comment = "[boot]\n; a\n\t# b\n\n  key = 1\n";
    assert_eq!(found(after_comment, "boot").len(), 1);
    // A new section ends the name's reach.
    assert_eq!(found("[boot]\nother = 1\n[boot]\n  key = 1\n", "boot").len(), 2);
}

/// A line of `total` bytes before `ending`.
fn sized_line(total: usize, ending: &str) -> String {
    let line = format!("key = {}", "x".repeat(total - "key = ".len()));
    assert_eq!(line.len(), total);
    format!("[boot]\n{line}{ending}")
}

#[test]
fn the_longest_line_luma_reads_is_read_and_one_more_byte_is_refused() {
    for (bytes, ending) in [(197, "\r\n"), (198, "\n"), (199, "")] {
        let accepted = sized_line(bytes, ending);
        assert_eq!(found(&accepted, "boot").len(), 1, "{bytes} with {ending:?}");
        let refused = sized_line(bytes + 1, ending);
        assert_eq!(settings(&refused, "boot"), Err(Unreadable), "{} with {ending:?}", bytes + 1);
    }
}

#[test]
fn a_value_between_the_separator_and_a_comment_is_trimmed_and_may_be_empty() {
    let text = "[boot]\na =\nb = ;x\nc =  \n";
    let values: Vec<&str> = found(text, "boot").iter().map(|setting| setting.1).collect();
    assert_eq!(values, ["", "", ""]);
}
