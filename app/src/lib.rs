//! The program's screens and state, as a library for tests.

#![cfg(not(target_os = "horizon"))]
#![forbid(unsafe_code)]

pub mod app;
pub mod buttons;
pub mod crash;
pub mod done;
mod homebrew;
pub mod language;
pub mod lights;
mod meter;
pub mod mirror;
pub mod music;
pub mod nav;
pub mod note;
pub mod old_tickets;
pub mod period;
pub mod platform;
pub mod remote;
pub mod screen;
pub mod starting;
pub mod takeover;
#[cfg(test)]
mod tests;
pub mod toast;
pub mod trial;
pub mod undo;
pub mod update;
pub mod view;
pub mod whole;
