//! The view and order, back once KGB starts again.

use ui::model::{Key, MusicView, Tab, Touch};

use super::super::options::{Order, Sort};
use super::{music, names, read_ahead};
use crate::tests::Bench;

/// KGB started again on its card, the tab still closed.
fn again(mut bench: Bench) -> Bench {
    bench.nav.apply(&mut bench.app);
    bench.app.shut_down();
    bench.app.flush_settings();
    let mut bench = Bench::on(bench.app.sd.clone());
    read_ahead(&mut bench);
    bench
}

#[test]
fn every_view_opens_in_the_order_it_was_left_in() {
    for (at, view) in
        [MusicView::Folders, MusicView::Artists, MusicView::Albums, MusicView::Playlists].iter().enumerate()
    {
        let mut bench = music(&format!("music-kept-{at}"), &["b/two.wav", "a/one.wav"]);
        bench.nav.music.order = Order { sort: Sort::Title, is_descending: true };
        bench.tap(Touch::Filter(at));
        read_ahead(&mut bench);
        let left = names(&mut bench);
        let mut bench = again(bench);
        assert!(bench.nav.music.library_scan.is_none(), "nothing is read before a visit");
        bench.tap(Touch::Tab(Tab::Music));
        bench.screens();
        read_ahead(&mut bench);
        assert_eq!((bench.nav.music.music_view, bench.nav.music.order.sort), (*view, Sort::Title));
        assert!(bench.nav.music.order.is_descending);
        assert_eq!(names(&mut bench), left, "{view:?}");
        // Another view still opens from here.
        bench.tap(Touch::Filter((at + 1) % 4));
        bench.press(Key::Down);
        bench.screens();
    }
}
