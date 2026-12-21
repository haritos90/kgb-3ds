use server::lock::LockExt;
use server::ncch;
use ui::model::{Attribute, Bottom, Tab, Tone, Touch};

use super::*;
use crate::language;
use crate::nav::tests::on;
use crate::nav::titles::launch::tests::installed;
use crate::tests::Bench;

/// A title the games table does not list.
const APP: u64 = 0x0004_0000_0FFF_FF00;
const DSIWARE: u64 = 0x0004_8004_4B32_3245;

/// A header from its magic, its crypto flags `flags`.
fn head(flags: u8) -> Vec<u8> {
    let mut head = vec![0u8; ncch::FLAGS_BYTES];
    head[..4].copy_from_slice(b"NCCH");
    head[ncch::FLAGS_BYTES - 1] = flags;
    head
}

fn shown(bench: &mut Bench) -> CellValue {
    let (_, bottom) = bench.screens();
    let Bottom::TitlePanel(panel) = bottom.body else { panic!("not the title card") };
    let card = panel.item.expect("a card");
    card.cells.into_iter().find(|cell| cell.attribute == Attribute::Encryption).expect("an encryption cell").value
}

/// `id`'s cell before and after its header is read.
fn cells(test: &str, id: u64, header: Option<Vec<u8>>) -> (CellValue, CellValue) {
    let mut bench = on(test, Tab::Home);
    bench.fake.ncch_heads.locked().extend(header.map(|header| (id, header)));
    installed(&bench, &[id]);
    bench.tap(Touch::Tab(Tab::Titles));
    (shown(&mut bench), shown(&mut bench))
}

fn words(label: Label) -> CellValue {
    CellValue::Text(language::string(label), Tone::Plain)
}

#[test]
fn a_titles_card_shows_its_encryption_once_read() {
    let pending = plain(PENDING);
    assert_eq!(cells("encryption-seed", APP, Some(head(0x20))), (pending.clone(), words(Label::EncryptionSeed)));
    assert_eq!(cells("encryption-plain", APP, Some(head(0x05))).1, words(Label::EncryptionDecrypted));
    assert_eq!(cells("encryption-crypt", APP, Some(head(0x00))).1, words(Label::EncryptionEncrypted));
    assert_eq!(cells("encryption-unread", APP, None), (pending, dash()));
}

#[test]
fn dsiware_has_no_ncch_and_shows_the_dash_unasked() {
    assert_eq!(cells("encryption-dsiware", DSIWARE, Some(head(0x20))), (dash(), dash()));
}
