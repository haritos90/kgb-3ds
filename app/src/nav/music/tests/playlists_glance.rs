use server::music::playlists::Playlists;
use ui::model::{Bottom, Key, MusicView, Touch};

use super::{music, names};
use crate::tests::{Bench, settled};

const LISTS: [&str; 3] = ["Night", "Road", "Work"];

/// Copies of lists and searches through them for ten drawings.
fn work(bench: &mut Bench) -> (usize, usize) {
    bench.screens();
    let before = bench.nav.music.playlists.work();
    for _ in 0..10 {
        bench.screens();
    }
    let after = bench.nav.music.playlists.work();
    (after.0 - before.0, after.1 - before.1)
}

fn menu(bench: &mut Bench) -> Vec<(String, String)> {
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("no menu") };
    menu.rows.rows.into_iter().map(|row| (row.name, row.note)).collect()
}

fn filled(playlists: &Playlists) -> String {
    let ids = LISTS.map(|name| playlists.create(name, &[]).unwrap());
    for id in &ids[..2] {
        playlists.add_track(id, "/music/b.wav").unwrap();
        playlists.add_track(id, "/music/a.wav").unwrap();
    }
    ids[1].clone()
}

#[test]
fn playlists_are_not_copied_or_searched_again_for_every_drawing() {
    let mut bench = music("music-playlists-glance", &["a.wav", "b.wav"]);
    bench.screens();
    let road = filled(&bench.nav.music.playlists);
    bench.screens();
    let mut done = Vec::new();
    // Options of a song in a folder, then its picker.
    bench.press(Key::X);
    done.push(work(&mut bench));
    bench.press(Key::Down);
    bench.press(Key::A);
    done.push(work(&mut bench));
    assert_eq!(
        menu(&mut bench)[1..],
        LISTS
            .map(|name| (name.into(), "2 songs".into()))
            .map(|row: (String, String)| { if row.0 == "Work" { (row.0, "0 songs".into()) } else { row } })
    );
    bench.press(Key::B);

    // The same pages for the song that plays.
    bench.press(Key::A);
    settled(&bench.app);
    bench.press(Key::X);
    done.push(work(&mut bench));
    bench.press(Key::Down);
    bench.press(Key::A);
    done.push(work(&mut bench));
    bench.press(Key::B);
    bench.press(Key::B);
    bench.press(Key::B);

    // A playlist, and Options of a song in it.
    bench.tap(Touch::Filter(3));
    assert_eq!(bench.nav.music.music_view, MusicView::Playlists);
    let at = names(&mut bench).iter().position(|name| name == "Road").unwrap();
    for _ in 0..at {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["b", "a"]);
    done.push(work(&mut bench));
    bench.press(Key::X);
    done.push(work(&mut bench));
    assert_eq!(bench.nav.music.playlists.position(&road, "/music/A.wav"), Some((1, 2)));
    bench.app.music.quit();
    assert_eq!(done, [(0, 0); 6]);
}
