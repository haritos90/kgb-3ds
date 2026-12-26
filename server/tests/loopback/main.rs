//! The whole server over real sockets on the loopback interface.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

mod activity;
mod api;
mod app_password;
mod auth;
mod conditions;
mod dav;
mod downloads;
mod dsiware;
mod extract;
mod files;
mod fixture;
mod formats;
mod game_card;
#[path = "../../src/games/tests/fixture.rs"]
#[expect(dead_code, reason = "the reader's own tests use the rest")]
mod games_table;
mod guessing;
mod homebrew_apps;
mod http;
mod install_folder;
mod install_warnings;
mod installs;
mod kept;
mod links;
mod lists;
mod long_names;
mod marks;
mod nand;
mod nand_ends;
mod nand_pin;
mod net;
mod package_room;
mod page_pin;
mod play_later;
mod press;
mod questions;
mod reinstall;
mod releases;
mod remote;
mod room;
mod save_zip;
mod saves;
mod shares;
mod slow;
mod small_card;
mod speed;
mod spellings;
mod status;
mod store;
mod system_keyboard;
mod ticket_abuse;
mod tickets;
mod title_room;
mod undo;
mod undo_page;
mod unique;
mod unlisted;
mod uploads;
#[path = "../../src/tests/waiting.rs"]
mod waiting;
mod web_theme;
