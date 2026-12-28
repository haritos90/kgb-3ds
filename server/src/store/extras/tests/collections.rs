//! Tests for curated collections and custom HTTPS collection feeds.

use std::fmt::Write;

use sha2::{Digest, Sha256};

use super::super::ExtrasError;
use super::super::collections::{Collections, MAX_CUSTOM_COLLECTIONS, MAX_CUSTOM_RAW_BYTES, MAX_NOTE_LEN, SlotRank};
use super::index::pack_gzip;

#[test]
fn official_collections_gz_preserves_rank_order_and_queries_shelves() {
    let raw = concat!(
        "kgb-collections\t1\n",
        "C\t3ds-hidden-gems\t3ds\thidden_gems\tCobalt Gems\tCurator A\thttps://example.org/gems\t2\n",
        "C\t3ds-top-picks\t3ds\ttop\tTop Adventure Picks\tCurator B\thttps://example.org/top\t2\n",
        "C\tgba-hardest\tgba\thardest\tTough Handheld Runs\tCurator C\thttps://example.org/hard\t1\n",
        "M\t3ds-hidden-gems\tHM\t0004000000030000\tHonorable pick.\n",
        "M\t3ds-hidden-gems\t2\t0004000000020000\tSecond slot.\n",
        "M\t3ds-hidden-gems\t1\t0004000000010000\tFirst slot.\n",
        "M\t3ds-hidden-gems\tHM\t0004000000025000\tEarlier honorable pick.\n",
        "M\t3ds-top-picks\t1\t0004000000040000\tGreat pacing.\n",
        "M\t3ds-top-picks\t2\t0004000000050000\tStrong music.\n",
        "M\tgba-hardest\t1\t88dab27f\tStrict timing.\n",
    );
    let gz = pack_gzip(raw.as_bytes());
    let sha: [u8; 32] = Sha256::digest(raw.as_bytes()).into();
    let shelves = Collections::parse_gz(&gz, Some(&sha)).unwrap();

    assert_eq!(shelves.len(), 3);
    assert_eq!(shelves.total_entries(), 7);
    assert_eq!(shelves.platforms(), vec!["3ds", "gba"]);
    assert_eq!(shelves.categories_for("3ds"), vec!["hidden_gems", "top"]);
    assert_eq!(shelves.for_platform("3ds").len(), 2);
    assert_eq!(shelves.for_platform_and_category("3ds", "hidden_gems").len(), 1);

    let gems = shelves.by_id("3ds-hidden-gems").unwrap();
    let ordered: Vec<(SlotRank, &str)> = gems.entries.iter().map(|row| (row.rank, row.key.as_str())).collect();
    assert_eq!(
        ordered,
        vec![
            (SlotRank::Rank(1), "0004000000010000"),
            (SlotRank::Rank(2), "0004000000020000"),
            (SlotRank::HonorableMention, "0004000000025000"),
            (SlotRank::HonorableMention, "0004000000030000"),
        ]
    );

    let empty = Collections::parse_gz(&pack_gzip(b"kgb-collections\t1\n"), None).unwrap();
    assert!(empty.is_empty());
}

#[test]
fn custom_feed_accepts_plain_tsv_and_gzip_and_supports_interleaved_rows() {
    let raw = concat!(
        "kgb-collections\t1\n",
        "C\tcustom-essential\tsnes\tessential\tEssential Classics\tStudio East\thttps://example.org/snes\t2\n",
        "M\tcustom-essential\t1\tabcd1234\tCrisp platforming.\n",
        "M\tcustom-essential\t2\tef567890\tTimeless visuals.\n",
        "C\tcustom-underrated\tnds\tunderrated\tUnderrated Runs\tStudio West\thttps://example.org/nds\t0\n",
        "M\tcustom-underrated\tHM\tK9PE\tClever puzzle loop.\n",
    );
    let plain = Collections::parse_custom(raw.as_bytes()).unwrap();
    let packed = Collections::parse_custom(&pack_gzip(raw.as_bytes())).unwrap();
    assert_eq!(plain, packed);
    assert_eq!(plain.len(), 2);
    assert_eq!(plain.for_platform_and_category("snes", "essential").len(), 1);
    assert_eq!(plain.by_id("custom-underrated").unwrap().entries[0].rank, SlotRank::HonorableMention);
}

#[test]
fn collections_rejects_html_control_chars_insecure_urls_and_bounds() {
    let cases = [
        (
            "kgb-collections\t1\nC\tbad-http\t3ds\ttop\tTitle\tMaker\thttp://example.org/a\t1\nM\tbad-http\t1\t0004000000010000\tNote\n",
            ExtrasError::InvalidUrl,
        ),
        (
            "kgb-collections\t1\nC\tbad-cred\t3ds\ttop\tTitle\tMaker\thttps://user:pass@example.org/a\t1\nM\tbad-cred\t1\t0004000000010000\tNote\n",
            ExtrasError::InvalidUrl,
        ),
        (
            "kgb-collections\t1\nC\tbad-html\t3ds\ttop\t<b>Bold</b>\tMaker\thttps://example.org/a\t1\nM\tbad-html\t1\t0004000000010000\tNote\n",
            ExtrasError::InvalidText,
        ),
        (
            "kgb-collections\t1\nC\tbad-note\t3ds\ttop\tTitle\tMaker\thttps://example.org/a\t1\nM\tbad-note\t1\t0004000000010000\t<script>alert(1)</script>\n",
            ExtrasError::InvalidText,
        ),
        (
            "kgb-collections\t1\nC\tbad-ctrl\t3ds\ttop\tTitle\x07\tMaker\thttps://example.org/a\t1\nM\tbad-ctrl\t1\t0004000000010000\tNote\n",
            ExtrasError::InvalidText,
        ),
        (
            "kgb-collections\t1\nC\tbad-bidi\t3ds\ttop\tTitle\u{202E}\tMaker\thttps://example.org/a\t1\nM\tbad-bidi\t1\t0004000000010000\tNote\n",
            ExtrasError::InvalidText,
        ),
        ("kgb-collections\t1\nM\torphan\t1\t0004000000010000\tNote\n", ExtrasError::OutOfBounds),
        (
            "kgb-collections\t1\nC\tdup-key\t3ds\ttop\tTitle\tMaker\thttps://example.org/a\t2\nM\tdup-key\t1\t0004000000010000\tA\nM\tdup-key\t2\t0004000000010000\tB\n",
            ExtrasError::DuplicateKey,
        ),
        (
            "kgb-collections\t1\nC\tgap-rank\t3ds\ttop\tTitle\tMaker\thttps://example.org/a\t2\nM\tgap-rank\t1\t0004000000010000\tA\nM\tgap-rank\t3\t0004000000020000\tB\n",
            ExtrasError::OutOfBounds,
        ),
    ];
    for (raw, want) in cases {
        assert_eq!(Collections::parse_custom(raw.as_bytes()), Err(want), "{raw:?}");
    }

    let long_note = format!(
        "kgb-collections\t1\nC\tlong-note\t3ds\ttop\tTitle\tMaker\thttps://example.org/a\t1\nM\tlong-note\t1\t0004000000010000\t{}\n",
        "a".repeat(MAX_NOTE_LEN + 1)
    );
    assert_eq!(Collections::parse_custom(long_note.as_bytes()), Err(ExtrasError::LimitExceeded));

    // Exceeding custom collection cap fails cleanly.
    let mut too_many = String::from("kgb-collections\t1\n");
    for idx in 0..=MAX_CUSTOM_COLLECTIONS {
        writeln!(too_many, "C\tcol-{idx}\t3ds\ttop\tTitle {idx}\tMaker\thttps://example.org/{idx}\t0").unwrap();
    }
    assert_eq!(Collections::parse_custom(too_many.as_bytes()), Err(ExtrasError::LimitExceeded));

    let oversized = vec![b'A'; MAX_CUSTOM_RAW_BYTES + 1];
    assert_eq!(Collections::parse_custom(&oversized), Err(ExtrasError::TooLarge));
}

#[test]
fn custom_feed_rejects_url_smuggling_loopback_line_seps_blanks_and_bad_ranks() {
    let bad_urls = [
        "https://example.org/a#\u{202E}gpj.exe",
        "https://example.org/a\u{009B}31m",
        "https://example.org/a\u{2028}b",
        "https://example.org/a\u{200B}b",
        "https://example.org/a\"onclick=\"1",
        "https://example.org/a'x",
        "https://localhost/feed",
        "https://127.0.0.1/feed",
        "https://0.0.0.0/feed",
        "https://[::1]/feed",
        "https://box.local/feed",
        "https://192.168.1.20/feed",
    ];
    for url in bad_urls {
        let raw = format!(
            "kgb-collections\t1\nC\tbad-url\t3ds\ttop\tTitle\tMaker\t{url}\t1\nM\tbad-url\t1\t0004000000010000\tOk\n"
        );
        assert_eq!(Collections::parse_custom(raw.as_bytes()), Err(ExtrasError::InvalidUrl), "{url:?}");
    }

    let bad_texts = [
        ("Line1\u{2028}Line2", "Maker", "Ok"),
        ("Title", "Maker", "Para1\u{2029}Para2"),
        ("\u{2800}", "Maker", "Ok"),
        ("Title", "\u{3164}", "Ok"),
        ("Title", "Maker", "\u{009B}31m"),
        ("Title", "Maker", "\u{2066}iso"),
        ("Title", "Maker", "\u{2800}"),
    ];
    for (title, maker, note) in bad_texts {
        let raw = format!(
            "kgb-collections\t1\nC\tbad-txt\t3ds\ttop\t{title}\t{maker}\thttps://example.org/a\t1\nM\tbad-txt\t1\t0004000000010000\t{note}\n"
        );
        assert_eq!(Collections::parse_custom(raw.as_bytes()), Err(ExtrasError::InvalidText), "{title:?} {note:?}");
    }

    let bad_ranks = [
        "kgb-collections\t1\nC\tempty-col\t3ds\ttop\tEmpty\tMaker\thttps://example.org/a\t0\n",
        "kgb-collections\t1\nC\thuge-rank\t3ds\ttop\tHuge\tMaker\thttps://example.org/a\t0\nM\thuge-rank\t65535\t0004000000010000\tOk\n",
        "kgb-collections\t1\nC\tskip-rank\t3ds\ttop\tSkip\tMaker\thttps://example.org/a\t0\nM\tskip-rank\t42\t0004000000010000\tOk\n",
        "kgb-collections\t1\nC\tgap-zero\t3ds\ttop\tGap\tMaker\thttps://example.org/a\t0\nM\tgap-zero\t1\t0004000000010000\tA\nM\tgap-zero\t3\t0004000000020000\tB\n",
    ];
    for raw in bad_ranks {
        assert_eq!(Collections::parse_custom(raw.as_bytes()), Err(ExtrasError::OutOfBounds), "{raw:?}");
    }

    let auto_counted = concat!(
        "kgb-collections\t1\n",
        "C\tauto-ok\t3ds\ttop\tAuto List\tMaker\thttps://example.org/a\t0\n",
        "M\tauto-ok\t2\t0004000000020000\tSecond\n",
        "M\tauto-ok\t1\t0004000000010000\tFirst\n",
        "M\tauto-ok\tHM\t0004000000030000\t\n",
    );
    let parsed = Collections::parse_custom(auto_counted.as_bytes()).unwrap();
    assert_eq!(parsed.by_id("auto-ok").unwrap().entries.len(), 3);
}
