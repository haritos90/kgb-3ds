//! The console program's entry.

#![deny(unsafe_code)]

// The modules `lib.rs` lists, built here as one crate.
mod app;
mod buttons;
mod crash;
mod done;
mod homebrew;
mod language;
mod lights;
mod meter;
mod mirror;
mod music;
mod nav;
mod note;
mod old_tickets;
mod period;
#[expect(unsafe_code, reason = "plat wraps libctru")]
mod plat;
mod platform;
mod remote;
mod run;
mod screen;
mod starting;
mod takeover;
mod toast;
mod trial;
mod undo;
mod update;
mod view;
mod whole;

use run::Loop;

#[optimize(size)]
fn main() {
    let _leaving = plat::Leaving;
    plat::hook_panics();
    Loop::start().run();
}
