//! Which tickets a title holds around an install.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use super::super::Installer;
use super::super::prefix::cia;
use crate::config::Settings;
use crate::host::{HostFs, HostSystem};
use crate::platform::{Media, Title, Titles};
use crate::pump::Source;
use crate::state::State;
use crate::titles::tickets;

const GAME: u64 = 0x0004_0000_00AB_5E00;
const DSIWARE: u64 = 0x0004_8004_4B4A_4F4B;
const HELD: [u64; 2] = [0x11, 0x22];
const TICKET_BYTES: usize = 0x350;

struct Rig {
    system: Arc<HostSystem>,
    state: Arc<State>,
    installer: Arc<Installer>,
}

/// A console that holds the `HELD` tickets of `title`.
fn holding(name: &str, title: u64) -> Rig {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/old-tickets-unit").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let (system, state) = (Arc::new(HostSystem::default()), State::new(Settings::default()));
    HELD.iter().for_each(|id| system.add_ticket(ticket(title, *id)));
    let installer = Installer::start(system.clone(), Arc::new(HostFs::new(&root).unwrap()), state.clone()).unwrap();
    Rig { system, state, installer }
}

fn ticket(title: u64, id: u64) -> Vec<u8> {
    let mut bytes = vec![0; TICKET_BYTES];
    bytes[..4].copy_from_slice(&0x10004u32.to_be_bytes());
    bytes[0x1DC..0x1E4].copy_from_slice(&title.to_be_bytes());
    tickets::set_id(&mut bytes, id).unwrap();
    bytes
}

/// A package of `title` that carries ticket `id`.
fn package(title: u64, id: u64) -> Vec<u8> {
    let plain = cia(title);
    let mut bytes = plain[..0x2040].to_vec();
    bytes[0x0C..0x10].copy_from_slice(&(TICKET_BYTES as u32).to_le_bytes());
    bytes.extend(ticket(title, id));
    bytes.resize(bytes.len().next_multiple_of(64), 0);
    bytes.extend(&plain[0x2040..]);
    bytes
}

/// Checks what the console holds as each byte is read.
struct Watching<'a> {
    rig: &'a Rig,
    title: u64,
    bytes: &'a [u8],
    /// Ends with an error in place of the end.
    is_cut: bool,
}

impl io::Read for Watching<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        assert_eq!(self.rig.system.ticket_ids(self.title).unwrap(), HELD);
        if self.bytes.is_empty() && self.is_cut {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.bytes.read(buffer)
    }
}

impl Source for Watching<'_> {}

/// Installs `bytes` and says which tickets are held then.
fn install(rig: &Rig, title: u64, name: &str, bytes: &[u8], is_cut: bool) -> Vec<u64> {
    let mut source = Watching { rig, title, bytes, is_cut };
    rig.installer.install_from(&mut source, name, bytes.len() as u64);
    let failure = rig.state.finished_installs().pop().unwrap().failure;
    assert_eq!(failure.is_some(), is_cut, "{failure:?}");
    rig.system.ticket_ids(title).unwrap()
}

#[test]
fn an_install_that_fails_leaves_the_tickets_as_they_were() {
    for title in [GAME, DSIWARE] {
        let rig = holding("fails", title);
        assert_eq!(install(&rig, title, "a.cia", &package(title, 0x33), true), HELD);
        assert_eq!(install(&rig, title, "a.tik", &ticket(title, 0x33), true), HELD);
    }
}

#[test]
fn older_tickets_leave_only_once_the_new_one_is_in() {
    for title in [GAME, DSIWARE] {
        let rig = holding("clears", title);
        assert_eq!(install(&rig, title, "a.cia", &package(title, 0x33), false), [0x33]);
        let rig = holding("clears", title);
        assert_eq!(install(&rig, title, "a.tik", &ticket(title, 0x33), false), [0x33]);
    }
    // The same ID again is the new ticket.
    let rig = holding("same", GAME);
    assert_eq!(install(&rig, GAME, "a.tik", &ticket(GAME, HELD[1]), false), [HELD[1]]);
}

#[test]
fn a_package_without_a_readable_ticket_clears_none() {
    let rig = holding("unread", GAME);
    assert_eq!(install(&rig, GAME, "a.cia", &cia(GAME), false), HELD);
}

#[test]
fn an_update_in_place_leaves_the_tickets_beside_its_own() {
    let rig = holding("update", GAME);
    rig.system.add_title(Title { id: GAME, media: Some(Media::Sd), version: 1, ..Title::default() });
    assert_eq!(install(&rig, GAME, "a.cia", &package(GAME, 0x33), false), [HELD[0], HELD[1], 0x33]);
}

#[test]
fn a_ticket_of_an_add_on_leaves_the_rights_its_others_give() {
    const DLC: u64 = 0x0004_008C_00AB_5E00;
    let rig = holding("add-on", DLC);
    assert_eq!(install(&rig, DLC, "a.tik", &ticket(DLC, 0x33), false), [HELD[0], HELD[1], 0x33]);
}

#[test]
fn a_package_with_the_ticket_of_another_title_clears_none() {
    let rig = holding("other", GAME);
    let mut bytes = package(GAME, HELD[1]);
    let at = 0x2040 + 0x1DC;
    assert_eq!(bytes[at..at + 8], GAME.to_be_bytes());
    bytes[at..at + 8].copy_from_slice(&(GAME + 0x100).to_be_bytes());
    assert_eq!(install(&rig, GAME, "a.cia", &bytes, false), HELD);
}
