//! Slow sites: a deadline for each head, and Cancel.

use super::*;
use crate::net::waits::{CANCEL_CHECK, LINK_HEAD_TIMEOUT};

/// The most a cancel may take to end a link.
const CANCEL_HEARD: Duration = Duration::from_secs(2);
/// A byte so rare that only a cancel ends waiting.
const NEVER: Duration = Duration::from_secs(3600);

/// The row listed for `name`, once it is.
fn row(rig: &Rig, name: &str) -> Arc<Transfer> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let rows = rig.state.transfers();
        if let Some(found) = rows.into_iter().find(|row| row.job().subject == Subject::Name(name.into())) {
            return found;
        }
        assert!(Instant::now() < deadline, "{name} never listed");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Waits until `link` was asked.
fn asked(rig: &Rig, link: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !rig.system.sites.asked().iter().any(|seen| seen == link) {
        assert!(Instant::now() < deadline, "{link} never asked");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Cancels `name` while its site holds it; returns how long.
fn cancelled_while_held(rig: &Rig, link: &str, name: &str) -> Duration {
    asked(rig, link);
    let held = row(rig, name);
    assert_eq!((held.job().kind, held.phase()), (Kind::Install, Phase::Running), "a fetched link is active");
    assert!(rig.state.cancel(held.id()));
    let started = Instant::now();
    while rig.state.transfers().iter().any(|row| row.id() == held.id()) {
        assert!(started.elapsed() < Duration::from_secs(30), "{name} never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
    started.elapsed()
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
        assert!(cancelled_while_held(&rig, link, name) < CANCEL_HEARD, "{name}");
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
    assert!(cancelled_while_held(&rig, &link, "held.3dsx") < CANCEL_HEARD);
    assert_eq!(rig.failure("held.3dsx"), Some(Failure::Cancelled));
    assert!(!rig.exists("/3ds/held.3dsx") && !rig.exists("/3ds/held.3dsx.kgb-part"));
}

#[test]
fn each_hop_starts_with_the_whole_head_deadline() {
    let rig = rig("heads");
    rig.serve(&format!("{SITE}/a"), Site::Moved("/b".into()));
    rig.serve(&format!("{SITE}/b"), Site::Moved("/c.cia".into()));
    rig.body(&format!("{SITE}/c.cia"), &cia(TITLE), None);
    rig.send(&format!("{SITE}/a"));
    assert_eq!(rig.failure("a"), None);
    let heads = rig.system.sites.heads();
    assert_eq!(heads.len(), 3);
    assert!(
        heads.iter().all(|left| *left <= LINK_HEAD_TIMEOUT && *left + CANCEL_HEARD > LINK_HEAD_TIMEOUT),
        "{heads:?}"
    );
    assert!(CANCEL_CHECK < CANCEL_HEARD);
}
