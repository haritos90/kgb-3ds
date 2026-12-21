//! Extracting an archive: its prompt, or why it cannot be.

use server::archive::Inspection;
use server::state::Note;
use server::storage::{Storage, Unpack};

use super::looks::{Found, Item};
use super::prompts::Blocked;
use super::{Ask, Effect, Frame, State};

impl State {
    /// Asks before extracting; waits for the look when not known.
    pub(super) fn extract(&mut self, frame: &Frame, item: Item) -> Effect {
        if self.looks.get(&item).is_some_and(|look| !look.is_deferred()) {
            return self.extract_ask(frame, &item).map_or(Effect::None, Effect::Ask);
        }
        // Looked at once more, though an earlier look failed.
        self.asked = None;
        self.pending = Some(item);
        Effect::None
    }

    /// The prompt the archive's look calls for.
    pub(super) fn extract_ask(&self, frame: &Frame, item: &Item) -> Option<Ask> {
        let name = item.name().to_string();
        match &self.looks.get(item)?.found {
            Found::Archive(Ok(Inspection { refusal: Some(refusal), .. })) => {
                Some(Ask::Blocked { name, why: Blocked::Repack(*refusal) })
            }
            Found::Archive(Ok(inspection)) => {
                let unpacked = inspection.contents.map_or(0, |contents| contents.bytes);
                let room = Storage::of(&item.path).and_then(|storage| self.room(frame, storage));
                let free = room.map(|space| space.free.saturating_sub(unpacked));
                let (path, contents) = (item.path.clone(), inspection.contents);
                Some(Ask::Extract { path, contents, free, how: Unpack::default() })
            }
            Found::Archive(Err(why)) => {
                frame.app.state.log(Note::extract_failed(&name, why.clone()));
                Some(Ask::Blocked { name, why: Blocked::Archive(why.clone()) })
            }
            _ => None,
        }
    }
}
