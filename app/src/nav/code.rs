//! The QR code link, kept alive while it shows.

use std::time::{Duration, Instant};

use server::state::{Note, SignInLink};

use super::Nav;
use crate::app::App;
use crate::period::QR_LINK_LEFT_LEAST;

pub(super) struct Code {
    /// The address the link was made for.
    url: String,
    link: SignInLink,
    /// Seconds left at the last look; none without a ticket.
    seconds: Option<u64>,
}

/// Whole seconds `link`'s ticket has left, rounded up.
fn seconds_left(app: &App, link: &SignInLink, now: Instant) -> Option<u64> {
    let life = link.life()?;
    let left = app.state.link_left(link, now).unwrap_or_default().min(life.after());
    Some(left.as_secs() + u64::from(left.subsec_nanos() > 0))
}

impl Code {
    /// A code for `url`, or the reason none exists.
    pub(super) fn open(app: &App, url: &str, now: Instant) -> Result<Code, Note> {
        if url.is_empty() || app.server.is_none() {
            return Err(Note::qr_needs_server());
        }
        let link = app.link(url, now).map_err(|_| Note::qr_no_random())?;
        let seconds = seconds_left(app, &link, now);
        Ok(Code { url: url.to_string(), link, seconds })
    }

    /// What the code spells.
    pub(super) fn address(&self) -> &str {
        self.link.address()
    }

    /// Seconds the ticket had left at the last look.
    pub(super) fn seconds(&self) -> Option<u64> {
        self.seconds
    }

    /// How long the link still signs a browser in.
    fn left(&self, app: &App, now: Instant) -> Option<Duration> {
        app.state.link_left(&self.link, now)
    }

    /// Whether its life is the set one, with enough left.
    fn is_fresh(&self, app: &App, now: Instant) -> bool {
        let Some(life) = self.link.life() else { return self.left(app, now).is_some() };
        life == app.state.settings().link_life && self.left(app, now).is_some_and(|left| left >= QR_LINK_LEFT_LEAST)
    }

    /// This code, time counted, while fresh; else a new one.
    pub(super) fn kept(mut self, app: &App, url: &str, now: Instant) -> Result<Code, Note> {
        if self.url == url && self.is_fresh(app, now) {
            self.seconds = seconds_left(app, &self.link, now);
            return Ok(self);
        }
        Code::open(app, url, now)
    }
}

impl Nav {
    /// Once a second: renews the QR code's link when due.
    pub fn keep_code(&mut self, app: &App, url: &str) {
        let Some(code) = self.qr.take() else { return };
        match code.kept(app, url, Instant::now()) {
            Ok(kept) => self.qr = Some(kept),
            Err(note) => {
                app.state.log(note);
                app.state.end_links();
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpStream;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use server::config::{LinkLife, Settings};
    use server::host::HostSystem;
    use server::net::Server;
    use server::period::LINK_TICKET_LIFE;
    use ui::model::{Bottom, Key, QrCode, Top};

    use super::*;
    use crate::tests::{Bench, answered};

    const PIN: &str = "112233";
    const NAND_PIN: &str = "246810";

    /// A bench whose server listens, and its address.
    pub(in crate::nav) fn serving(name: &str, settings: &Settings) -> (Bench, String) {
        let mut bench = Bench::new(name, Some(settings));
        let app = &mut bench.app;
        let installer = app.installer().unwrap();
        let system = Arc::new(HostSystem::default());
        app.server = Some(Server::start(system, app.storages.clone(), app.state.clone(), installer, 0).unwrap());
        bench.view.status.ip = "192.168.1.20".to_string();
        bench.view.status.follow(&bench.app);
        let url = bench.view.status.url.clone();
        (bench, url)
    }

    pub(in crate::nav) fn pinned() -> Settings {
        Settings { is_debug: true, is_nand_on: true, ..answered() }
    }

    /// The top's seconds left, and the bottom's code.
    fn on_screen(bench: &mut Bench) -> (Option<u64>, QrCode) {
        let (top, bottom) = bench.screens();
        let Bottom::Qr(code) = bottom.body else { panic!("not the QR code screen") };
        (if let Top::Code(timer) = top.body { Some(timer.seconds) } else { None }, code)
    }

    /// The link the QR code screen shows.
    fn shown(bench: &mut Bench) -> String {
        on_screen(bench).1.link
    }

    #[test]
    fn the_qr_link_holds_a_ticket_and_neither_pin() {
        let (mut bench, url) = serving("qr-ticket", &pinned());
        bench.show_pin(PIN);
        bench.show_nand_pin(NAND_PIN);
        assert!(url.starts_with("http://192.168.1.20"));
        bench.press(Key::X);
        let link = shown(&mut bench);
        let ticket = link.strip_prefix(&format!("{url}/?ticket=")).unwrap();
        assert!(ticket.len() == 32 && ticket.bytes().all(|byte| byte.is_ascii_hexdigit()), "{link}");
        let others = [PIN, NAND_PIN, "pin"];
        assert!(others.iter().all(|word| !link.contains(word)), "{link}");
        // Whatever the app builds, the PIN stays out of it.
        let now = Instant::now();
        let built: Vec<String> = [url.as_str(), "http://192.168.1.20:8080", "http://kgb.local"]
            .iter()
            .filter_map(|url| bench.app.link(url, now).ok())
            .map(|link| link.address().to_string())
            .collect();
        assert_eq!(built.len(), 3);
        assert!(built.iter().all(|link| others.iter().all(|word| !link.contains(word))), "{built:?}");
        bench.press(Key::A);
        assert!(bench.nav.qr.is_none());
    }

    #[test]
    fn without_a_pin_the_qr_link_is_the_plain_address() {
        let (mut bench, url) = serving("qr-plain", &Settings { is_pin_enabled: false, ..pinned() });
        bench.press(Key::X);
        assert_eq!(shown(&mut bench), format!("{url}/"));
    }

    #[test]
    fn no_link_is_made_without_a_server_or_an_address_and_the_log_says_which() {
        let (mut bench, url) = serving("qr-none", &pinned());
        let now = Instant::now();
        assert!(Code::open(&bench.app, "", now).is_err() && Code::open(&bench.app, &url, now).is_ok());
        bench.press(Key::X);
        assert!(bench.nav.qr.is_some());
        bench.press(Key::A);
        bench.app.server = None;
        bench.press(Key::X);
        assert!(bench.nav.qr.is_none());
        assert_eq!(bench.logged(), "SHOW QR code: server stopped");
    }

    #[test]
    fn no_random_bytes_leave_no_link_and_the_log_says_so() {
        let (mut bench, url) = serving("qr-no-random", &pinned());
        bench.fake.is_secret_gone.store(true, Ordering::Relaxed);
        assert!(bench.app.link(&url, Instant::now()).is_err());
        bench.press(Key::X);
        assert!(bench.nav.qr.is_none());
        assert_eq!(bench.logged(), "SHOW QR code: no random bytes");
        // An open screen ends and says so too.
        bench.fake.is_secret_gone.store(false, Ordering::Relaxed);
        bench.press(Key::X);
        let link = bench.nav.qr.as_ref().unwrap().link.clone();
        bench.fake.is_secret_gone.store(true, Ordering::Relaxed);
        bench.nav.keep_code(&bench.app, "http://192.168.1.99");
        assert!(bench.nav.qr.is_none());
        assert_eq!(bench.logged(), "SHOW QR code: no random bytes");
        assert_eq!(bench.app.state.link_left(&link, Instant::now()), None);
    }

    #[test]
    fn a_link_is_made_anew_before_its_ticket_ends() {
        let (bench, url) = serving("qr-renew", &pinned());
        let t0 = Instant::now();
        let code = Code::open(&bench.app, &url, t0).unwrap();
        assert_eq!(code.left(&bench.app, t0), Some(LINK_TICKET_LIFE));
        let apart = |secs| t0 + Duration::from_secs(secs);
        let kept = code.kept(&bench.app, &url, apart(100)).unwrap();
        assert_eq!(kept.left(&bench.app, apart(100)), Some(LINK_TICKET_LIFE.saturating_sub(Duration::from_secs(100))));
        let renewed = kept.kept(&bench.app, &url, apart(171)).unwrap();
        assert_eq!(renewed.left(&bench.app, apart(171)), Some(LINK_TICKET_LIFE));
        // A link that ended is replaced too.
        let after = renewed.kept(&bench.app, &url, apart(171) + LINK_TICKET_LIFE).unwrap();
        assert_eq!(after.left(&bench.app, apart(171) + LINK_TICKET_LIFE), Some(LINK_TICKET_LIFE));
    }

    #[test]
    fn a_link_is_renewed_with_ten_seconds_left_at_one_three_and_fifteen_minutes() {
        for (name, life) in
            [("qr-one", LinkLife::ALL[0]), ("qr-three", LinkLife::ALL[2]), ("qr-fifteen", LinkLife::ALL[5])]
        {
            let (bench, url) = serving(name, &Settings { link_life: life, ..pinned() });
            let t0 = Instant::now();
            let code = Code::open(&bench.app, &url, t0).unwrap();
            assert_eq!(code.left(&bench.app, t0), Some(life.after()));
            // At the least left it stays; a second later, renewed.
            let edge = t0 + life.after().saturating_sub(QR_LINK_LEFT_LEAST);
            let kept = code.kept(&bench.app, &url, edge).unwrap();
            assert_eq!(kept.left(&bench.app, edge), Some(QR_LINK_LEFT_LEAST), "{life:?}");
            assert_eq!(kept.seconds(), Some(10));
            let later = edge + Duration::from_secs(1);
            let renewed = kept.kept(&bench.app, &url, later).unwrap();
            assert_eq!(renewed.left(&bench.app, later), Some(life.after()), "{life:?}");
            assert_eq!(renewed.seconds(), Some(life.after().as_secs()));
        }
        assert!(LinkLife::ALL.iter().all(|life| life.after() > QR_LINK_LEFT_LEAST));
    }

    #[test]
    fn the_timer_falls_a_second_at_a_time_and_starts_again_when_the_code_is_renewed() {
        let (bench, url) = serving("qr-timer", &pinned());
        let (t0, life) = (Instant::now(), LINK_TICKET_LIFE.as_secs());
        let mut code = Code::open(&bench.app, &url, t0).unwrap();
        assert_eq!(code.seconds(), Some(life));
        let mut seen = vec![code.seconds().unwrap()];
        for second in 1..=3 * life {
            code = code.kept(&bench.app, &url, t0 + Duration::from_secs(second)).unwrap();
            seen.push(code.seconds().unwrap());
        }
        // Down one a second to ten, then the whole life.
        let run = |from: u64| (10..=from).rev().collect::<Vec<u64>>();
        assert_eq!(seen[..=170], run(life)[..]);
        assert_eq!(seen[171], life);
        assert!(seen.iter().all(|seconds| (10..=life).contains(seconds)));
        assert!(seen.windows(2).all(|pair| pair[1] == pair[0] - 1 || pair[1] == life));
        // A part of a second counts as a whole one.
        let part = Code::open(&bench.app, &url, t0).unwrap();
        let half = part.kept(&bench.app, &url, t0 + Duration::from_millis(500)).unwrap();
        assert_eq!(half.seconds(), Some(life));
        let one_and_half = half.kept(&bench.app, &url, t0 + Duration::from_millis(1500)).unwrap();
        assert_eq!(one_and_half.seconds(), Some(life - 1));
        // A ticket past its end counts zero, not below.
        assert_eq!(seconds_left(&bench.app, &one_and_half.link, t0 + LINK_TICKET_LIFE * 2), Some(0));
    }

    #[test]
    fn a_phone_scanning_at_eleven_seconds_opens_the_link_eight_seconds_later() {
        let (bench, url) = serving("qr-scan", &pinned());
        let t0 = Instant::now();
        let apart = |secs| t0 + Duration::from_secs(secs);
        let code = Code::open(&bench.app, &url, t0).unwrap();
        // The phone scans while 0:11 shows.
        let scanned = code.kept(&bench.app, &url, apart(169)).unwrap();
        assert_eq!(scanned.seconds(), Some(11));
        let phone = scanned.link.clone();
        // The screen shows 0:10, then a new code.
        let ten = scanned.kept(&bench.app, &url, apart(170)).unwrap();
        assert_eq!(ten.seconds(), Some(10));
        bench.fake.secret_twist.store(1, Ordering::Relaxed);
        let renewed = ten.kept(&bench.app, &url, apart(171)).unwrap();
        assert_eq!((renewed.seconds(), renewed.address() == phone.address()), (Some(180), false));
        // Eight seconds on, the old ticket has three left.
        assert_eq!(bench.app.state.link_left(&phone, apart(177)), Some(Duration::from_secs(3)));
        assert!(opened_by_a_phone(&bench, phone.address()).contains("303"));
        // A phone that waits eleven seconds is too late.
        assert_eq!(bench.app.state.link_left(&phone, apart(180)), None);
    }

    #[test]
    fn a_showing_code_is_renewed_at_once_when_the_setting_changes() {
        let (bench, url) = serving("qr-change", &pinned());
        let now = Instant::now();
        let mut code = Code::open(&bench.app, &url, now).unwrap();
        assert_eq!(code.seconds(), Some(180));
        // Unchanged, the code keeps what time it has left.
        let soon = now + Duration::from_secs(10);
        code = code.kept(&bench.app, &url, soon).unwrap();
        assert_eq!(code.left(&bench.app, soon), Some(LINK_TICKET_LIFE.saturating_sub(Duration::from_secs(10))));
        for (twist, life) in [(1, LinkLife::ALL[0]), (2, LinkLife::ALL[5]), (3, LinkLife::default())] {
            bench.fake.secret_twist.store(twist, Ordering::Relaxed);
            bench.app.update_settings(|settings| settings.link_life = life);
            code = code.kept(&bench.app, &url, soon).unwrap();
            assert_eq!(
                (code.seconds(), code.left(&bench.app, soon)),
                (Some(life.after().as_secs()), Some(life.after()))
            );
        }
    }

    #[test]
    fn a_link_made_after_a_change_lives_the_new_time() {
        let (bench, url) = serving("qr-next", &pinned());
        let now = Instant::now();
        let first = Code::open(&bench.app, &url, now).unwrap();
        bench.fake.secret_twist.store(1, Ordering::Relaxed);
        bench.app.update_settings(|settings| settings.link_life = LinkLife::ALL[3]);
        let next = Code::open(&bench.app, &url, now).unwrap();
        assert_eq!(next.left(&bench.app, now), Some(Duration::from_mins(5)));
        // The first keeps its three minutes.
        assert_eq!(first.left(&bench.app, now), Some(LINK_TICKET_LIFE));
        assert_eq!(first.left(&bench.app, now + LINK_TICKET_LIFE), None);
    }

    #[test]
    fn a_new_address_or_signing_every_browser_out_makes_a_new_link() {
        let (bench, url) = serving("qr-moves", &pinned());
        let now = Instant::now();
        let code = Code::open(&bench.app, &url, now).unwrap();
        let moved = code.kept(&bench.app, "http://192.168.1.99", now).unwrap();
        assert!(moved.address().starts_with("http://192.168.1.99/?ticket="));
        bench.app.state.sign_out_all();
        assert_eq!(moved.left(&bench.app, now), None);
        let fresh = moved.kept(&bench.app, "http://192.168.1.99", now).unwrap();
        assert_eq!(fresh.left(&bench.app, now), Some(LINK_TICKET_LIFE));
        bench.app.update_settings(|settings| settings.is_pin_enabled = false);
        let plain = fresh.kept(&bench.app, "http://192.168.1.99", now).unwrap();
        assert_eq!(plain.address(), "http://192.168.1.99/");
    }

    #[test]
    fn the_screen_keeps_a_fresh_code_and_closes_when_none_can_be_made() {
        let (mut bench, url) = serving("qr-tick", &pinned());
        bench.press(Key::X);
        let first = shown(&mut bench);
        bench.nav.keep_code(&bench.app, &url);
        assert_eq!(shown(&mut bench), first);
        let before = bench.nav.pace(&bench.app, &bench.view);
        bench.nav.keep_code(&bench.app, "http://192.168.1.99");
        assert_ne!(shown(&mut bench), first);
        assert_ne!(bench.nav.pace(&bench.app, &bench.view), before);
        bench.app.server = None;
        bench.nav.keep_code(&bench.app, &url);
        assert!(bench.nav.qr.is_none());
    }

    /// Opens the link as a phone does.
    pub(in crate::nav) fn opened_by_a_phone(bench: &Bench, link: &str) -> String {
        let port = bench.app.server.as_ref().unwrap().port();
        let asked = format!("/?{}", link.split_once("/?").unwrap().1);
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let head = format!("GET {asked} HTTP/1.1\r\nHost: localhost\r\nAccept: text/html\r\nConnection: close\r\n\r\n");
        stream.write_all(head.as_bytes()).unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        line.trim_end().to_string()
    }

    #[test]
    fn the_top_screen_carries_the_seconds_left_and_a_plain_address_leaves_home() {
        let (mut bench, _) = serving("qr-seconds", &Settings { link_life: LinkLife::ALL[4], ..pinned() });
        bench.press(Key::X);
        assert_eq!(on_screen(&mut bench).0, Some(600));
        bench.press(Key::B);
        bench.app.update_settings(|settings| settings.link_life = LinkLife::ALL[0]);
        bench.press(Key::X);
        assert_eq!(on_screen(&mut bench).0, Some(60));
        bench.press(Key::B);
        bench.app.update_settings(|settings| settings.is_pin_enabled = false);
        bench.press(Key::X);
        let (timer, code) = on_screen(&mut bench);
        assert_eq!((timer, code.link.contains("ticket")), (None, false));
        assert!(matches!(bench.screens().0.body, Top::Home(_)));
    }

    #[test]
    fn the_screens_are_built_again_only_when_the_second_changes() {
        let (mut bench, url) = serving("qr-pace", &pinned());
        bench.press(Key::X);
        let t0 = Instant::now();
        bench.nav.qr = Some(Code::open(&bench.app, &url, t0).unwrap());
        let pace = |bench: &Bench| bench.nav.pace(&bench.app, &bench.view);
        let first = pace(&bench);
        let count = |bench: &mut Bench, millis| {
            let code = bench.nav.qr.take().unwrap();
            bench.nav.qr = Some(code.kept(&bench.app, &url, t0 + Duration::from_millis(millis)).unwrap());
        };
        // The same seconds show within a second.
        count(&mut bench, 400);
        assert_eq!(pace(&bench), first);
        count(&mut bench, 1000);
        assert_ne!(pace(&bench), first);
        let second = pace(&bench);
        count(&mut bench, 1900);
        assert_eq!(pace(&bench), second);
    }

    #[test]
    fn dark_screens_neither_close_the_code_nor_stop_its_renewal() {
        let (mut bench, url) = serving("qr-dark", &pinned());
        bench.press(Key::X);
        let first = shown(&mut bench);
        bench.nav.tick(&bench.app, false);
        bench.nav.keep_code(&bench.app, &url);
        assert_eq!(shown(&mut bench), first);
        // Renewed in the dark, with the whole life.
        let code = bench.nav.qr.take().unwrap();
        let later = Instant::now() + LINK_TICKET_LIFE;
        let renewed = code.kept(&bench.app, &url, later).unwrap();
        assert_eq!(renewed.left(&bench.app, later), Some(LINK_TICKET_LIFE));
    }

    #[test]
    fn the_screen_makes_a_new_link_once_a_phone_used_its_ticket() {
        let (mut bench, url) = serving("qr-used", &pinned());
        bench.press(Key::X);
        let first = shown(&mut bench);
        assert!(opened_by_a_phone(&bench, &first).contains("303"));
        // Used, the link no longer signs anyone in.
        assert!(opened_by_a_phone(&bench, &first).contains("401"));
        let before = bench.nav.pace(&bench.app, &bench.view);
        bench.fake.secret_twist.store(1, Ordering::Relaxed);
        bench.nav.keep_code(&bench.app, &url);
        let second = shown(&mut bench);
        assert_ne!(second, first);
        assert_ne!(bench.nav.pace(&bench.app, &bench.view), before);
        // The screen stays up for a second phone.
        assert!(opened_by_a_phone(&bench, &second).contains("303"));
    }

    #[test]
    fn closing_the_screen_ends_every_ticket_it_made() {
        let (mut bench, url) = serving("qr-close", &pinned());
        bench.press(Key::X);
        let first = bench.nav.qr.as_ref().unwrap().link.clone();
        bench.fake.secret_twist.store(1, Ordering::Relaxed);
        bench.nav.keep_code(&bench.app, "http://192.168.1.99");
        let second = bench.nav.qr.as_ref().unwrap().link.clone();
        assert_ne!(first.address(), second.address());
        let state = bench.app.state.clone();
        let left = |link: &SignInLink| state.link_left(link, Instant::now());
        assert!(left(&first).is_some() && left(&second).is_some());
        bench.press(Key::B);
        assert!(bench.nav.qr.is_none());
        assert_eq!((left(&first), left(&second)), (None, None));
        assert!(opened_by_a_phone(&bench, first.address()).contains("401"));
        // The next screen starts from nothing.
        bench.press(Key::X);
        let next = bench.nav.qr.as_ref().unwrap().link.clone();
        assert!(left(&next).is_some() && next.address().starts_with(&url));
    }
}
