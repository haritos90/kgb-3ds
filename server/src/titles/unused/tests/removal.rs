use std::sync::mpsc::channel;
use std::thread;

use super::*;
use crate::config::UndoSpace;
use crate::failure::Failure;
use crate::state::{Job, Kind, Reach, Subject};
use crate::tests::waiting::{PATIENCE, is_silent};
use crate::undo::{self, Kind as UndoKind};

fn ticket_entries(fs: &HostFs, state: &State) -> usize {
    let entries = undo::entries(fs, state).unwrap();
    entries.iter().filter(|entry| entry.items.iter().any(|item| item.kind == UndoKind::Ticket)).count()
}

fn kept_ids(fs: &HostFs, state: &State) -> Vec<String> {
    let entries = undo::entries(fs, state).unwrap();
    entries.iter().flat_map(|entry| entry.items.iter().map(|item| item.path.clone())).collect()
}

#[test]
fn each_ticket_is_kept_then_deleted_and_undo_installs_it_byte_for_byte() {
    let console = Console::with(&[], &[(GONE, 4, 0), (GONE_UPDATE, 5, OTHER), (BOUGHT, 6, OWN)]);
    let before = console.tickets.locked().clone();
    let (fs, state) = card("all", &Settings::default());
    let taken = [unused(GONE, 4), tied(GONE_UPDATE, 5, OTHER), tied(BOUGHT, 6, OWN)];
    assert_eq!(remove(&console, &fs, &state, &taken).unwrap(), Removed { removed: 3, ..Removed::default() });
    assert!(console.ids().is_empty());
    let [(JobEnd::Done, Some(id))] = ends(&state)[..] else { panic!("{:?}", ends(&state)) };
    let entry = &undo::entries(&fs, &state).unwrap()[0];
    assert!(entry.items.iter().all(|item| item.kind == UndoKind::Ticket));
    assert_eq!(entry.items[0].path, "0004000000055D00.tik");
    assert_eq!(lines(&state).last().map(String::as_str), Some("REMOVE 3 unused tickets"));
    let restored = undo::restore_job(&fs, &state, &console, id, None).unwrap();
    assert_eq!((restored.placed.len(), restored.failed.len()), (3, 0));
    let mut after = console.tickets.locked().clone();
    after.sort_unstable_by_key(|kept| kept.id);
    assert_eq!(after, before);
    assert!(undo::entries(&fs, &state).unwrap().is_empty());
}

#[test]
fn a_restore_without_the_title_manager_keeps_the_tickets() {
    let console = Console::with(&[], &[(GONE, 4, 0)]);
    let (fs, state) = card("kept", &Settings::default());
    remove(&console, &fs, &state, &[unused(GONE, 4)]).unwrap();
    let id = undo::entries(&fs, &state).unwrap()[0].id;
    let restored = undo::restore(&fs, &state, id).unwrap();
    assert_eq!((restored.placed.len(), restored.failed.len()), (0, 1));
    assert_eq!(undo::entries(&fs, &state).unwrap().len(), 1);
}

#[test]
fn a_title_with_a_ticket_that_does_not_read_whole_keeps_all_its_tickets() {
    let console = Console { short: vec![5], ..Console::with(&[], &[(GONE, 4, 0), (GONE_UPDATE, 5, 0)]) };
    let (fs, state) = card("short", &Settings::default());
    let removed = remove(&console, &fs, &state, &[unused(GONE, 4), unused(GONE_UPDATE, 5)]).unwrap();
    assert_eq!(removed, Removed { removed: 1, unreadable: 1, ..Removed::default() });
    assert_eq!(console.ids(), [5]);
    assert_eq!(kept_ids(&fs, &state), ["0004000000055D00.tik"]);
    assert!(lines(&state).iter().any(|line| line == "KEEP 1 ticket not readable whole"), "{:?}", lines(&state));
    assert!(matches!(ends(&state)[..], [(JobEnd::Done, Some(_))]));
}

#[test]
fn a_cancel_stops_between_tickets() {
    let (fs, state) = card("cancel", &Settings::default());
    let console = Console {
        stop_after: Some((1, state.clone())),
        ..Console::with(&[], &[(GONE, 4, 0), (GONE_UPDATE, 5, 0), (BOUGHT, 7, 0)])
    };
    let taken = [unused(GONE, 4), unused(GONE_UPDATE, 5), unused(BOUGHT, 7)];
    assert_eq!(remove(&console, &fs, &state, &taken).unwrap().removed, 1);
    assert_eq!(console.ids(), [5, 7]);
    assert!(matches!(ends(&state)[..], [(JobEnd::Cancelled, Some(_))]));
    assert_eq!(kept_ids(&fs, &state), ["0004000000055D00.tik"]);
    let last = lines(&state).last().cloned();
    assert_eq!(last.as_deref(), Some("REMOVE unused tickets: cancelled, 1 of 3 tickets removed"));
}

#[test]
fn a_ticket_still_listed_after_its_delete_loses_its_copy_and_fails_the_job() {
    let console =
        Console { stuck: vec![5], ..Console::with(&[], &[(GONE, 4, 0), (GONE_UPDATE, 5, 0), (BOUGHT, 7, 0)]) };
    let (fs, state) = card("stuck", &Settings::default());
    let taken = [unused(GONE, 4), unused(GONE_UPDATE, 5), unused(BOUGHT, 7)];
    let removed = remove(&console, &fs, &state, &taken).unwrap();
    assert_eq!(removed, Removed { removed: 2, failed: 1, ..Removed::default() });
    assert_eq!(console.ids(), [5]);
    assert_eq!(kept_ids(&fs, &state), ["0004000000055D00.tik", "0004000000194F00.tik"]);
    assert!(matches!(ends(&state)[..], [(JobEnd::Failed(_), Some(_))]));
}

#[test]
fn without_the_undo_space_nothing_is_removed() {
    let console = Console::with(&[], &[(GONE, 4, 0)]);
    let (fs, state) = card("off", &Settings { undo_space: UndoSpace::OFF, ..Settings::default() });
    let refused = remove(&console, &fs, &state, &[unused(GONE, 4)]).unwrap_err();
    assert_eq!(Failure::carried(&refused), Some(Failure::UndoNeeded));
    assert_eq!((console.ids(), ends(&state)), (vec![4], Vec::new()));
}

#[test]
fn a_game_installed_after_the_survey_keeps_its_ticket() {
    let console = Console::with(&[(ON_SD, Media::Sd)], &[(BOUGHT, 6, OWN)]);
    let found = survey(&console).unwrap();
    assert_eq!(found.purchases, [tied(BOUGHT, 6, OWN)]);
    // Installed meanwhile, say from a package sent over the network.
    console.install(BOUGHT, Media::Sd);
    let (fs, state) = card("stale", &Settings::default());
    let removed = remove(&console, &fs, &state, &found.purchases).unwrap();
    assert_eq!(removed, Removed { in_use: 1, ..Removed::default() });
    assert_eq!(console.ids(), [6]);
    assert!(lines(&state).iter().any(|line| line == "KEEP 1 ticket in use now"), "{:?}", lines(&state));
}

#[test]
fn a_game_installed_during_the_sweep_keeps_its_tickets() {
    let console = Console { installs_meanwhile: Some(BOUGHT), ..Console::with(&[], &[(GONE, 4, 0), (BOUGHT, 7, 0)]) };
    let (fs, state) = card("during", &Settings::default());
    let removed = remove(&console, &fs, &state, &[unused(GONE, 4), unused(BOUGHT, 7)]).unwrap();
    assert_eq!(removed, Removed { removed: 1, in_use: 1, ..Removed::default() });
    assert_eq!(console.ids(), [7]);
    assert_eq!(kept_ids(&fs, &state), ["0004000000055D00.tik"]);
}

#[test]
fn a_ticket_that_lands_during_the_sweep_keeps_its_title_whole() {
    let console = Console { lands_meanwhile: Some((BOUGHT, 8)), ..Console::with(&[], &[(GONE, 4, 0), (BOUGHT, 7, 0)]) };
    let (fs, state) = card("lands", &Settings::default());
    let removed = remove(&console, &fs, &state, &[unused(GONE, 4), unused(BOUGHT, 7)]).unwrap();
    assert_eq!(removed, Removed { removed: 1, in_use: 1, ..Removed::default() });
    assert_eq!(console.ids(), [7, 8]);
}

#[test]
fn a_delete_that_takes_the_titles_other_tickets_keeps_their_copies_and_stops() {
    let console =
        Console { takes_title: true, ..Console::with(&[], &[(BOUGHT, 6, OWN), (BOUGHT, 7, OWN), (GONE_UPDATE, 5, 0)]) };
    let (fs, state) = card("takes-title", &Settings::default());
    let removed = remove(&console, &fs, &state, &[tied(BOUGHT, 6, OWN), unused(GONE_UPDATE, 5)]).unwrap();
    assert_eq!(removed, Removed { removed: 1, ..Removed::default() });
    assert_eq!(console.ids(), [5], "the job stopped before the next title");
    assert_eq!(kept_ids(&fs, &state), ["0004000000194F00.tik", "0004000000194F00.tik"]);
    let ended = ends(&state);
    let [(JobEnd::Failed(fault), Some(id))] = &ended[..] else { panic!("{ended:?}") };
    assert_eq!(fault.failure, Failure::TicketsTakenAlong);
    undo::restore_job(&fs, &state, &console, *id, None).unwrap();
    assert_eq!(console.ids(), [5, 6, 7]);
}

#[test]
fn a_delete_that_errs_after_deleting_keeps_the_copy() {
    let console = Console { errs_after: vec![6], ..Console::with(&[], &[(BOUGHT, 6, OWN)]) };
    let (fs, state) = card("errs", &Settings::default());
    let removed = remove(&console, &fs, &state, &[tied(BOUGHT, 6, OWN)]).unwrap();
    assert_eq!(removed, Removed { failed: 1, ..Removed::default() });
    assert!(console.ids().is_empty());
    assert_eq!(kept_ids(&fs, &state), ["0004000000194F00.tik"]);
    let [(JobEnd::Failed(_), Some(id))] = ends(&state)[..] else { panic!("{:?}", ends(&state)) };
    undo::restore_job(&fs, &state, &console, id, None).unwrap();
    assert_eq!(console.ids(), [6]);
}

#[test]
fn a_list_that_fails_after_a_delete_keeps_every_copy_and_stops() {
    let console = Console {
        blind_after_delete: true,
        ..Console::with(&[], &[(BOUGHT, 6, 0), (BOUGHT, 7, 0), (GONE_UPDATE, 5, 0)])
    };
    let (fs, state) = card("blind", &Settings::default());
    let removed = remove(&console, &fs, &state, &[unused(BOUGHT, 6), unused(GONE_UPDATE, 5)]).unwrap();
    assert_eq!(removed, Removed { removed: 1, ..Removed::default() });
    assert_eq!(console.ids(), [5, 7]);
    assert_eq!(kept_ids(&fs, &state).len(), 2);
    assert!(matches!(ends(&state)[..], [(JobEnd::Failed(_), Some(_))]));
}

#[test]
fn ticket_copies_outlast_a_mods_sweep_many_changes_and_a_too_large_upload() {
    let console = Console::with(&[], &[(BOUGHT, 6, OWN)]);
    let (fs, state) = card("outlast", &Settings::default());
    remove(&console, &fs, &state, &[tied(BOUGHT, 6, OWN)]).unwrap();
    let folder = root("outlast").join("luma/titles/0004000000055D00");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::File::create(folder.join("romfs.bin")).unwrap().set_len((128 << 20) - 512).unwrap();
    crate::titles::mods::remove(&console, &fs, &state, &["/luma/titles/0004000000055D00".to_string()], true);
    assert_eq!(ticket_entries(&fs, &state), 1);
    for n in 0..undo::ENTRIES_MAX {
        let moved = undo::Item::moved(&format!("/a{n}.txt"), &format!("/b{n}.txt"), false);
        undo::note_moves(&fs, &state, vec![moved], None).unwrap();
    }
    assert_eq!(ticket_entries(&fs, &state), 1);
    let fs = fs.with_space(crate::platform::Space { free: 1 << 30, total: 32 << 30 });
    assert!(undo::Room::plan(&fs, &state, 3 << 30, 0).is_err());
    assert_eq!(ticket_entries(&fs, &state), 1);
}

#[test]
fn undo_over_the_same_ticket_still_there_takes_the_copy() {
    let console = Console::with(&[], &[(GONE, 4, 0)]);
    let (fs, state) = card("present", &Settings::default());
    remove(&console, &fs, &state, &[unused(GONE, 4)]).unwrap();
    console.hold(GONE, 4, signed(GONE, 4, 0));
    let [(_, Some(id))] = ends(&state)[..] else { panic!() };
    let restored = undo::restore_job(&fs, &state, &console, id, None).unwrap();
    assert_eq!((restored.placed.len(), restored.failed.len()), (1, 0));
    assert_eq!(console.ids(), [4]);
    assert!(undo::entries(&fs, &state).unwrap().is_empty());
}

#[test]
fn undo_over_a_different_ticket_with_the_same_id_keeps_both() {
    let console = Console::with(&[], &[(GONE, 4, 0)]);
    let (fs, state) = card("present-other", &Settings::default());
    remove(&console, &fs, &state, &[unused(GONE, 4)]).unwrap();
    let mut newer = signed(GONE, 4, 0);
    newer[SIGNATURE_BYTES + crate::titles::tickets::VERSION_AT] = 1;
    console.hold(GONE, 4, newer.clone());
    let [(_, Some(id))] = ends(&state)[..] else { panic!() };
    let restored = undo::restore_job(&fs, &state, &console, id, None).unwrap();
    let failures: Vec<Failure> = restored.failed.iter().map(|(_, fault)| fault.failure).collect();
    assert_eq!((restored.placed.len(), failures), (0, vec![Failure::TicketDiffers]));
    assert_eq!(console.tickets.locked().iter().map(|kept| kept.bytes.clone()).collect::<Vec<_>>(), [newer]);
    assert_eq!(kept_ids(&fs, &state), ["0004000000055D00.tik"]);
}

#[test]
fn undo_whose_install_does_not_take_keeps_the_copy() {
    let console = Console { drops_installs: true, ..Console::with(&[], &[(GONE, 4, 0)]) };
    let (fs, state) = card("not-taken", &Settings::default());
    remove(&console, &fs, &state, &[unused(GONE, 4)]).unwrap();
    let id = undo::entries(&fs, &state).unwrap()[0].id;
    let restored = undo::restore_job(&fs, &state, &console, id, None).unwrap();
    assert_eq!(
        restored.failed.iter().map(|(_, fault)| fault.failure).collect::<Vec<_>>(),
        [Failure::TicketNotInstalled]
    );
    assert_eq!(kept_ids(&fs, &state), ["0004000000055D00.tik"]);
}

#[test]
fn a_sweep_and_a_title_change_never_run_together() {
    let console = Console::with(&[], &[(GONE, 4, 0)]);
    let (fs, state) = card("apart", &Settings::default());
    let installing = state.begin(Job::new(Kind::Install, Subject::Name("game.cia".into())), 1, Reach::Anywhere);
    let refused = remove(&console, &fs, &state, &[unused(GONE, 4)]).unwrap_err();
    assert_eq!(Failure::carried(&refused), Some(Failure::TransfersRunning));
    drop(installing);
    let sweeping = state.begin(Job::new(Kind::Delete, Subject::UnusedTickets), 1, Reach::Anywhere);
    let part = crate::titles::Removal { id: ON_SD, media: Media::Sd, size: 1, name: "Game".into() };
    let refused = crate::titles::uninstall(&console, &state, "Game", &[part]).unwrap_err();
    assert_eq!(Failure::carried(&refused), Some(Failure::SweepRunning));
    drop(sweeping);
    assert_eq!(console.ids(), [4]);
    assert!(undo::entries(&fs, &state).unwrap().is_empty());
}

/// Fills the space with `count` ticket copies, as one entry.
fn fill(fs: &HostFs, state: &State, count: usize) {
    let items = (0..count).map(|_| undo::Item::ticket(BOUGHT, 4)).collect();
    let mut keeping = undo::Keeping::plan(fs, state, undo::limit_now(state), items).unwrap().unwrap();
    (0..count).for_each(|at| keeping.write(at, b"tick").unwrap());
    assert!(keeping.close(None).unwrap().is_some());
}

#[test]
fn past_the_copies_room_whole_titles_go_and_the_rest_wait() {
    let console = Console::with(&[], &[(GONE, 4, 0), (BOUGHT, 6, 0), (BOUGHT, 7, 0)]);
    let (fs, state) = card("room", &Settings::default());
    fill(&fs, &state, undo::TICKETS_MAX - 2);
    let chosen = [unused(GONE, 4), unused(BOUGHT, 6), unused(BOUGHT, 7)];
    assert_eq!(share(&console, &fs, &state, &chosen).unwrap(), Share { now: 1, later: 2 });
    let removed = remove(&console, &fs, &state, &chosen).unwrap();
    assert_eq!(removed, Removed { removed: 1, later: 2, ..Removed::default() });
    assert!(lines(&state).iter().any(|line| line == "KEEP 2 tickets for a later sweep"));
    assert_eq!(console.ids(), [6, 7]);
    // One copy fits now; the title needs two.
    let waiting = &chosen[1..];
    assert_eq!(share(&console, &fs, &state, waiting).unwrap(), Share { now: 0, later: 2 });
    let refused = remove(&console, &fs, &state, waiting).unwrap_err();
    assert_eq!(Failure::of_io(&refused), Failure::TicketCopiesFull);
    assert_eq!(console.ids(), [6, 7]);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn the_undo_list_is_read_while_a_removal_waits_for_the_keyboard() {
    let console = Console::with(&[], &[(BOUGHT, 6, OWN)]);
    let (fs, state) = card("under-keyboard", &Settings::default());
    let (fs, state) = (&fs, &state);
    let ((tells, told), (lists, listed)) = (channel(), channel());
    thread::scope(|scope| {
        let open = state.open_keyboard();
        assert!(open.is_some(), "nothing writes");
        let console = &console;
        scope.spawn(move || tells.send(remove(console, fs, state, &[tied(BOUGHT, 6, OWN)])).unwrap());
        assert!(is_silent(&told), "it removed under the keyboard");
        scope.spawn(move || lists.send(undo::entries(fs, state)).unwrap());
        let entries = listed.recv_timeout(PATIENCE).expect("the list waits for the keyboard").unwrap();
        assert!(entries.is_empty() && console.ids() == [6], "nothing is planned yet");
        drop(open);
        assert_eq!(told.recv_timeout(PATIENCE).unwrap().unwrap().removed, 1);
    });
    assert_eq!(undo::entries(fs, state).unwrap().len(), 1);
}
