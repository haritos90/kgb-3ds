//! Removes the tickets earlier builds of the app left behind.

use server::platform::Worker;
use server::state::Note;

use crate::app::App;

/// Starts removing the app's old tickets, when installed.
pub fn clear(app: &App) {
    let Some((title, _)) = app.plat.own_title() else { return };
    let (plat, state) = (app.plat.clone(), app.state.clone());
    let job = move || match plat.remove_stale_tickets(title) {
        Ok(0) => {}
        Ok(count) => state.log(Note::old_tickets_removed(count as u64)),
        Err(error) => state.log(Note::old_tickets_failed(&error)),
    };
    if let Err(error) = app.plat.spawn(Worker::OldTickets, Box::new(job)) {
        app.state.log(Note::worker_not_started(Worker::OldTickets.as_str(), &error));
    }
}
