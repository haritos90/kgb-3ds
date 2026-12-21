//! Tests for Music library view sorting modes.

use server::music::cache::Cached;
use server::music::tags::Tags;
use server::music::{Codec, Format};
use server::paths;
use ui::Label;
use ui::model::{Key, Tab, Top, Touch};

use super::ux::make_wav;
use super::{names, read_ahead, top};
use crate::language;
use crate::nav::tests::on;
use crate::tests::wav;
use crate::whole::FsExt;

#[test]
fn albums_sort_by_artist_orders_named_various_and_unknown_both_directions() {
    let mut bench = on("music-albums-sort-artist", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    let fmt = Format { codec: Codec::Wav, rate: 8_000, channels: 1, kbps: 128, frames: Some(16_000) };
    let sample = make_wav(2, "Cut", "Band", "Disk", Some(1));
    let seed = |path: &str, title: &str, artist: &str, album_artist: &str, album: &str| {
        bench.app.sd.mkdirs(paths::parent(path)).unwrap();
        bench.app.sd.write_all(path, &sample).unwrap();
        let tags = Tags {
            title: title.into(),
            artist: artist.into(),
            album_artist: album_artist.into(),
            album: album.into(),
            track: Some(1),
            disc: Some(1),
        };
        bench.nav.music.songs.put(path.into(), sample.len() as u64, 0, Cached::Song { tags, format: fmt });
    };
    seed("/music/a1.wav", "Song 1", "Ada", "Ada", "Zebra");
    seed("/music/a2.wav", "Song 2", "Ada", "Ada", "Alpha");
    seed("/music/m1.wav", "Song 3", "Mid", "Mid", "Middle");
    seed("/music/z1.wav", "Song 4", "Zed", "Zed", "Acorn");
    seed("/music/c1.wav", "Song 5", "Singer One", "Various Artists", "Comp Beta");
    seed("/music/c2.wav", "Song 6", "Singer Two", "Various Artists", "Comp Alpha");
    seed("/music/u1.wav", "Song 7", "", "", "Mystery");
    bench.app.sd.write_all("/music/loose.wav", &wav()).unwrap();

    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.tap(Touch::Filter(2));
    bench.screens();
    let unknown_album = language::string(Label::MusicUnknownAlbum);
    assert_eq!(
        names(&mut bench),
        ["Acorn", "Alpha", "Comp Alpha", "Comp Beta", "Middle", "Mystery", "Zebra", unknown_album.as_str()]
    );

    // Sort Albums by Artist ascending: named, then Various, then unknown.
    bench.press(Key::Select);
    bench.tap(Touch::Row(2));
    bench.press(Key::B);
    let Top::Files(asc_list) = top(&mut bench) else { panic!("not Albums list") };
    assert!(asc_list.summary.contains(language::text(Label::ViewKeyArtist)));
    assert_eq!(
        names(&mut bench),
        ["Alpha", "Zebra", "Middle", "Acorn", "Comp Alpha", "Comp Beta", "Mystery", unknown_album.as_str()]
    );

    // Flip to Artist descending; Various and unknown stay last.
    bench.press(Key::Select);
    bench.tap(Touch::Row(4));
    bench.press(Key::B);
    assert_eq!(
        names(&mut bench),
        ["Acorn", "Middle", "Alpha", "Zebra", "Comp Alpha", "Comp Beta", "Mystery", unknown_album.as_str()]
    );

    // Artists view still sorts by artist name descending, unknown last.
    bench.tap(Touch::Filter(1));
    bench.screens();
    let unknown_artist = language::string(Label::MusicUnknownArtist);
    assert_eq!(names(&mut bench), ["Zed", "Various Artists", "Mid", "Ada", unknown_artist.as_str()]);
}
