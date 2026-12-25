//! Slow sites: a deadline for each head, and Cancel.

use super::*;
use crate::net::waits::{Deadline, LINK_HEAD_TIMEOUT};
use crate::tests::waiting::{wait_some, wait_until};

/// A byte so rare that only a cancel ends waiting.
const NEVER: Duration = Duration::from_secs(3600);

/// The row listed for `name`, once it is.
fn row(rig: &Rig, name: &str) -> Arc<Transfer> {
    let is_named = |row: &Arc<Transfer>| row.job().subject == Subject::Name(name.into());
    wait_some(|| rig.state.transfers().into_iter().find(is_named), "the link's row")
}

/// Waits until `link` was asked.
fn asked(rig: &Rig, link: &str) {
    wait_until(|| rig.system.sites.asked().iter().any(|seen| seen == link), "the link was never asked");
}

/// Cancels `name` while its site holds it; it ends.
fn cancelled_while_held(rig: &Rig, link: &str, name: &str) {
    asked(rig, link);
    let held = row(rig, name);
    assert_eq!((held.job().kind, held.phase()), (Kind::Install, Phase::Running), "a fetched link is active");
    assert!(rig.state.cancel(held.id()));
    let is_listed = || rig.state.transfers().iter().any(|row| row.id() == held.id());
    wait_until(|| !is_listed(), "the cancelled link's end");
}

#[test]
fn a_cancel_ends_a_link_whose_site_drips_its_head_or_handshake() {
    let rig = rig("dripped");
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", cia(TITLE).len()).into_bytes();
    let (dripped, handshake, next) =
        (format!("{SITE}/dripped.cia"), format!("{SITE}/tls.cia"), format!("{SITE}/next.cia"));
    rig.serve(&dripped, Site::Dripped { wire: [head, cia(TITLE)].concat(), every: NEVER });
    rig.serve(&handshake, Site::Handshake { every: NEVER });
    rig.body(&next, &cia(TITLE), None);
    rig.installer.install_links(&format!("{dripped}\n{handshake}\n{next}")).unwrap();
    for (link, name) in [(&dripped, "dripped.cia"), (&handshake, "tls.cia")] {
        cancelled_while_held(&rig, link, name);
    }
    rig.settle();
    assert_eq!(rig.failure("dripped.cia"), Some(Failure::Cancelled));
    assert_eq!(rig.failure("tls.cia"), Some(Failure::Cancelled));
    assert_eq!(rig.failure("next.cia"), None);
    assert!(!rig.state.is_writing(), "restarts wait no more");
}

#[test]
fn a_cancel_ends_a_body_its_site_holds() {
    let rig = rig("held");
    let go = Arc::new(AtomicBool::new(false));
    let link = format!("{SITE}/held.3dsx");
    rig.serve(&link, Site::Paused { bytes: program(64 * 1024), at: 0x1000, go });
    rig.installer.install_links(&link).unwrap();
    cancelled_while_held(&rig, &link, "held.3dsx");
    assert_eq!(rig.failure("held.3dsx"), Some(Failure::Cancelled));
    assert!(!rig.exists("/3ds/held.3dsx") && !rig.exists("/3ds/held.3dsx.kgb-part"));
}

#[test]
fn each_hop_starts_with_the_whole_head_deadline() {
    let rig = rig("heads");
    rig.serve(&format!("{SITE}/a"), Site::Moved("/b".into()));
    rig.serve(&format!("{SITE}/b"), Site::Moved("/c.cia".into()));
    rig.body(&format!("{SITE}/c.cia"), &cia(TITLE), None);
    let began = Instant::now();
    rig.send(&format!("{SITE}/a"));
    assert_eq!(rig.failure("a"), None);
    let heads = rig.system.sites.heads();
    assert_eq!(heads.len(), 3);
    // Each hop is asked after the one before it.
    let mut before = began;
    for (asked, head) in heads {
        assert!(head >= Deadline::at(before + LINK_HEAD_TIMEOUT), "a part of the time was gone");
        assert!(head <= Deadline::at(asked + LINK_HEAD_TIMEOUT));
        before = asked;
    }
}
