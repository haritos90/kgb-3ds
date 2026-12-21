//! Waiting links have a bound, however many requests come.

use super::*;

/// Links in each request of the loop.
const EACH: usize = 9;

#[test]
fn waiting_links_stay_within_their_bound_over_many_requests() {
    let rig = rig("bound");
    let held = format!("{SITE}/held.3dsx");
    let go = Arc::new(AtomicBool::new(false));
    rig.serve(&held, Site::Paused { bytes: program(64 * 1024), at: 0x1000, go });
    rig.installer.install_links(&held).unwrap();
    let mut accepted = vec![held.clone()];
    for request in 0..40 {
        let links: Vec<String> = (0..EACH).map(|n| format!("{SITE}/{request}/{n}.cia")).collect();
        match rig.installer.install_links(&links.join("\n")) {
            Ok(verdicts) => {
                assert!(verdicts.iter().all(|verdict| verdict.refused.is_none()));
                accepted.push(links.join("\n"));
            }
            Err(fault) => assert_eq!(fault.failure, Failure::LinksWaiting, "request {request}"),
        }
        assert!(rig.state.transfers().len() <= MOST_LINKS, "request {request}");
    }
    let queued = 1 + EACH * (accepted.len() - 1);
    assert!(queued <= MOST_LINKS && queued + EACH > MOST_LINKS, "{queued} links queued");
    let room = MOST_LINKS - queued;
    let last: Vec<String> = (0..room).map(|n| format!("{SITE}/last/{n}.cia")).collect();
    rig.installer.install_links(&last.join("\n")).unwrap();
    let over = rig.installer.install_links(&format!("{SITE}/over.cia")).err().map(|fault| fault.failure);
    assert_eq!(over, Some(Failure::LinksWaiting));
    assert_eq!(rig.state.transfers().len(), MOST_LINKS);
    assert_eq!(rig.installer.last_links(), Some(format!("{}\n", last.join("\n"))), "a refusal keeps nothing");
    let queues = log_lines(&rig.state).into_iter().filter(|line| line.starts_with("QUEUE")).count();
    assert_eq!(queues, accepted.len() + 1, "one line for each accepted request");
    rig.state.cancel_all();
    rig.settle();
    rig.installer.install_links(&format!("{SITE}/after.cia")).unwrap();
}

#[test]
fn a_request_names_its_first_link_and_how_many_more() {
    let rig = rig("named");
    let links: Vec<String> = (0..3).map(|n| format!("{SITE}/files/{n}.cia")).collect();
    rig.send(&format!("{}\nftp://example.com/x", links.join("\n")));
    rig.send(&format!("{SITE}/solo.cia"));
    let queues: Vec<String> = log_lines(&rig.state).into_iter().filter(|line| line.starts_with("QUEUE")).collect();
    assert_eq!(queues, [format!("QUEUE {SITE}/files/0.cia and 2 more"), format!("QUEUE {SITE}/solo.cia")]);
}
