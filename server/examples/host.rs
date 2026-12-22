//! Runs the server here, with a folder as the card.

#![expect(clippy::print_stdout, reason = "host CLI example writes server status to stdout")]

use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use server::config::Settings;
use server::host::{HostFs, HostSystem};
use server::install::Installer;
use server::net::Server;
use server::platform::Random;
use server::state::State;
use server::storage::SETTINGS_FILE;
use server::storage::joined::Storages;
use server::time::Formats;

fn main() -> io::Result<()> {
    let mut arguments = std::env::args().skip(1);
    let root =
        arguments.next().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "usage: host <root> [port]"))?;
    let settings_path = std::path::Path::new(&root).join(SETTINGS_FILE.trim_start_matches('/'));
    let settings = match std::fs::read_to_string(settings_path) {
        Ok(text) => Settings::parse(&text, Formats::default()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Settings::default(),
        Err(error) => return Err(error),
    };
    let mut system = HostSystem::default();
    system.listens_on = Ipv4Addr::LOCALHOST;
    let system = Arc::new(system);
    let port = arguments
        .next()
        .map(|text| text.parse::<u16>().map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid port")))
        .transpose()?
        .unwrap_or(settings.port);
    let (card, state) = (Arc::new(HostFs::new(root)?), State::new(settings));
    let installer = Installer::start(system.clone(), card.clone(), state.clone())?;
    let server = Server::start(system.clone(), Arc::new(Storages::new(card)), state.clone(), installer, port)?;
    println!("http://127.0.0.1:{}/", server.port());
    // This terminal is the console's screen, always lit.
    state.show_screens(true);
    // Both PINs turn: each new one is told here.
    let mut told = [None; 2];
    loop {
        let now = Instant::now();
        let random = |bytes: &mut [u8]| system.secret(bytes);
        let drawn = [("PIN", state.page_pin(now, random)?), ("NAND PIN", state.nand_pin(now, random)?)];
        for ((name, drawn), told) in drawn.into_iter().zip(&mut told) {
            let pin = drawn.map(|drawn| drawn.pin);
            if pin != *told {
                println!("{name}: {}", pin.map_or_else(|| "off".into(), |pin| pin.to_string()));
                *told = pin;
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
