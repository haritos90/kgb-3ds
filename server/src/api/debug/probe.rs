//! The card's speed alone, and the console's own download.

use std::io::{self, Read};
use std::time::{Duration, Instant};

use super::{size, test};
use crate::card::{self, app_path, dirs};
use crate::ctx::Runtime;
use crate::failure::{Failure, Result};
use crate::homebrew::fetch::{FetchError, Trust};
use crate::http::{Connection, Reply, Request, Status};
use crate::json::Object;
use crate::net::anchors;
use crate::origin;
use crate::period::INTERNET_TEST_TIME;
use crate::platform::{Fs, Internet, Worker};
use crate::pump::{self, Handoff, Reader};
use crate::state::Note;
use crate::state::{JobEnd, Kind, Transfer};
use crate::undo::{self, Room};

/// Where the card test writes; removed after.
const CARD_FILE: &str = app_path!("/speed.tmp");
/// The largest card test.
const MAX_CARD_BYTES: u64 = 256 << 20;
/// What the internet test fetches unless asked otherwise.
const INTERNET_FILE: &str = "https://speed.cloudflare.com/__down?bytes=25000000";
/// The internet test ends after this much, or this long.
const MAX_INTERNET_BYTES: u64 = 64 << 20;
/// The only scheme the internet test fetches.
const SECURE_SCHEME: &str = "https://";
/// Shortest top-level domain of a public name.
const MIN_TOP_DOMAIN_CHARS: usize = 2;
/// Asks for the certificate check, and what it costs.
const CHECK_QUERY: &str = "check";
const CHECK_ON: &str = "on";

fn millis(time: Duration) -> u64 {
    time.as_millis() as u64
}

/// Bytes per second; zero for no time.
fn per_second(bytes: u64, time: Duration) -> u64 {
    let seconds = time.as_secs_f64();
    if seconds > 0.0 { (bytes as f64 / seconds) as u64 } else { 0 }
}

/// Writes `size` zeros in pooled blocks, as uploads do.
#[optimize(size)]
fn write_card(fs: &dyn Fs, room: &Room<'_>, transfer: &Transfer, block: &[u8], size: u64) -> io::Result<()> {
    card::ensure_dirs(fs, dirs::APP)?;
    let mut file = room.whole(fs, CARD_FILE, size)?;
    let mut left = size;
    while left > 0 {
        pump::stop_if_cancelled(transfer)?;
        let n = left.min(block.len() as u64) as usize;
        file.write(&block[..n])?;
        transfer.add(n);
        left -= n as u64;
    }
    file.finish()
}

/// Reads the test file back in whole blocks.
fn read_card(fs: &dyn Fs, transfer: &Transfer, block: &mut [u8], size: u64) -> io::Result<()> {
    let mut reader = Reader { file: fs.open(CARD_FILE)?, offset: 0, remaining: size };
    loop {
        pump::stop_if_cancelled(transfer)?;
        let n = reader.read(block)?;
        if n == 0 {
            return Ok(());
        }
        transfer.add(n);
    }
}

/// Writes `size` bytes to the card, reads them, removes them.
pub(crate) fn card(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    _: &str,
) -> Result<Reply<'static>> {
    let size = size(request, MAX_CARD_BYTES)?;
    let room = Room::free(runtime.card.as_ref(), &runtime.state, size, 1).map_err(undo::sd_full)?;
    let active = runtime.state.begin_from(connection.peer, test(Kind::CardTest), 2 * size, 0);
    let mut block = pump::Buffer::default();
    block.fill(0);
    let started = Instant::now();
    let written = write_card(runtime.card.as_ref(), &room, &active.transfer, &block, size).map(|()| started.elapsed());
    let read = written.and_then(|write| {
        let started = Instant::now();
        read_card(runtime.card.as_ref(), &active.transfer, &mut block, size).map(|()| (write, started.elapsed()))
    });
    if runtime.card.stat(CARD_FILE).is_ok() {
        runtime.state.log_err(runtime.card.remove_file(CARD_FILE), |cause| Note::remove_failed(CARD_FILE, cause));
    }
    let (write, read) = read?;
    active.end(JobEnd::Done);
    runtime.state.log(Note::test_card(size, per_second(size, write), per_second(size, read)));
    let body = Object::new().number("bytes", size).number("write_ms", millis(write)).number("read_ms", millis(read));
    Ok(Reply::json(Status::OK, body))
}

/// What the internet test measured.
struct Fetched {
    bytes: u64,
    /// Until the body began: lookup, connection, TLS and head.
    first: Duration,
    whole: Duration,
}

/// Reads and drops `body` until its end or the deadline.
fn discard(body: &mut dyn Read, transfer: &Transfer, deadline: Instant) -> io::Result<u64> {
    let mut block = pump::Buffer::default();
    let mut total = 0;
    while total < MAX_INTERNET_BYTES && Instant::now() < deadline {
        pump::stop_if_cancelled(transfer)?;
        let n = body.read(&mut block)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        transfer.add(n);
    }
    Ok(total)
}

fn fetch(system: &dyn Internet, url: &str, trust: Trust, transfer: &Transfer) -> io::Result<Fetched> {
    let started = Instant::now();
    let mut first = Duration::ZERO;
    let bytes = system.fetch(url, trust, &mut |body| {
        first = started.elapsed();
        discard(body, transfer, started + INTERNET_TEST_TIME)
    })?;
    Ok(Fetched { bytes, first, whole: started.elapsed() })
}

/// Handshake times with the certificate check off and on.
struct Handshakes {
    unchecked: Duration,
    /// With a search for the certificate's path.
    checked: Duration,
    /// Of the same chain again, without that search.
    repeated: Duration,
}

/// Times the handshakes, then downloads checked; a refusal ends it.
fn measure(
    system: &dyn Internet,
    url: &str,
    is_checked: bool,
    // Makes the next check a first one.
    forget: impl FnOnce(),
    transfer: &Transfer,
) -> io::Result<(Fetched, Option<Handshakes>)> {
    if !is_checked {
        return Ok((fetch(system, url, Trust::Unchecked, transfer)?, None));
    }
    let unchecked = system.handshake(url, Trust::Unchecked)?;
    forget();
    let checked = system.handshake(url, Trust::Public)?;
    let repeated = system.handshake(url, Trust::Public)?;
    Ok((fetch(system, url, Trust::Public, transfer)?, Some(Handshakes { unchecked, checked, repeated })))
}

/// Whether `url` names a public host over HTTPS.
fn is_public(url: &str) -> bool {
    let Some(rest) = url.get(..SECURE_SCHEME.len()).filter(|scheme| scheme.eq_ignore_ascii_case(SECURE_SCHEME)) else {
        return false;
    };
    let authority = url[rest.len()..].split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let name = origin::name(authority);
    let name = name.strip_suffix('.').unwrap_or(name);
    let top = name.rsplit('.').next().unwrap_or_default();
    let is_top_named =
        top.len() >= MIN_TOP_DOMAIN_CHARS && top.bytes().all(|byte| byte.is_ascii_alphabetic() || byte == b'-');
    !authority.contains('@') && !origin::is_local(name) && is_top_named
}

/// Downloads a public file over the console's HTTPS client.
#[optimize(size)]
pub(crate) fn internet(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    _: &str,
) -> Result<Reply<'static>> {
    let url = request.query("url").map_or_else(|| INTERNET_FILE.to_string(), std::borrow::Cow::into_owned);
    if !is_public(&url) {
        return Err(Failure::InvalidRequest.into());
    }
    let is_checked = request.query(CHECK_QUERY).is_some_and(|value| value == CHECK_ON);
    let active = runtime.state.begin_from(connection.peer, test(Kind::Download), 0, 0);
    let (system, transfer, address) = (runtime.system.clone(), active.transfer.clone(), url.clone());
    let measured = Handoff::new();
    let (ended, closing) = (measured.clone(), measured.closing());
    // Its own thread: TLS needs a service-sized stack.
    let job = move || {
        let _closing = closing;
        let forget = || anchors::roots().forget_all();
        ended.put(measure(system.as_ref(), &address, is_checked, forget, &transfer));
    };
    runtime.system.spawn(Worker::SpeedTest, Box::new(job))?;
    let measured = measured.wait().ok_or(Failure::Failed)?;
    let (fetched, handshakes) = measured.map_err(|error| FetchError::of_io(&error).fault())?;
    active.end(JobEnd::Done);
    let rate = per_second(fetched.bytes, fetched.whole.saturating_sub(fetched.first));
    runtime.state.log(Note::test_internet(fetched.bytes, rate));
    let mut body = Object::new()
        .string("url", &url)
        .number("bytes", fetched.bytes)
        .number("first_ms", millis(fetched.first))
        .number("ms", millis(fetched.whole));
    if let Some(times) = handshakes {
        let unchecked = body.number("handshake_ms", millis(times.unchecked));
        let checked = unchecked.number("checked_handshake_ms", millis(times.checked));
        body = checked.number("repeated_handshake_ms", millis(times.repeated));
    }
    Ok(Reply::json(Status::OK, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_names_over_https_are_fetched() {
        for url in
            [INTERNET_FILE, "https://example.org/big", "HTTPS://Example.ORG.:443/x", "https://xn--bcher-kva.example"]
        {
            assert!(is_public(url), "{url}");
        }
        let refused = [
            "http://example.org/big",
            "https://192.168.1.1/",
            "https://[::1]/",
            "https://8.8.8.8/",
            "https://router/admin",
            "https://localhost/",
            "https://localhost./",
            "https://printer.local/",
            "https://0x7f.1/",
            "https://example.org@192.168.1.1/",
            "https:\\\\192.168.1.1",
            "file:///etc",
            "",
        ];
        for url in refused {
            assert!(!is_public(url), "{url}");
        }
    }

    /// Answers every ask, keeping what each was asked as.
    #[derive(Default)]
    struct Asked(std::sync::Mutex<Vec<(&'static str, Option<Trust>)>>);

    impl Internet for Asked {
        fn fetch(
            &self,
            _: &str,
            trust: Trust,
            read: &mut dyn FnMut(&mut dyn Read) -> io::Result<u64>,
        ) -> io::Result<u64> {
            self.0.lock().unwrap().push(("fetch", Some(trust)));
            read(&mut &b"body"[..])
        }

        fn handshake(&self, _: &str, trust: Trust) -> io::Result<Duration> {
            self.0.lock().unwrap().push(("handshake", Some(trust)));
            Ok(Duration::from_millis(1))
        }
    }

    #[test]
    fn the_check_times_a_first_and_a_repeated_handshake_then_downloads_checked() {
        let state = crate::state::State::new(crate::config::Settings::default());
        let transfer = state.unlisted(test(Kind::Download));
        let measured = |is_checked: bool| {
            let asked = Asked::default();
            let forget = || asked.0.lock().unwrap().push(("forget", None));
            let (fetched, handshakes) = measure(&asked, INTERNET_FILE, is_checked, forget, &transfer).unwrap();
            assert_eq!((fetched.bytes, handshakes.is_some()), (4, is_checked));
            asked.0.into_inner().unwrap()
        };
        let [unchecked, public] = [Trust::Unchecked, Trust::Public].map(Some);
        let wanted = [
            ("handshake", unchecked),
            ("forget", None),
            ("handshake", public),
            ("handshake", public),
            ("fetch", public),
        ];
        assert_eq!(measured(true), wanted);
        assert_eq!(measured(false), [("fetch", unchecked)]);
    }
}
