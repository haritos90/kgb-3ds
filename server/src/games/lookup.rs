//! Rows by title ID, through the index or the table.

use std::io;

use super::index::{Catalogue, Head, PLACE_BYTES, Place, Source, changed, section};
use super::row::Row;
use super::{CHUNK_BYTES, Game, LINE_MAX_BYTES, TitleIds, scan};
use crate::card::read_exact_at;
use crate::platform::{FileRead, Fs};
use crate::storage::GAMES_FILE;

/// The table's lines, read one by one from their places.
pub(super) struct Lines {
    table: Box<dyn FileRead>,
    head: Head,
    line: Vec<u8>,
}

impl Lines {
    pub(super) fn open(fs: &dyn Fs, head: Head) -> io::Result<Lines> {
        Ok(Lines { table: fs.open(GAMES_FILE)?, head, line: vec![0; LINE_MAX_BYTES] })
    }

    pub(super) fn head(&self) -> Head {
        self.head
    }

    /// The row at `place`; `changed` when another is there.
    pub(super) fn game(&mut self, place: Place) -> io::Result<Game> {
        let bytes = self.line.get_mut(..usize::from(place.length)).ok_or_else(changed)?;
        read_exact_at(self.table.as_mut(), u64::from(place.at), bytes)?;
        let row = Row::of(bytes, self.head.columns).filter(|row| row.id == place.id);
        row.map(|row| row.game()).ok_or_else(changed)
    }
}

/// Rows of `ids`, in table order; none without a table.
pub fn lookup(fs: &dyn Fs, catalogue: Option<&Catalogue>, ids: &TitleIds) -> io::Result<Option<Vec<Game>>> {
    // Whatever is wrong with the index, the table still answers.
    match catalogue.map(|catalogue| by_index(fs, catalogue, ids)) {
        Some(Ok(games)) => Ok(Some(games)),
        Some(Err(_)) | None => by_table(fs, ids),
    }
}

fn by_index(fs: &dyn Fs, catalogue: &Catalogue, ids: &TitleIds) -> io::Result<Vec<Game>> {
    let mut index = catalogue.open(fs)?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut places: Vec<Place> = Vec::new();
    let mut chunk = vec![0; CHUNK_BYTES];
    let at = catalogue.head.places_at();
    section(&mut Source::File(index.as_mut()), at, catalogue.rows(), PLACE_BYTES, &mut chunk, |_, record| {
        let place = Place::of_bytes(record).filter(|place| ids.contains(place.id));
        if let Some(place) = place.filter(|place| !places.iter().any(|kept| kept.id == place.id)) {
            places.push(place);
        }
    })?;
    let mut lines = Lines::open(fs, catalogue.head)?;
    places.into_iter().map(|place| lines.game(place)).collect()
}

fn by_table(fs: &dyn Fs, ids: &TitleIds) -> io::Result<Option<Vec<Game>>> {
    let mut file = match fs.open(GAMES_FILE) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut games: Vec<Game> = Vec::new();
    let mut chunk = vec![0; CHUNK_BYTES];
    scan::rows(
        file.as_mut(),
        &mut chunk,
        |_| {},
        |placed| {
            let id = placed.row.id;
            if ids.contains(id) && !games.iter().any(|game| game.id == id) {
                games.push(placed.row.game());
            }
            Ok(())
        },
    )?;
    Ok(Some(games))
}
