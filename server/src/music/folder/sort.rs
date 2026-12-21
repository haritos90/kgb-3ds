//! Natural name and album/disc/track song ordering.

use std::cmp::Ordering;

use super::Song;

/// One piece of a name for natural ordering.
enum Piece<'a> {
    Char(char),
    /// Non-empty run of ASCII digits.
    Digits(&'a str),
}

/// Zero-allocation iterator over lowercase chars and ASCII digit runs.
struct Pieces<'a> {
    rest: &'a str,
    pending: Option<std::char::ToLowercase>,
}

impl<'a> Pieces<'a> {
    fn new(text: &'a str) -> Pieces<'a> {
        Pieces { rest: text, pending: None }
    }
}

impl<'a> Iterator for Pieces<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        if let Some(pending) = &mut self.pending {
            if let Some(letter) = pending.next() {
                return Some(Piece::Char(letter));
            }
            self.pending = None;
        }
        let first = self.rest.as_bytes().first().copied()?;
        if first.is_ascii_digit() {
            let end = self.rest.bytes().position(|byte| !byte.is_ascii_digit()).unwrap_or(self.rest.len());
            let (digits, tail) = self.rest.split_at(end);
            self.rest = tail;
            return Some(Piece::Digits(digits));
        }
        let letter = self.rest.chars().next()?;
        self.rest = &self.rest[letter.len_utf8()..];
        if letter.is_ascii() {
            return Some(Piece::Char(letter.to_ascii_lowercase()));
        }
        let mut lower = letter.to_lowercase();
        let head = lower.next()?;
        self.pending = Some(lower);
        Some(Piece::Char(head))
    }
}

/// Natural case-insensitive comparison ordering digit runs by value.
pub fn cmp_natural(left: &str, right: &str) -> Ordering {
    let (mut left_pieces, mut right_pieces) = (Pieces::new(left), Pieces::new(right));
    let mut zero_tie = Ordering::Equal;
    loop {
        match (left_pieces.next(), right_pieces.next()) {
            (None, None) => return zero_tie,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(Piece::Char(lc)), Some(Piece::Char(rc))) => {
                let order = lc.cmp(&rc);
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(Piece::Digits(ld)), Some(Piece::Digits(rd))) => {
                let (ls, rs) = (ld.trim_start_matches('0'), rd.trim_start_matches('0'));
                let order = ls.len().cmp(&rs.len()).then_with(|| ls.cmp(rs));
                if order != Ordering::Equal {
                    return order;
                }
                if zero_tie == Ordering::Equal {
                    zero_tie = ld.len().cmp(&rd.len());
                }
            }
            (Some(Piece::Digits(_)), Some(Piece::Char(rc))) => {
                return if rc < '0' { Ordering::Greater } else { Ordering::Less };
            }
            (Some(Piece::Char(lc)), Some(Piece::Digits(_))) => {
                return if lc < '0' { Ordering::Less } else { Ordering::Greater };
            }
        }
    }
}

/// Whether `songs` contain at least two distinct non-empty album names.
fn albums_differ(songs: &[Song]) -> bool {
    let mut first: Option<&str> = None;
    for album in songs.iter().map(|song| song.album.as_str()).filter(|album| !album.is_empty()) {
        match first {
            None => first = Some(album),
            Some(seen) if cmp_natural(seen, album) != Ordering::Equal => return true,
            Some(_) => {}
        }
    }
    false
}

/// Compares two songs within one album.
fn cmp_song_within(left: &Song, right: &Song) -> Ordering {
    let key = |song: &Song| {
        (song.disc.is_none() && song.number.is_none(), song.disc.unwrap_or(1), song.number.is_none(), song.number)
    };
    key(left)
        .cmp(&key(right))
        .then_with(|| cmp_natural(&left.name, &right.name))
        .then_with(|| left.name.cmp(&right.name))
}

/// Orders songs by album when mixed, then disc, track, name.
pub fn sort_songs(songs: &mut [Song]) {
    if albums_differ(songs) {
        songs.sort_by(|left, right| {
            left.album
                .is_empty()
                .cmp(&right.album.is_empty())
                .then_with(|| cmp_natural(&left.album, &right.album))
                .then_with(|| cmp_song_within(left, right))
        });
    } else {
        songs.sort_by(cmp_song_within);
    }
}
