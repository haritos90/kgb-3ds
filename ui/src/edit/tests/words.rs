use crate::edit::{WORDS_SHOWN, words};

const INI: &str = "; Pixel Quest settings
[display]
scale = 2
filter = sharp
show_fps = true
frame_skip = 0
fast_forward = false
vsync = false

[audio]
volume = 80
mute_in_menus = false
";

const CONF: &str = "# Network
dhcp=yes
ipv6=no
mtu=1500
hostname=pocket
dns=192.168.1.1
proxy=no
";

const JSON: &str = r#"{
  "theme": "dark",
  "fullscreen": true,
  "volume": 80,
  "filters": ["crt", "smooth"],
  "language": "en",
  "fastBoot": false,
  "frameLimit": false
}
"#;

const CFG: &str = "// Player one
bind a \"jump\"
bind b \"fire\"
fullscreen 1
vsync 1
// borderless 0
sensitivity 5
";

/// The strip with the caret after `marker` in `text`.
fn strip(text: &str, marker: &str) -> Vec<String> {
    words(text, text.find(marker).unwrap() + marker.len())
}

#[test]
fn a_value_s_opposite_comes_first_in_its_case() {
    assert_eq!(strip(INI, "show_fps = tr")[0], "false");
    assert_eq!(strip(CONF, "dhcp=y")[0], "no");
    assert_eq!(strip(JSON, "\"fullscreen\": true")[0], "false");
    assert_eq!(strip(CFG, "fullscreen 1")[0], "0");
    assert_eq!(strip("Debug = True\n", "Tr")[0], "False");
    assert_eq!(strip("LOG = OFF\n", "OF")[0], "ON");
    assert_eq!(strip("mode = disabled\n", "dis")[0], "enabled");
}

#[test]
fn words_begun_come_next_the_commonest_first() {
    let text = "first = Moonlit Keep\nsecond = Moon\nthird = Moon\nkind = mono\nlast = Mo";
    assert_eq!(strip(text, "last = Mo"), ["Moon", "Moonlit", "mono"]);
    assert_eq!(strip(INI, "vsync = fa"), ["true", "fast_forward", "2", "sharp"]);
    assert_eq!(strip(JSON, "\"frameLimit\": fa")[..2], ["true", "fastBoot"]);
}

#[test]
fn with_nothing_typed_the_file_s_commonest_values_follow() {
    let text = format!("{INI}new_key = ");
    assert_eq!(strip(&text, "new_key = "), ["false", "2", "sharp", "true"]);
    let text = format!("{CONF}new=");
    assert_eq!(strip(&text, "new="), ["no", "yes", "1500", "pocket"]);
    let text = format!("{CFG}volume ");
    assert_eq!(strip(&text, "volume "), ["1", "5"]);
}

#[test]
fn the_strip_holds_whole_words_once_never_the_one_at_the_caret() {
    for (text, marker) in [(INI, "vsync = f"), (CONF, "ipv6=n"), (JSON, "\"fastBoot\": f"), (CFG, "vsync 1")] {
        let offered = strip(text, marker);
        assert!(offered.len() <= WORDS_SHOWN && !offered.is_empty(), "{marker}: {offered:?}");
        let here = words::around(text, text.find(marker).unwrap() + marker.len());
        assert!(!offered.contains(&text[here.0..here.1].to_string()), "{marker}: {offered:?}");
        let unique: std::collections::BTreeSet<&String> = offered.iter().collect();
        assert_eq!(unique.len(), offered.len(), "{offered:?}");
        let mut whole = text.split(|character: char| !character.is_alphanumeric() && character != '_');
        assert!(offered.iter().all(|word| whole.clone().any(|found| found == word)), "{offered:?}");
        assert!(whole.next().is_some());
    }
}

#[test]
fn words_too_long_for_the_strip_stay_out() {
    let text = "path = a_very_long_identifier_that_cannot_fit\nother = a\nx = a";
    assert!(strip(text, "x = a").is_empty());
    assert_eq!(strip("k = v\nkey = w", "key = "), ["v"]);
}

#[test]
fn large_unique_word_document_ranks_deterministically_and_quickly() {
    // Near the 64 KiB cap with thousands of words.
    let mut text = String::with_capacity(64 << 10);
    for i in 0..3500usize {
        use std::fmt::Write;
        let _ = writeln!(text, "k{i:04} = item_{i:04}");
    }
    // Repeat specific winners to check frequency and first-seen ties.
    for _ in 0..4 {
        text.push_str("a = item_beta\n");
    }
    for _ in 0..3 {
        text.push_str("b = item_gamma\n");
        text.push_str("c = item_alpha\n");
    }
    text.push_str("d = item_delta\ne = item_delta\n");
    text.push_str("tail = item_");
    assert!(text.len() > 55_000 && text.len() <= (64 << 10));

    let expected = ["item_beta", "item_gamma", "item_alpha", "item_delta"];
    for _ in 0..20 {
        assert_eq!(words(&text, text.len()), expected);
    }
    // Empty-prefix value ranking also keeps first-seen order on ties.
    let mut values_doc = text;
    values_doc.push_str("\nnext = ");
    assert_eq!(words(&values_doc, values_doc.len()), expected);
}
