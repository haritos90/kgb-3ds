//! What handlers and screen builders read in one frame.

use std::time::Instant;

use server::config::Settings;

use crate::app::App;
use crate::view::{Log, Rates, Status, View};

pub struct Frame<'a> {
    pub app: &'a App,
    pub status: &'a Status,
    pub rates: &'a Rates,
    pub log: &'a Log,
    /// One reading, so a frame agrees with itself.
    pub settings: Settings,
    /// When the frame is built; slides stand as of then.
    pub now: Instant,
}

impl<'a> Frame<'a> {
    pub fn new(app: &'a App, view: &'a View) -> Frame<'a> {
        let (status, rates, log) = (&view.status, &view.rates, &view.log);
        Frame { app, status, rates, log, settings: app.state.settings(), now: Instant::now() }
    }
}
