//! Installs and room asked for while a ticket sweep runs.

use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::thread;

use server::config::AppUpdates;
use server::lock::LockExt;
use server::platform::{Media, Title, Titles};
use server::state::{Finished, Subject, Transfer};
use server::undo;
use ui::Label;
use ui::model::{Bottom, Key, Tab, Touch};

use super::{GONE, PLAYED, note, text, ticket};
use crate::nav::tests::{answer, confirm, prompt};
use crate::tests::{Bench, Fake, NEWER, OWN, PATIENCE, is_silent, launched, package, site, stand_in, wait_until};
use crate::whole::FsExt;

/// Opens Unused tickets by its name in the System menu.
fn open_tickets(bench: &mut Bench) {
    bench.tap(Touch::Tab(Tab::System));
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("not the menu") };
    let row = menu.rows.rows.iter().position(|row| row.name == text(Label::MenuUnusedTickets)).unwrap();
    bench.tap(Touch::Row(row));
    bench.screens();
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn installs_sent_during_a_ticket_sweep_wait_and_run_after_it() {
    let fake = Fake::installed(OWN, site(NEWER, &package(), &stand_in()));
    let mut bench = launched("sweep-held", AppUpdates::Download, fake);
    bench.tick();
    bench.screens();
    answer(&mut bench, Key::B);
    let host = &bench.fake.host;
    host.add_title(Title { id: PLAYED, media: Some(Media::Sd), ..Title::default() });
    host.add_ticket(ticket(GONE, 4, 0));
    let mut game = package();
    game[0x21CC..0x21D4].copy_from_slice(&0x0004_0000_0077_7700u64.to_be_bytes());
    bench.app.sd.write_all("/game.cia", &game).unwrap();
    open_tickets(&mut bench);
    assert_eq!(note(&mut bench), "1 ticket");
    bench.press(Key::A);
    prompt(&mut bench);
    let fake = bench.fake.clone();
    fake.lanes_apart.store(true, Ordering::Relaxed);
    let paused = fake.pause.hold();
    confirm(&mut bench);
    let installer = bench.app.installer().unwrap();
    let is_sweeping = |list: &[Arc<Transfer>]| list.iter().any(|it| it.job().subject == Subject::UnusedTickets);
    wait_until(|| bench.app.state.with_transfers(is_sweeping), "the sweep never began");
    assert!(installer.hold().is_none(), "the sweep holds the queue");
    wait_until(|| fake.pause.is_reached(), "the sweep's first delete");
    bench.app.install_update();
    installer.install_file("/game.cia", "game.cia", false).unwrap();
    // An upload short of room waits for the sweep's entry.
    let (card, state) = (bench.app.storages.clone(), bench.app.state.clone());
    let (answer, answers) = mpsc::channel();
    let room = thread::spawn(move || answer.send(undo::has_room(card.as_ref(), &state, u64::MAX)).unwrap());
    assert!(is_silent(&answers), "the room waits too");
    assert!(bench.app.state.finished_installs().is_empty() && bench.fake.host.installed.locked().is_empty());
    drop(paused);
    assert!(bench.installed());
    wait_until(|| bench.app.state.finished_installs().len() == 2, "the file install never ended");
    assert!(answers.recv_timeout(PATIENCE).unwrap().is_ok());
    room.join().unwrap();
    let ended = bench.app.state.finished();
    let is_sweep = |done: &Finished| matches!(done, Finished::Job(job) if job.job.subject == Subject::UnusedTickets);
    let (sweep, install) =
        (ended.iter().position(is_sweep), ended.iter().position(|done| matches!(done, Finished::Install(_))));
    assert!(sweep.is_some() && sweep < install, "{ended:?}");
    assert!(bench.fake.host.ticket_ids(GONE).unwrap().is_empty());
}
