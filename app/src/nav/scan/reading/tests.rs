//! The reader: what it tells, which polarity, when it yields.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ui::qr::{NoCode, Polarity, Refusal};

use super::{Cadence, Exchange, Seen, holds_links, keeps_going, read};
use crate::period::SCAN_PATIENCE;
use crate::platform::{PIXELS, Picture};

const MOMENT: Duration = Duration::from_millis(1);
/// Long enough for a reader thread on a busy machine.
const PATIENT: Duration = Duration::from_secs(20);

#[test]
fn every_kind_of_no_code_has_its_hint_and_a_dropped_read_none() {
    assert_eq!(Seen::of(NoCode::NotFound), Some(Seen::NotFound));
    assert_eq!(Seen::of(NoCode::Unfit), Some(Seen::NotFound));
    assert_eq!(Seen::of(NoCode::Unreadable), Some(Seen::Unreadable));
    assert_eq!(Seen::of(NoCode::Refused(Refusal::Kanji)), Some(Seen::Refused));
    assert_eq!(Seen::of(NoCode::Stopped), None);
}

#[test]
fn only_texts_whose_every_line_is_a_web_link_hold_links() {
    let links = [
        "http://192.168.1.20/lantern-quest.cia",
        "HTTPS://files.example.com/a.cia",
        "  https://files.example.com/a.cia\r\n\nhttp://192.168.1.31/b.3dsx  \n",
    ];
    assert!(links.into_iter().all(holds_links));
    let others = [
        "",
        " \n ",
        "WIFI:S:Home;T:WPA;P:secret;;",
        "Meet at the north gate at noon",
        "ftp://files.example.com/lantern-quest.cia",
        "files.example.com/lantern-quest.cia",
        "httpx://files.example.com/a.cia",
        "http:/files.example.com/a.cia",
        "https://files.example.com/a.cia\nlantern-quest.cia",
        "мир http://files.example.com/a.cia",
    ];
    assert!(!others.into_iter().any(holds_links));
}

#[test]
fn a_code_of_no_links_keeps_its_hint_through_blurred_reads() {
    let exchange = Exchange::default();
    exchange.tell(Polarity::DarkOnLight, Err(Seen::NoLink));
    exchange.tell(Polarity::LightOnDark, Err(Seen::NotFound));
    exchange.tell(Polarity::DarkOnLight, Err(Seen::Unreadable));
    assert_eq!(exchange.hint(), Some(Seen::NoLink));
    // The code left the view: the hint follows.
    exchange.tell(Polarity::DarkOnLight, Err(Seen::NotFound));
    assert_eq!(exchange.hint(), Some(Seen::NotFound));
}

#[test]
fn the_polarity_alternates_after_each_finished_read() {
    let mut cadence = Cadence::default();
    let order: Vec<Polarity> = (0..4)
        .map(|_| {
            let polarity = cadence.polarity();
            cadence.finished();
            polarity
        })
        .collect();
    let (dark, light) = (Polarity::DarkOnLight, Polarity::LightOnDark);
    assert_eq!(order, [dark, light, dark, light]);
}

#[test]
fn a_read_gives_way_only_to_a_newer_picture_after_its_patience() {
    assert!(keeps_going(false, false, 100 * SCAN_PATIENCE));
    assert!(keeps_going(false, true, SCAN_PATIENCE.saturating_sub(MOMENT)));
    assert!(!keeps_going(false, true, SCAN_PATIENCE));
    assert!(!keeps_going(true, false, Duration::ZERO));
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn the_reader_thread_tells_each_read_and_ends_on_leaving() {
    let exchange = Arc::new(Exchange::default());
    let reader = exchange.clone();
    let thread = std::thread::spawn(move || read(&reader));
    exchange.offer(Picture { seq: 1, pixels: vec![0xFFFF; PIXELS].into() });
    let began = Instant::now();
    while exchange.reads() == 0 && began.elapsed() < PATIENT {
        std::thread::yield_now();
    }
    assert_eq!(exchange.hint(), Some(Seen::NotFound));
    exchange.leave();
    thread.join().unwrap();
    assert_eq!(Arc::strong_count(&exchange), 1);
}
