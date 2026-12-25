//! A made-up games table, and the titles' reader run here.

use std::io;

use server::card::dirs;
use server::games::Facts;
use server::platform::{Fs, Media, Named};
use server::storage::GAMES_FILE;
use server::titles::kept::Build;
use server::titles::listing::{Details, TitleSource};
use server::titles::read_all;

use super::bench::{Bench, card};
use super::updates::GAMES_HEADER;
use crate::platform::Platform;
use crate::whole::FsExt;

/// An installed title; its name follows its ID.
#[derive(Clone, Copy)]
pub struct Installed {
    pub id: u64,
    pub media: Media,
    pub version: u16,
    pub product: &'static str,
}

/// A title manager holding `Installed` titles.
struct Shelf<'a> {
    titles: &'a [Installed],
    /// Whether NAND's titles will not list.
    lacks_nand: bool,
}

impl Shelf<'_> {
    fn find(&self, id: u64, media: Media) -> Option<&Installed> {
        self.titles.iter().find(|title| (title.id, title.media) == (id, media))
    }
}

fn build(title: &Installed) -> Build {
    Build { id: title.id, media: title.media, version: title.version, size: 1 << 20 }
}

/// What the icon file of title `id` names it.
pub fn name(id: u64) -> String {
    format!("Title {id:016X}")
}

impl TitleSource for Shelf<'_> {
    fn builds(&self, media: Media) -> io::Result<Vec<Build>> {
        if self.lacks_nand && media == Media::Nand {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(self.titles.iter().filter(|title| title.media == media).map(build).collect())
    }

    fn build(&self, id: u64, media: Media) -> io::Result<Option<Build>> {
        Ok(self.find(id, media).map(build))
    }

    fn named(&self, build: &Build) -> io::Result<Named> {
        Ok(Named { name: name(build.id), ..Named::default() })
    }

    fn details(&self, build: &Build) -> Details {
        let product = self.find(build.id, build.media).map_or("", |title| title.product);
        Details { product: product.into(), items: None }
    }
}

fn place(sd: &dyn Fs, rows: &[&str]) {
    let table = [&[GAMES_HEADER], rows, &[""]].concat().join("\n");
    sd.mkdirs(dirs::APP).unwrap();
    sd.write_all(GAMES_FILE, table.as_bytes()).unwrap();
}

/// What a table of `rows` tells of `ids`.
pub fn known(name: &str, rows: &[&str], ids: impl IntoIterator<Item = u64>) -> Facts {
    let sd = card(name);
    place(sd.as_ref(), rows);
    Facts::read(sd.as_ref(), ids).unwrap()
}

impl Bench {
    /// Puts the games table of `rows` on the card.
    pub fn place_games(&self, rows: &[&str]) {
        place(self.app.sd.as_ref(), rows);
    }

    /// Runs the titles' reader once over `titles`.
    pub fn read_titles(&self, titles: &[Installed]) {
        let (listing, sd) = (self.fake.listing(), self.app.sd.as_ref());
        let shelf = Shelf { titles, lacks_nand: false };
        listing.list(&shelf, Some(sd)).unwrap();
        read_all(listing, &shelf, Some(sd), None);
    }

    /// Reads `titles` anew while NAND's will not list.
    pub fn relist_without_nand(&self, titles: &[Installed]) {
        let (listing, shelf) = (self.fake.listing(), Shelf { titles, lacks_nand: true });
        listing.forget();
        assert!(listing.list(&shelf, None).is_err());
        read_all(listing, &shelf, None, None);
    }
}
