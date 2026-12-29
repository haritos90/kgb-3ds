//! Play later: adding a game and taking one off.

use super::store::installed;
use super::titles::title_id;
use crate::ctx::Runtime;
use crate::failure::Result;
use crate::games::play_later;
use crate::http::{Connection, Reply, Request, Status};
use crate::json::Object;
use crate::platform::Fs;
use crate::state::{Note, State};
use crate::store::catalog::cache_fs::{BOOKMARKS_FILE, StoreCacheFs};
use crate::store::catalog::{BookmarkKey, StorePlatform};
use crate::store::later;
use crate::time;

/// The title a change is about.
fn id(request: &Request) -> Result<u64> {
    title_id(&request.query("id").unwrap_or_default())
}

/// Mirrors a 3DS Play later edit to cross-platform bookmarks.
#[optimize(size)]
fn mirror_bookmark(card: &dyn Fs, state: &State, id: u64, is_wanted: bool) {
    let hex = crate::title_id::hex(id).to_string();
    if let Some(key) = BookmarkKey::for_platform(StorePlatform::ThreeDs, &hex)
        && let Err(err) = StoreCacheFs::default().toggle_bookmark(card, key, is_wanted)
    {
        state.log(Note::save_failed(BOOKMARKS_FILE, err));
    }
}

/// Lists the table's title `id`; answers when it was added.
#[optimize(size)]
pub(crate) fn add(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let (id, shelf) = (id(request)?, runtime.state.shelf());
    let added = later::add(&shelf, runtime.card.as_ref(), id, time::now(), &installed(runtime)?)?;
    mirror_bookmark(runtime.card.as_ref(), &runtime.state, id, true);
    Ok(Reply::json(Status::OK, Object::new().bool("listed", true).number("added", added)))
}

/// Takes title `id` off the list, on it or not.
#[optimize(size)]
pub(crate) fn remove(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let id = id(request)?;
    play_later::remove(runtime.card.as_ref(), id)?;
    mirror_bookmark(runtime.card.as_ref(), &runtime.state, id, false);
    Ok(Reply::json(Status::OK, Object::new().bool("listed", false)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::games::tests::card;
    use crate::store::catalog::bookmarks;

    #[test]
    fn mirror_bookmark_tracks_add_remove_and_bumps_turn() {
        let (fs, _dir) = card("api-play-later-mirror");
        let state = State::new(Settings::default());
        let id = 0x0004_0000_0005_5D00u64;
        let key = BookmarkKey::for_platform(StorePlatform::ThreeDs, "0004000000055d00").unwrap();
        let turn0 = bookmarks::turn();
        mirror_bookmark(&fs, &state, id, true);
        let turn1 = bookmarks::turn();
        assert_ne!(turn1, turn0);
        let loaded = StoreCacheFs::default().load_bookmarks(&fs, None).unwrap();
        assert!(loaded.contains(&key));

        mirror_bookmark(&fs, &state, id, false);
        assert_ne!(bookmarks::turn(), turn1);
        let after = StoreCacheFs::default().load_bookmarks(&fs, None).unwrap();
        assert!(!after.contains(&key));
    }
}
