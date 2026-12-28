//! Tests for unified platform ranks tables across both upstream schemas.

use sha2::{Digest, Sha256};

use super::super::ExtrasError;
use super::super::ranks::{MAX_RANKS_PACKED_BYTES, MAX_RANKS_RAW_BYTES, RankEntry, RanksFormat, RanksTable};
use super::index::pack_gzip;

#[test]
fn retro_games_info_ranks_parse_verify_and_lookup() {
    let raw = concat!(
        "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n",
        "07595773\t1042\t\t12\t100\t\t\n",
        "88dab27f\t508\t48210\t74\t620\t2.35\t19400\n",
        "SLUS-00067\t9910\t1200\t35\t310\t1.05\t0\n",
    );
    let gz = pack_gzip(raw.as_bytes());
    let sha: [u8; 32] = Sha256::digest(raw.as_bytes()).into();
    let table = RanksTable::parse_gz(&gz, Some(&sha)).unwrap();

    assert_eq!(table.format(), RanksFormat::RetroGamesInfo);
    assert_eq!(table.len(), 3);
    assert!(table.ram_bytes() < 512);

    assert_eq!(
        table.lookup("88dab27f"),
        Some(RankEntry {
            game_key: "88dab27f".into(),
            pop_rank: None,
            critic_score: None,
            ra_game_id: Some(508),
            ra_players: Some(48_210),
            ra_hardcore_players: Some(19_400),
            ra_achievements: 74,
            ra_points: 620,
            ra_ratio_x100: Some(235),
            badges_mask: 0,
        })
    );
    assert_eq!(
        table.lookup("07595773"),
        Some(RankEntry {
            game_key: "07595773".into(),
            pop_rank: None,
            critic_score: None,
            ra_game_id: Some(1042),
            ra_players: None,
            ra_hardcore_players: None,
            ra_achievements: 12,
            ra_points: 100,
            ra_ratio_x100: None,
            badges_mask: 0,
        })
    );
    assert_eq!(table.lookup("SLUS-00067").unwrap().ra_hardcore_players, Some(0));
    assert_eq!(table.lookup("missing"), None);
}

#[test]
fn store_extras_ranks_parse_verify_and_lookup() {
    let raw = concat!(
        "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\n",
        "0004000000010000\t1\t94\t15200\t45\t400\t185\t5\n",
        "0004000000020000\t\t\t0\t0\t0\t\t0x12\n",
    );
    let gz = pack_gzip(raw.as_bytes());
    let sha: [u8; 32] = Sha256::digest(raw.as_bytes()).into();
    let table = RanksTable::parse_gz(&gz, Some(&sha)).unwrap();

    assert_eq!(table.format(), RanksFormat::StoreExtras);
    assert_eq!(table.len(), 2);

    let first = table.lookup("0004000000010000").unwrap();
    assert_eq!(
        first,
        RankEntry {
            game_key: "0004000000010000".into(),
            pop_rank: Some(1),
            critic_score: Some(94),
            ra_game_id: None,
            ra_players: Some(15_200),
            ra_hardcore_players: None,
            ra_achievements: 45,
            ra_points: 400,
            ra_ratio_x100: Some(185),
            badges_mask: 5,
        }
    );
    assert!(first.has_badge(0x01));
    assert!(!first.has_badge(0x02));
    assert!(first.has_badge(0x04));

    let second = table.lookup("0004000000020000").unwrap();
    assert_eq!(second.pop_rank, None);
    assert_eq!(second.critic_score, None);
    assert_eq!(second.ra_players, Some(0));
    assert_eq!(second.ra_ratio_x100, None);
    assert_eq!(second.badges_mask, 0x12);
}

#[test]
fn ranks_rejects_bad_headers_unsorted_rows_hash_mismatch_and_bombs() {
    let cases = [
        ("bad\theader\n", ExtrasError::BadHeader),
        (
            "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n\
             b\t1\t10\t5\t50\t1.00\t5\n\
             a\t2\t10\t5\t50\t1.00\t5\n",
            ExtrasError::UnsortedKeys,
        ),
        (
            "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n\
             a\t1\t10\t5\t50\t1.00\t5\n\
             a\t2\t10\t5\t50\t1.00\t5\n",
            ExtrasError::DuplicateKey,
        ),
        (
            "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n\
             a\t0\t10\t5\t50\t1.00\t5\n",
            ExtrasError::OutOfBounds,
        ),
        (
            "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n\
             a\t1\t10\t5\t50\t1.234\t5\n",
            ExtrasError::MalformedRow,
        ),
        (
            "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n\
             a\t1\t10\t5\t50\t2.\t5\n",
            ExtrasError::MalformedRow,
        ),
        (
            "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\n\
             a\t0\t90\t1\t1\t10\t100\t0\n",
            ExtrasError::OutOfBounds,
        ),
    ];
    for (raw, want) in cases {
        assert_eq!(RanksTable::parse_tsv(raw), Err(want), "{raw:?}");
    }

    let valid_gz = pack_gzip(
        b"game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\n",
    );
    assert_eq!(RanksTable::parse_gz(&valid_gz, Some(&[0xAB; 32])), Err(ExtrasError::HashMismatch));

    let bomb = pack_gzip(&vec![b'0'; MAX_RANKS_RAW_BYTES + 1024]);
    assert!(bomb.len() <= MAX_RANKS_PACKED_BYTES);
    assert_eq!(RanksTable::parse_gz(&bomb, None), Err(ExtrasError::TooLarge));
}
