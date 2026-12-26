//! Scrollable playlist picker adding or removing a single song.

use server::music::playlists::Brief;
use server::toast::Toast;
use ui::Label;
use ui::model::{Bottom, Key, Menu, MenuRow, MusicView, Opens, Place, Switch, Tone};
use ui::screens::MENU_WINDOW;

use super::toast_playlist_error;
use crate::language;
use crate::nav::music::State;
use crate::nav::music::list::songs_count;
use crate::nav::{Effect, Frame, Keys};

/// Scrollable playlist picker adding or removing one song.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(in crate::nav::music) struct Picker {
    pub path: String,
    pub title: String,
    pub place: Place,
    /// The playlist under the cursor.
    pub on: Option<String>,
    pub from_playing: bool,
}

impl Picker {
    pub(in crate::nav::music) fn new(path: String, title: String, from_playing: bool) -> Picker {
        Picker { path, title, place: Place::default(), on: None, from_playing }
    }

    /// Puts the cursor on playlist `id`, else on New playlist.
    pub(super) fn stand_on(&mut self, id: Option<String>, lists: &[Brief]) {
        let at = lists.iter().position(|list| Some(&list.id) == id.as_ref()).map_or(0, |at| at + 1);
        self.place.jump(at, 1 + lists.len(), MENU_WINDOW);
        self.on = id.filter(|_| at > 0);
    }
}

impl State {
    /// Scrollable playlist picker menu for adding or removing `picker.path`.
    pub(in crate::nav::music) fn picker_bottom(&self, picker: &Picker) -> Bottom {
        let user_lists = self.user_lists();
        let total = 1 + user_lists.len();
        let rows = picker.place.list(total, MENU_WINDOW, |at| {
            if at == 0 {
                return MenuRow {
                    name: language::string(Label::ActionNewPlaylist),
                    note: String::new(),
                    value: String::new(),
                    tone: Tone::Accent,
                    opens: Opens::Page,
                    is_enabled: true,
                };
            }
            let list = &user_lists[at - 1];
            let is_on = self.playlists.contains(&list.id, &picker.path);
            MenuRow {
                name: list.name.clone(),
                note: songs_count(list.tracks),
                value: String::new(),
                tone: Tone::Plain,
                opens: Opens::Switch(Switch { is_on, default: None }),
                is_enabled: true,
            }
        });
        Bottom::Menu(Menu {
            title: language::string(Label::HeadPlaylists),
            note: picker.title.clone(),
            has_back: true,
            rows,
            shift: picker.place.shift(total, MENU_WINDOW),
            actions: Vec::new(),
            header: None,
            picker: None,
        })
    }

    /// Handles input inside the playlist picker; returns `None` when closed.
    pub(in crate::nav::music) fn picker_input(
        &mut self,
        frame: &Frame,
        keys: &Keys,
        mut picker: Picker,
    ) -> (Option<Picker>, Effect) {
        if keys.is_pressed(Key::B) {
            return (None, Effect::None);
        }
        let user_lists = self.user_lists();
        let total = 1 + user_lists.len();
        picker.place.fit(total, MENU_WINDOW);
        picker.place.step(keys.up_down, total, MENU_WINDOW);
        picker.place.scroll(keys.scroll, total, MENU_WINDOW);
        let mut is_chosen = keys.is_pressed(Key::A);
        if keys.row.is_some_and(|vis| picker.place.tap(vis, total, MENU_WINDOW)) {
            is_chosen = true;
        }
        if let Some(vis) = keys.switch {
            picker.place.tap(vis, total, MENU_WINDOW);
            is_chosen = true;
        }
        let at = picker.place.cursor();
        picker.on = at.checked_sub(1).and_then(|at| user_lists.get(at)).map(|list| list.id.clone());
        if is_chosen {
            if at == 0 {
                let effect = self.ask_new_playlist(Some(picker.path.clone()), picker.from_playing);
                return (Some(picker), effect);
            }
            if let Some(list) = user_lists.get(at - 1) {
                match self.playlists.toggle_track(&list.id, &picker.path) {
                    Ok(_) => {
                        self.flush_playlists_soon(frame.app);
                        if self.music_view == MusicView::Playlists {
                            self.resort_library_keeping_cursor();
                        }
                    }
                    Err(error) => toast_playlist_error(frame.app, Toast::NotChanged, error),
                }
            }
        }
        (Some(picker), Effect::None)
    }
}
