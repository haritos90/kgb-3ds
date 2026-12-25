//! The card's name and the description under it.

use std::io;

use server::platform::{Media, Named, Stage};
use server::titles::kept::Build;
use server::titles::listing::{Details, Found, TitleSource};
use ui::model::{Bottom, Tab, TitleDetail, Touch};

use super::*;
use crate::nav::tests::on;
use crate::nav::titles::launch::tests::{installed, pick};
use crate::platform::Platform;
use crate::tests::Bench;
use crate::whole::FsExt;

const APP: u64 = 0x0004_0000_0FFF_FF00;
const GAME: u64 = 0x0004_0000_0012_6300;
const NAME: &str = "Orbit Notes";
const LONG: &str = "A notebook for jotting ideas on the touch screen";
/// The pixels of a 24 pixel icon.
const ICON: usize = 24 * 24;

/// A title manager holding titles with their icon files' names.
struct Shop(Vec<(Build, Named)>);

impl TitleSource for Shop {
    fn builds(&self, media: Media) -> io::Result<Vec<Build>> {
        Ok(self.0.iter().map(|(build, _)| *build).filter(|build| build.media == media).collect())
    }

    fn build(&self, id: u64, media: Media) -> io::Result<Option<Build>> {
        Ok(self.0.iter().map(|(build, _)| *build).find(|build| build.id == id && build.media == media))
    }

    fn named(&self, build: &Build) -> io::Result<Named> {
        let found = self.0.iter().find(|(held, _)| held.id == build.id);
        found.map(|(_, named)| named.clone()).ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    /// The app carries makerom's product code.
    fn details(&self, build: &Build) -> Details {
        let product = if build.id == APP { "CTR-P-CTAP" } else { "" };
        Details { product: product.into(), items: None }
    }
}

fn named(name: &str, long: Option<&str>) -> Named {
    Named {
        name: name.into(),
        full_name: long.map(Into::into),
        publisher: "Lantern Works".into(),
        small: vec![0; ICON].into(),
        region: 0,
    }
}

/// `id`'s card, its icon file naming `name` and `long`.
fn card_of(test: &str, id: u64, (name, long): (&str, Option<&str>)) -> TitleDetail {
    let mut bench = on(test, Tab::Home);
    let build = Build { id, media: Media::Sd, version: 0, size: 1 << 20 };
    let shop = Shop(vec![(build, named(name, long))]);
    let listing = bench.fake.listing();
    listing.list(&shop, None).unwrap();
    while let Some(task) = listing.next() {
        let found = match task.stage {
            Stage::Named => Found::Named(shop.named(&task.build).ok()),
            _ => Found::Details { details: shop.details(&task.build), installed: None, starts: None },
        };
        listing.take(&task, found);
    }
    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens();
    selected_card(&mut bench)
}

fn selected_card(bench: &mut Bench) -> TitleDetail {
    let (_, bottom) = bench.screens();
    let Bottom::TitlePanel(panel) = bottom.body else { panic!("not the title card") };
    panel.item.expect("a card")
}

/// A `.3dsx` holding `name` and `long` in English.
fn program(name: &str, long: &str) -> Vec<u8> {
    const HEADER: usize = 0x2C;
    const ICON_AT: usize = 0x100;
    let mut bytes = vec![0u8; ICON_AT];
    bytes[..4].copy_from_slice(b"3DSX");
    bytes[4..6].copy_from_slice(&(HEADER as u16).to_le_bytes());
    bytes[0x20..0x24].copy_from_slice(&(ICON_AT as u32).to_le_bytes());
    bytes[0x24..0x28].copy_from_slice(&(server::smdh::SIZE as u32).to_le_bytes());
    let mut icon = vec![0u8; server::smdh::SIZE];
    icon[..4].copy_from_slice(b"SMDH");
    // Slots: 0x200 bytes from 8; the long text 0x80 in.
    for (at, text) in [(8 + 0x200, name), (8 + 0x200 + 0x80, long)] {
        let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        icon[at..at + units.len()].copy_from_slice(&units);
    }
    bytes.extend(icon);
    bytes
}

/// The card of the `.3dsx` at `/3ds/Orbit.3dsx` holding `program`.
fn card_of_file(test: &str, program: &[u8]) -> TitleDetail {
    let mut bench = on(test, Tab::Home);
    bench.app.sd.write_all("/3ds/Orbit.3dsx", program).unwrap();
    installed(&bench, &[]);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(6));
    // One frame reads the files, the next takes them.
    bench.screens();
    pick(&mut bench, NAME);
    selected_card(&mut bench)
}

#[test]
fn an_installed_app_shows_its_own_name_and_its_long_text_under_it() {
    let card = card_of("describe-app", APP, (NAME, Some(LONG)));
    assert_eq!((card.name.as_str(), card.description.as_str()), (NAME, LONG));
}

#[test]
fn a_long_text_that_only_repeats_the_name_adds_nothing() {
    for long in ["ORBIT NOTES", "Orbit  Notes™", "  orbit\nnotes  "] {
        let card = card_of("describe-repeat", APP, (NAME, Some(long)));
        assert_eq!((card.name.as_str(), card.description.as_str()), (NAME, ""), "{long:?}");
    }
    let card = card_of("describe-none", APP, (NAME, None));
    assert_eq!((card.name.as_str(), card.description.as_str()), (NAME, ""));
}

#[test]
fn an_app_without_a_name_of_its_own_is_named_by_its_long_text() {
    let card = card_of("describe-unnamed", APP, ("", Some(LONG)));
    assert_eq!((card.name.as_str(), card.description.as_str()), (LONG, ""));
}

#[test]
fn a_games_long_name_stays_its_name() {
    let card = card_of("describe-game", GAME, ("Dash Karts", Some("Dash Karts: the Long Edition")));
    assert_eq!((card.name.as_str(), card.description.as_str()), ("Dash Karts: the Long Edition", ""));
}

#[test]
fn a_text_the_font_cannot_draw_is_left_out() {
    let card = card_of("describe-wide", APP, (NAME, Some("セーブデータを管理する小さなアプリ")));
    assert_eq!((card.name.as_str(), card.description.as_str()), (NAME, ""));
    let mixed = card_of("describe-mixed", APP, (NAME, Some("Notes with ★ marks and “quotes” – and … more")));
    assert_eq!(mixed.description, "Notes with ★ marks and “quotes” – and … more");
}

#[test]
fn a_3dsx_shows_its_icon_files_description_under_its_name() {
    let card = card_of_file("describe-file", &program(NAME, LONG));
    assert_eq!((card.name.as_str(), card.description.as_str()), (NAME, LONG));
    let repeat = card_of_file("describe-file-repeat", &program(NAME, "orbit notes™"));
    assert_eq!((repeat.name.as_str(), repeat.description.as_str()), (NAME, ""));
    let wide = card_of_file("describe-file-wide", &program(NAME, "セーブデータ"));
    assert_eq!(wide.description, "");
}

#[test]
fn the_name_of_a_family_without_one_is_the_long_text() {
    let look = Look { named: Some(Arc::new(named("", Some(LONG)))), ..Look::default() };
    let family = Family { name: "000400000FFFFF00".into(), ..Family::default() };
    assert_eq!(app_name(&look, &family), LONG);
    assert_eq!(app_name(&Look::default(), &family), "000400000FFFFF00");
    assert_eq!(app_description(&look, LONG), "");
    assert_eq!(app_description(&Look::default(), NAME), "");
}
