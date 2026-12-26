use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr};
use std::time::Instant;

use super::*;
use crate::config::Settings;
use crate::period::HELD_UPLOAD_GRACE;
use crate::tests::joined;
use crate::tests::waiting::{LONG, PATIENCE, at_once};

const PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));
const OTHER_PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 21));

#[test]
fn uploading_within_matches_any_spelling_of_a_claimed_path() {
    let state = State::new(Settings::default());
    let _ascii = state.claim("/d/Notes.txt", None, false).unwrap();
    let _wide = state.claim("/d/Stra\u{df}e.txt", None, false).unwrap();
    for path in ["/d/Notes.txt", "/d/NOTES.TXT", "/D/notes.txt", "/d", "/D", "/d/STRASSE.TXT"] {
        assert!(state.is_uploading_within(path), "{path}");
    }
    assert!(!state.is_uploading_within("/d/other.txt"));
    // Another spelling never takes over a held claim.
    assert!(state.claim("/d/NOTES.TXT", None, true).is_none());
    assert!(state.claim("/d/STRASSE.TXT", None, true).is_none());
    // Folder and child claims overlap each other.
    let _folder = state.claim("/held", None, false).unwrap();
    for path in ["/held/b.txt", "/HELD/sub/b.txt"] {
        assert!(state.is_uploading_within(path), "{path}");
        assert!(state.claim(path, None, false).is_none(), "{path}");
        assert!(state.claim(path, None, true).is_none(), "{path}");
    }
    assert!(!state.is_uploading_within("/held2/b.txt"));
    assert!(state.claim("/d", None, false).is_none());
    assert!(state.claim("/D", None, true).is_none());
}

#[test]
fn a_non_stream_claim_is_never_taken_over() {
    let state = State::new(Settings::default());
    let claim = state.claim("/d/Notes.txt", None, false).unwrap();
    assert!(at_once(|| state.claim_within("/d/Notes.txt", None, Some(LONG))).is_none());
    drop(claim);
    assert!(state.claim("/d/Notes.txt", None, true).is_some());
}

#[test]
fn a_token_is_drawn_while_nobody_waits_for_the_claims() {
    let state = State::new(Settings::default());
    let ask = |token| UploadAsk::Start { peer: PEER, token, is_ranged: true };
    let issue = || {
        assert!(state.claims.try_locked().is_some(), "the screens wait for the draw");
        "issued-1".into()
    };
    let claimed = state.claim_upload("/d/big.bin", None, ask(None), issue).unwrap();
    assert_eq!(claimed.tag, Some(UploadTag::Issued("issued-1".into())));
    let chosen = state.claim_upload("/d/other.bin", None, ask(Some("mine")), || panic!("it has a token")).unwrap();
    assert_eq!(chosen.tag, Some(UploadTag::Chosen("mine".into())));
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_stalled_writer_is_cut_and_its_path_taken() {
    let (state, (mut client, served)) = (State::new(Settings::default()), joined());
    client.set_read_timeout(Some(PATIENCE)).unwrap();
    let stalled = state.claim("/d/Notes.txt", Some(Arc::new(served)), false).unwrap();
    std::thread::scope(|scope| {
        let cut = scope.spawn(move || {
            let read = client.read(&mut [0]).ok();
            // Its request ends with the connection.
            drop(stalled);
            read
        });
        assert!(at_once(|| state.claim_within("/d/Notes.txt", None, Some(LONG))).is_some());
        assert_eq!(cut.join().unwrap(), Some(0));
    });
}

#[test]
fn a_copy_is_never_taken_over_by_an_upload() {
    let (state, (mut client, served)) = (State::new(Settings::default()), joined());
    client.set_nonblocking(true).unwrap();
    let asks = [
        UploadAsk::Start { peer: PEER, token: None, is_ranged: true },
        UploadAsk::Start { peer: PEER, token: Some("own"), is_ranged: true },
        UploadAsk::Resume { peer: PEER, total: 12, token: None },
        UploadAsk::Probe { peer: PEER, token: None, size: None },
        UploadAsk::Delete { peer: PEER, token: None },
    ];
    for stream in [None, Some(Arc::new(served))] {
        let _copy = state.claim("/dst", stream, false).unwrap();
        for ask in asks {
            assert!(!can_takeover(&state.claims.locked().writers[0], "/dst", &ask));
            assert_eq!(state.claim_upload("/dst", None, ask, String::new).err(), Some(ask.conflict()));
            // A takeover first cuts the holder's connection.
            assert_eq!(client.read(&mut [0]).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        }
    }
}

#[test]
fn a_root_claim_overlaps_card_paths_only() {
    let state = State::new(Settings::default());
    let file = state.claim("/d/Notes.txt", None, false).unwrap();
    assert!(state.is_uploading_within("/"));
    assert!(state.claim("/", None, false).is_none());
    drop(file);
    let install = state.claim("install/game.cia", None, false).unwrap();
    assert!(!state.is_uploading_within("/"));
    let _root = state.claim("/", None, false).unwrap();
    assert!(state.is_uploading_within("/a.txt"));
    assert!(state.claim("/a.txt", None, false).is_none());
    assert!(!state.is_uploading_within("install/other.cia"));
    assert!(state.claim("install/other.cia", None, false).is_some());
    drop(install);
}

#[test]
fn held_part_blocks_other_senders_and_spellings_until_released() {
    let state = State::new(Settings::default());
    let ask = UploadAsk::Start { peer: PEER, token: Some("tok-1"), is_ranged: true };
    let first = state.claim_upload("/d/Notes.txt", None, ask, || "gen".into()).unwrap();
    first.claim.hold_part(12, PEER, first.tag.clone().unwrap(), Some("/d/.Notes.txt.kgb-part".into()));
    drop(first);
    // Other token, no token and other spellings are refused.
    for (path, token) in [("/d/Notes.txt", Some("tok-2")), ("/d/Notes.txt", None), ("/d/NOTES.TXT", Some("tok-1"))] {
        let ask = UploadAsk::Start { peer: PEER, token, is_ranged: true };
        assert_eq!(state.claim_upload(path, None, ask, String::new).err(), Some(Failure::UploadInProgress));
        let resume = UploadAsk::Resume { peer: PEER, total: 12, token };
        assert_eq!(state.claim_upload(path, None, resume, String::new).err(), Some(Failure::UploadInProgress));
    }
    // Wrong total is a mismatch; matching token resumes and restarts.
    let wrong_total = UploadAsk::Resume { peer: PEER, total: 20, token: Some("tok-1") };
    assert_eq!(state.claim_upload("/d/Notes.txt", None, wrong_total, String::new).err(), Some(Failure::ResumeMismatch));
    let resume = UploadAsk::Resume { peer: PEER, total: 12, token: Some("tok-1") };
    assert!(state.claim_upload("/d/Notes.txt", None, resume, String::new).unwrap().has_held);
    let restart = UploadAsk::Start { peer: PEER, token: Some("tok-1"), is_ranged: true };
    assert!(state.claim_upload("/d/Notes.txt", None, restart, String::new).unwrap().is_restart);
    assert!(!state.has_held_part("/d/Notes.txt"));
}

#[test]
fn headerless_held_part_allows_same_peer_resume_and_refuses_others() {
    let state = State::new(Settings::default());
    let ask = UploadAsk::Start { peer: PEER, token: None, is_ranged: true };
    let first = state.claim_upload("/d/big.bin", None, ask, || "issued-1".into()).unwrap();
    first.claim.hold_part(12, PEER, first.tag.clone().unwrap(), Some("/d/.big.bin.kgb-part".into()));
    drop(first);
    // Headerless start at 0 is refused; issued token restarts.
    let again = UploadAsk::Start { peer: PEER, token: None, is_ranged: true };
    assert_eq!(state.claim_upload("/d/big.bin", None, again, String::new).err(), Some(Failure::UploadInProgress));
    // Another peer cannot resume or probe without the token.
    let other = UploadAsk::Resume { peer: OTHER_PEER, total: 12, token: None };
    assert_eq!(state.claim_upload("/d/big.bin", None, other, String::new).err(), Some(Failure::UploadInProgress));
    let probe = UploadAsk::Probe { peer: OTHER_PEER, token: None, size: None };
    assert_eq!(state.claim_upload("/d/big.bin", None, probe, String::new).err(), Some(Failure::UploadRunning));
    // Same peer resumes without header; issued token restarts from 0.
    let same = UploadAsk::Resume { peer: PEER, total: 12, token: None };
    assert!(state.claim_upload("/d/big.bin", None, same, String::new).unwrap().has_held);
    let restart = UploadAsk::Start { peer: OTHER_PEER, token: Some("issued-1"), is_ranged: true };
    assert!(state.claim_upload("/d/big.bin", None, restart, String::new).unwrap().is_restart);
}

#[test]
fn expiry_queues_abandoned_part_and_clears_it_on_next_claim() {
    let state = State::new(Settings::default());
    let now = Instant::now();
    {
        let mut claims = state.claims.locked();
        claims.parts.push(HeldPart {
            id: 1,
            path: "/d/old.bin".into(),
            total: 10,
            peer: PEER,
            tag: UploadTag::Issued("t".into()),
            file: Some("/d/.old.bin.kgb-part".into()),
            since: now,
        });
        claims.purge_expired(now + HELD_UPLOAD_GRACE);
    }
    let ask = UploadAsk::Start { peer: OTHER_PEER, token: None, is_ranged: true };
    let claimed = state.claim_upload("/d/OLD.BIN", None, ask, || "new".into()).unwrap();
    assert_eq!(claimed.expired_files, ["/d/.old.bin.kgb-part"]);
}

#[test]
fn slow_resume_past_grace_keeps_live_part() {
    let state = State::new(Settings::default());
    let ask = UploadAsk::Start { peer: PEER, token: Some("tok-1"), is_ranged: true };
    let first = state.claim_upload("/d/slow.bin", None, ask, String::new).unwrap();
    first.claim.hold_part(12, PEER, first.tag.clone().unwrap(), Some("/d/.slow.bin.kgb-part".into()));
    drop(first);

    // Chunk 2 streams past grace while holding its writer.
    let resume = UploadAsk::Resume { peer: PEER, total: 12, token: Some("tok-1") };
    let second = state.claim_upload("/d/slow.bin", None, resume, String::new).unwrap();
    assert!(second.has_held);
    {
        let mut claims = state.claims.locked();
        let future = claims.parts[0].since + HELD_UPLOAD_GRACE;
        claims.purge_expired(future);
        assert!(claims.abandoned.is_empty());
        assert_eq!(claims.parts.len(), 1);
    }
    second.claim.hold_part(12, PEER, second.tag.clone().unwrap(), Some("/d/.slow.bin.kgb-part".into()));
    drop(second);

    let third = state.claim_upload("/d/slow.bin", None, resume, String::new).unwrap();
    assert!(third.expired_files.is_empty());
}

#[test]
fn cancel_race_during_resume_keeps_live_part() {
    let state = State::new(Settings::default());
    let job = crate::state::Job::new(crate::state::Kind::Upload, crate::state::Subject::Path("/d/race.bin".into()));
    let ask = UploadAsk::Start { peer: PEER, token: Some("tok-1"), is_ranged: true };
    let first = state.claim_upload("/d/race.bin", None, ask, String::new).unwrap();
    let mut active = state.begin_from(PEER, job.clone(), 12, 0);
    let first_id = active.transfer.id();
    let lease = first.claim.hold_part(12, PEER, first.tag.clone().unwrap(), Some("/d/.race.bin.kgb-part".into()));
    active.bind_lease(lease);
    active.hold();
    drop(first);

    // Chunk 2 holds its active writer before calling resume_held.
    let resume = UploadAsk::Resume { peer: PEER, total: 12, token: Some("tok-1") };
    let second = state.claim_upload("/d/race.bin", None, resume, String::new).unwrap();
    assert!(state.cancel(first_id));
    assert!(state.take_abandoned_parts().is_empty());
    let mut next = state.begin_from(PEER, job, 12, 4);
    let lease2 = second.claim.hold_part(12, PEER, second.tag.clone().unwrap(), Some("/d/.race.bin.kgb-part".into()));
    next.bind_lease(lease2);
    next.hold();
    drop(second);

    let third = state.claim_upload("/d/race.bin", None, resume, String::new).unwrap();
    assert!(third.expired_files.is_empty());
}

#[test]
fn headerless_delete_cannot_drop_tokenized_held_part() {
    let state = State::new(Settings::default());
    let ask = UploadAsk::Start { peer: PEER, token: Some("secret-tok"), is_ranged: true };
    let first = state.claim_upload("/d/held.bin", None, ask, String::new).unwrap();
    first.claim.hold_part(12, PEER, first.tag.clone().unwrap(), Some("/d/.held.bin.kgb-part".into()));
    drop(first);

    for peer in [PEER, OTHER_PEER] {
        let del = UploadAsk::Delete { peer, token: None };
        assert_eq!(state.claim_upload("/d/held.bin", None, del, String::new).err(), Some(Failure::UploadRunning));
    }
    let del = UploadAsk::Delete { peer: OTHER_PEER, token: Some("secret-tok") };
    assert!(state.claim_upload("/d/held.bin", None, del, String::new).unwrap().has_held);
}

#[test]
fn held_parts_stay_bounded_and_no_removal_is_forgotten() {
    let state = State::new(Settings::default());
    for i in 0..200 {
        let path = format!("/d/f{i}.bin");
        let ask = UploadAsk::Start { peer: PEER, token: None, is_ranged: true };
        let claimed = state.claim_upload(&path, None, ask, || format!("t{i}")).unwrap();
        claimed.claim.hold_part(2, PEER, claimed.tag.clone().unwrap(), Some(format!("/d/.f{i}.bin.kgb-part")));
    }
    let held = Instant::now();
    let mut claims = state.claims.locked();
    assert!(claims.parts.len() <= 64, "unbounded held parts: {}", claims.parts.len());
    claims.purge_expired(held + HELD_UPLOAD_GRACE);
    assert!(claims.parts.is_empty());
    assert_eq!(claims.abandoned.len(), 200, "a part file is forgotten");
}

#[test]
fn roaming_token_reuses_held_transfer_without_orphaning() {
    let state = State::new(Settings::default());
    let job = crate::state::Job::new(crate::state::Kind::Upload, crate::state::Subject::Path("/d/roam.bin".into()));
    let ask = UploadAsk::Start { peer: PEER, token: Some("tok-roam"), is_ranged: true };
    let first = state.claim_upload("/d/roam.bin", None, ask, String::new).unwrap();
    let mut active = state.begin_from(PEER, job.clone(), 12, 0);
    let lease1 = first.claim.hold_part(12, PEER, first.tag.clone().unwrap(), Some("/d/.roam.bin.kgb-part".into()));
    active.bind_lease(lease1);
    active.hold();
    drop(first);

    let resume = UploadAsk::Resume { peer: OTHER_PEER, total: 12, token: Some("tok-roam") };
    let second = state.claim_upload("/d/roam.bin", None, resume, String::new).unwrap();
    assert!(second.has_held);
    let mut resumed =
        state.resume_held(&job, second.lease, OTHER_PEER, 12, 4).expect("reuses held transfer for roaming token");
    let lease2 =
        second.claim.hold_part(12, OTHER_PEER, second.tag.clone().unwrap(), Some("/d/.roam.bin.kgb-part".into()));
    resumed.bind_lease(lease2);
    resumed.hold();
    drop(second);
    assert_eq!(state.transfers().len(), 1);
    // An old lease release never drops the newer held part.
    state.abandon_part("/d/roam.bin", Some(lease1));
    assert!(state.has_held_part("/d/roam.bin"));
    // Non-stream claims cannot be taken over by ranged PUTs.
    let _edit = state.claim("/d/doc.txt", None, false).unwrap();
    for ask in [
        UploadAsk::Start { peer: PEER, token: Some("t"), is_ranged: true },
        UploadAsk::Resume { peer: PEER, total: 10, token: Some("t") },
        UploadAsk::Probe { peer: PEER, token: Some("t"), size: None },
        UploadAsk::Delete { peer: PEER, token: Some("t") },
    ] {
        assert!(state.claim_upload("/d/doc.txt", None, ask, String::new).is_err());
    }
}

#[test]
fn has_idle_abandoned_skips_busy_paths_and_purges_expired_parts() {
    let state = State::new(Settings::default());
    assert!(!state.has_idle_abandoned());

    // Abandoned part on a busy writer path stays hidden.
    let writer = state.claim("/d/busy.bin", None, false).unwrap();
    state.claims.locked().push_abandoned("/d/busy.bin".into(), "/d/.busy.bin.kgb-part".into());
    assert!(!state.has_idle_abandoned());
    drop(writer);
    assert!(state.has_idle_abandoned());
    assert_eq!(state.take_abandoned_parts().len(), 1);
    assert!(!state.has_idle_abandoned());

    // Held part blocks abandoned sibling until released.
    let ask = UploadAsk::Start { peer: PEER, token: Some("exp-tok"), is_ranged: true };
    let held = state.claim_upload("/d/exp.bin", None, ask, String::new).unwrap();
    let lease = held.claim.hold_part(12, PEER, held.tag.clone().unwrap(), Some("/d/.exp.bin.kgb-part".into()));
    drop(held);
    state.claims.locked().push_abandoned("/d/exp.bin".into(), "/d/.exp.old.kgb-part".into());
    assert!(!state.has_idle_abandoned());
    state.release_part_lease("/d/exp.bin", lease);
    assert!(state.has_idle_abandoned());
    assert_eq!(state.take_abandoned_parts().len(), 1);

    // Expired held part past grace is purged and reported.
    let ask = UploadAsk::Start { peer: PEER, token: Some("exp-tok-2"), is_ranged: true };
    let held = state.claim_upload("/d/stale.bin", None, ask, String::new).unwrap();
    held.claim.hold_part(12, PEER, held.tag.clone().unwrap(), Some("/d/.stale.bin.kgb-part".into()));
    drop(held);
    assert!(!state.has_idle_abandoned());
    state.claims.locked().parts[0].since = Instant::now().checked_sub(HELD_UPLOAD_GRACE).unwrap();
    assert!(state.has_idle_abandoned());
    assert_eq!(state.take_abandoned_parts().len(), 1);
}
