//! How the tab was left, kept across starts.

use server::views::{self, direction, line_of};
use ui::model::MusicView;

use super::State;
use super::options::{Order, Sort};
use super::views::Location;

const MUSIC: &str = "music";
const VIEW: &str = "view";
const SORT: &str = "sort";
const ORDER: &str = "order";
const VIEWS: [(MusicView, &str); 4] = [
    (MusicView::Folders, "folders"),
    (MusicView::Artists, "artists"),
    (MusicView::Albums, "albums"),
    (MusicView::Playlists, "playlists"),
];
const SORTS: [(Sort, &str); 4] =
    [(Sort::Default, "track"), (Sort::Title, "title"), (Sort::Artist, "artist"), (Sort::Length, "length")];

/// The value `word` names among `all`.
fn named<T: Copy + Default>(all: &[(T, &str)], word: Option<&str>) -> T {
    word.and_then(|word| all.iter().find(|(_, name)| *name == word)).map_or_default(|(value, _)| *value)
}

fn name<T: Copy + PartialEq>(all: &[(T, &'static str)], wanted: T) -> &'static str {
    all.iter().find(|(value, _)| *value == wanted).map_or("", |(_, name)| name)
}

impl State {
    /// The tab as `views` left it.
    pub fn viewed(views: &str) -> Box<State> {
        let line = line_of(views, MUSIC);
        let mut state = Box::<State>::default();
        state.music_view = named(&VIEWS, line.word(VIEW));
        state.location = Location::of(state.music_view);
        state.order = Order { sort: named(&SORTS, line.word(SORT)), is_descending: line.is_descending(ORDER) };
        if state.music_view != MusicView::Folders {
            state.rebuild_library_view();
        }
        state
    }

    pub fn tell_view(&self, views: &mut String) {
        let Order { sort, is_descending } = self.order;
        let words =
            [(VIEW, name(&VIEWS, self.music_view)), (SORT, name(&SORTS, sort)), (ORDER, direction(is_descending))];
        views::push(views, MUSIC, &words);
    }
}
