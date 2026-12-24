//! The index is a cache the folders can rebuild.

use super::bench::{Bench, bench, first_save};
use super::faulty::Op;
use crate::card::{self, dirs};
use crate::platform::Fs;
use crate::saves::{Hash, Index, Options, Origin, Row, backups};
use crate::storage::saves::tests::GAME;

const KEY: &str = "3ds/0004000000126300";

fn hash(digit: &str) -> Hash {
    Hash::parse(&format!("sha256:{}", digit.repeat(64))).unwrap()
}

fn file(bench: &Bench) -> std::path::PathBuf {
    bench.on_disk(&format!("{}/index.tsv", dirs::SAVES))
}

fn auto(digit: &str) -> Options<'static> {
    Options { origin: Origin::Auto, fingerprint: Some(hash(digit)), ..Options::manual() }
}

/// What the folders say of the bench's game.
fn from_folders(bench: &Bench) -> Index {
    Index::rebuilt(&bench.sd, &[])
}

#[test]
fn an_index_reads_back_what_it_wrote() {
    let bench = bench("index-round");
    let made = bench.back_up_as(&auto("a")).unwrap().into_backup();
    let mut index = Index::default();
    index.set_chosen(&bench.game, true);
    index.record(&bench.game, made.info.as_ref().unwrap());
    index.store(&bench.sd).unwrap();
    assert_eq!(Index::load(&bench.sd), index);
    let text = std::fs::read_to_string(file(&bench)).unwrap();
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("key\tchosen\tfingerprint\tcontent\tseq"));
    let row = lines.next().unwrap();
    assert!(row.starts_with(&format!("{KEY}\t1\t{}\tsha256:", hash("a"))), "{row}");
    assert!(row.ends_with("\t1") && lines.next().is_none());
}

#[test]
fn a_missing_index_is_rebuilt_from_the_folders() {
    let bench = bench("index-missing");
    bench.back_up_as(&auto("a")).unwrap();
    bench.play();
    let newest = bench.back_up_as(&auto("b")).unwrap().into_backup();
    let index = Index::load(&bench.sd);
    let info = newest.info.unwrap();
    assert_eq!(
        index.rows(),
        [Row { key: KEY.into(), is_chosen: false, fingerprint: Some(hash("b")), content: Some(info.content), seq: 2 }]
    );
    assert!(!file(&bench).exists());
}

#[test]
fn a_manual_newest_version_has_no_fingerprint_in_the_rebuilt_row() {
    let bench = bench("index-manual");
    bench.back_up_as(&auto("a")).unwrap();
    bench.play();
    bench.back_up().unwrap();
    let rows = from_folders(&bench).rows().to_vec();
    assert_eq!((rows.len(), rows[0].seq, rows[0].fingerprint.clone()), (1, 2, None));
}

#[test]
fn a_damaged_index_is_rebuilt_and_a_readable_choice_survives() {
    let bench = bench("index-damaged");
    bench.back_up_as(&auto("a")).unwrap();
    let folders = from_folders(&bench);
    let good = format!("{KEY}\t1\t\t\t0");
    let other = "3ds/0004000000055D00";
    let cases = [
        (String::new(), false),
        ("nonsense".to_string(), false),
        (format!("key\tchosen\tfingerprint\tcontent\n{good}\n"), true),
        (format!("key\tchosen\tfingerprint\tcontent\tseq\n{good}\n{other}\t1\n"), true),
        (format!("key\tchosen\tfingerprint\tcontent\tseq\n{good}\t9\n"), true),
        (format!("key\tchosen\tfingerprint\tcontent\tseq\n{KEY}\t2\t\t\t0\n"), false),
        (format!("key\tchosen\tfingerprint\tcontent\tseq\n{KEY}\t1\tsha256:zz\t\t0\n"), true),
        (format!("key\tchosen\tfingerprint\tcontent\tseq\n{KEY}\t1\t\t\tmany\n"), true),
        (format!("key\tchosen\tfingerprint\tcontent\tseq\n{good}\n{good}\n"), true),
        (
            format!(
                "key\tchosen\tfingerprint\tcontent\tseq\n{other}\t1\t\t\t0\nunknown/1\t1\t\t\t0\n{KEY}\t0\t\t\t0\n"
            ),
            true,
        ),
    ];
    for (text, keeps_choice) in cases {
        std::fs::create_dir_all(file(&bench).parent().unwrap()).unwrap();
        std::fs::write(file(&bench), &text).unwrap();
        let loaded = Index::load(&bench.sd);
        let row = loaded.rows().iter().find(|row| row.key == KEY).unwrap();
        assert_eq!(row.content, folders.rows()[0].content, "{text:?}");
        assert_eq!((row.seq, row.fingerprint.clone()), (1, Some(hash("a"))), "{text:?}");
        let chosen = loaded.rows().iter().any(|row| row.is_chosen);
        assert_eq!(chosen, keeps_choice, "{text:?}");
    }
}

#[test]
fn a_file_that_is_not_text_is_rebuilt_too() {
    let bench = bench("index-binary");
    bench.back_up_as(&auto("a")).unwrap();
    std::fs::write(file(&bench), [0xff, 0xfe, 0x00, 0x01]).unwrap();
    assert_eq!(Index::load(&bench.sd).rows().len(), 1);
}

#[test]
fn a_chosen_game_with_no_backup_keeps_its_row() {
    let bench = bench("index-chosen");
    let text = format!("key\tchosen\tfingerprint\tcontent\tseq\n{KEY}\t1\t\t\t0\nbroken");
    std::fs::create_dir_all(file(&bench).parent().unwrap()).unwrap();
    std::fs::write(file(&bench), text).unwrap();
    let loaded = Index::load(&bench.sd);
    assert_eq!(loaded.rows(), [Row { key: KEY.into(), is_chosen: true, fingerprint: None, content: None, seq: 0 }]);
    assert!(loaded.is_chosen(&bench.game));
}

#[test]
fn recording_a_version_keeps_the_choice_and_rows_stay_sorted() {
    let bench = bench("index-record");
    let other =
        crate::storage::saves::games(&[crate::storage::saves::tests::game(0x0004_0000_0005_5D00, "Harbor Quest")])
            .remove(0);
    let mut index = Index::default();
    index.set_chosen(&bench.game, true);
    index.set_chosen(&other, true);
    let made = bench.back_up_as(&auto("a")).unwrap().into_backup();
    index.record(&bench.game, made.info.as_ref().unwrap());
    index.record_fingerprint(&bench.game, hash("c"));
    let keys: Vec<&str> = index.rows().iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["3ds/0004000000055D00", KEY]);
    let row = index.row(&bench.game).unwrap();
    assert!(row.is_chosen && row.fingerprint == Some(hash("c")) && row.seq == 1);
    index.set_chosen(&bench.game, false);
    assert!(!index.is_chosen(&bench.game) && index.is_chosen(&other));
}

#[test]
fn storing_leaves_no_part_and_a_failed_write_keeps_the_old_index() {
    let bench = bench("index-store");
    let mut index = Index::default();
    index.set_chosen(&bench.game, true);
    index.store(&bench.sd).unwrap();
    let before = std::fs::read(file(&bench)).unwrap();
    assert!(!bench.on_disk(&format!("{}/index.tsv.kgb-part", dirs::SAVES)).exists());
    index.set_chosen(&bench.game, false);
    let faulty = bench.faulty();
    faulty.fail(Op::Create, "index.tsv.kgb-part");
    assert!(index.store(&faulty).is_err());
    assert_eq!(std::fs::read(file(&bench)).unwrap(), before);
    assert!(Index::load(&bench.sd).is_chosen(&bench.game));
}

#[test]
fn rows_of_other_folders_are_not_invented() {
    let bench = bench("index-folders");
    bench.back_up_as(&auto("a")).unwrap();
    std::fs::create_dir_all(bench.on_disk(&format!("{}/3ds/not an id/20200101-000000", dirs::SAVES))).unwrap();
    std::fs::create_dir_all(bench.on_disk(&format!("{}/3ds/{GAME:016X} Empty/20200101-000000", dirs::SAVES))).unwrap();
    assert_eq!(Index::load(&bench.sd).rows().len(), 1);
}

#[test]
fn an_index_and_notes_a_stopped_save_set_aside_are_found() {
    let bench = bench("index-stopped");
    let made = bench.back_up_as(&auto("a")).unwrap().into_backup();
    let mut index = Index::default();
    index.set_chosen(&bench.game, true);
    index.store(&bench.sd).unwrap();
    let stop_save = |path: String| bench.sd.rename(&path, &card::aside_path(&path)).unwrap();
    stop_save(format!("{}/index.tsv", dirs::SAVES));
    assert!(Index::load(&bench.sd).is_chosen(&bench.game));
    stop_save(format!("{}/backup.ini", made.path));
    assert_eq!(backups(&bench.sd, &bench.game), std::slice::from_ref(&made));

    // A version without notes is restored unchecked.
    stop_save(format!("{}/backup.ini", made.path));
    bench.play();
    bench.restore(&made).unwrap();
    assert_eq!(bench.save(), first_save());
}
