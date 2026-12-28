//! The file server, its jobs and the console's data formats.

#![deny(unsafe_code)]

pub mod api;
pub mod archive;
mod auth;
pub mod banner;
pub mod battery;
pub mod browse;
pub mod bytes;
pub mod card;
pub mod catalog;
pub mod cci;
pub mod changes;
pub mod cia;
pub mod clock;
pub mod config;
mod ctx;
pub mod dav;
pub mod diag;
pub mod ds;
pub mod dump;
pub mod emu;
pub mod failure;
pub mod file_type;
pub mod files;
pub mod firm;
pub mod games;
pub mod homebrew;
#[cfg(not(target_os = "horizon"))]
pub mod host;
pub mod http;
pub mod install;
pub mod json;
pub mod loader;
pub mod lock;
pub mod mdns;
pub mod message;
pub mod mirror;
pub mod music;
pub mod ncch;
pub mod net;
mod origin;
pub mod paths;
pub mod period;
pub mod platform;
pub mod pump;
pub mod region;
pub mod retroarch;
pub mod roms;
mod router;
mod routes;
pub mod saves;
pub mod screenshot;
pub mod signature;
pub mod smdh;
pub mod sources;
pub mod state;
pub mod storage;
pub mod store;
pub mod text;
pub mod time;
pub mod title_id;
pub mod titles;
pub mod toast;
pub mod undo;
mod upload;
pub mod version;
mod vfs;
pub mod views;
pub mod web;
pub mod wifi;
pub mod wrap;
pub mod x509;

/// The app's name in screens and the log.
pub const NAME: &str = lang::app::NAME;
/// The app's id: host name, card folder, file names.
pub const ID: &str = lang::app::ID;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
include!(concat!(env!("OUT_DIR"), "/built.rs"));

#[cfg(test)]
mod tests {
    use std::net::TcpStream;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;

    pub mod waiting;

    /// A client's end and the server's, which take no port.
    pub fn joined() -> (TcpStream, TcpStream) {
        let (client, served) = UnixStream::pair().unwrap();
        served.set_nonblocking(true).unwrap();
        (OwnedFd::from(client).into(), OwnedFd::from(served).into())
    }

    #[test]
    fn the_build_time_is_stamped() {
        const { assert!(crate::BUILT >= crate::time::Y2K_UNIX_SECONDS) };
    }
}
