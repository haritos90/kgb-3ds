//! A link fetched in tries, each going on.

use std::io::Read;
use std::time::{Duration, Instant};

use super::address::Hop;
use super::going::Going;
use super::proof::{self, Decision, Proof};
use super::{Address, Incoming, MOST_LINK_BYTES, MOST_REDIRECTS, carried, logged, part};
use crate::failure::{Failure, Fault, Result};
use crate::homebrew::fetch::FetchError;
use crate::install::{Installed, Installer};
use crate::net::waits::{CANCEL_CHECK, LINK_HEAD_TIMEOUT, Watch};
use crate::period::RECONNECT_LONGEST_PAUSE;
use crate::platform::{Answer, Said, Trust};
use crate::pump::{self, Sink};
use crate::state::{Active, Note, Versions};

/// Tries in a row gaining nothing that end the job.
pub const MOST_IDLE_TRIES: u32 = 3;

/// How a try ended short of a whole file.
pub(super) enum Short {
    /// The network failed; a next try may go on.
    Dropped(Fault),
    /// The answer cannot join what is held.
    Unjoined,
    /// Nothing more is tried.
    Over(Fault),
}

impl From<Fault> for Short {
    fn from(fault: Fault) -> Short {
        Short::Over(fault)
    }
}

impl From<Failure> for Short {
    fn from(failure: Failure) -> Short {
        Short::Over(failure.into())
    }
}

/// Failures that may pass by themselves.
const PASSING: [Failure; 11] = [
    Failure::RequestTimeout,
    Failure::ConnectionClosed,
    Failure::ConnectFailed,
    Failure::HostNotFound,
    Failure::DnsRefused,
    Failure::NoDnsReply,
    Failure::NoWifi,
    Failure::NoDnsServer,
    Failure::SecureFailed,
    Failure::SiteAnswered,
    Failure::InvalidReply,
];

/// A request's failure, as a try's end.
fn failed(fault: Fault) -> Short {
    if PASSING.contains(&fault.failure) { Short::Dropped(fault) } else { Short::Over(fault) }
}

/// The link a job fetches, and its part's name.
pub(super) struct Try<'a> {
    pub link: &'a str,
    /// The link without credentials, query or fragment.
    pub shown: &'a str,
    pub name: &'a str,
    pub id: &'a str,
}

/// What an answer said beside its body.
pub(super) struct Heard<'a> {
    pub length: Option<u64>,
    pub said: &'a Said,
    /// What the request asked for, if a rest.
    pub asked: Option<&'a Proof>,
    /// The link as sent, before any redirect.
    pub from: &'a Address,
    pub host: &'a str,
    /// Where this answer came from, after any redirect.
    pub hop: Hop,
}

impl Installer {
    /// Fetches a link whole while tries gain, then lands it.
    #[optimize(size)]
    pub(super) fn fetch_link(
        &self,
        at: &Try<'_>,
        running: &mut Active,
        kept: &mut Option<String>,
    ) -> Result<Installed> {
        let mut going = self.take_up(at, running)?;
        let (mut idle, mut wait, mut dropped) = (0, self.reconnect_pause(), None);
        // Bytes lost and fetched again are no gain.
        let mut most = going.as_deref().map_or(0, Going::held);
        while !going.as_deref().is_some_and(Going::is_whole) {
            let short = match self.try_link(at, &mut going, running, kept) {
                Ok(()) => break,
                Err(short) => short,
            };
            let held = going.as_deref().map_or(0, Going::held);
            if held > most {
                (idle, wait, most) = (0, self.reconnect_pause(), held);
            } else {
                idle += 1;
            }
            let (fault, goes_on) = match short {
                Short::Over(fault) => (fault, false),
                Short::Dropped(fault) => {
                    let goes_on = going.as_ref().is_some_and(|going| going.proof().is_some());
                    (dropped.insert(fault).clone(), goes_on)
                }
                Short::Unjoined => {
                    let fault = dropped.clone().unwrap_or_else(|| Failure::InvalidReply.into());
                    // A stream cannot start again: it ends as it broke.
                    let goes_on = !going.as_deref().is_some_and(Going::is_stream);
                    if goes_on {
                        self.start_again(&mut going, at, running);
                    }
                    (fault, goes_on)
                }
            };
            if !goes_on || idle >= MOST_IDLE_TRIES || !self.pause(wait, running) {
                running.transfer.set_reconnecting(false);
                let fault = if running.transfer.is_cancelled() { Fault::cancelled() } else { fault };
                if let Some(going) = going {
                    self.end_short(going, &running.transfer, at.name, kept);
                }
                return Err(fault);
            }
            wait = (wait * 2).min(RECONNECT_LONGEST_PAUSE);
        }
        running.transfer.set_reconnecting(false);
        let going = going.ok_or_else(|| Fault::from(Failure::InvalidReply))?;
        self.complete(going, at, running, kept)
    }

    /// Waits `wait` before a next try; false once cancelled.
    fn pause(&self, wait: Duration, running: &Active) -> bool {
        running.transfer.set_reconnecting(true);
        let until = Instant::now() + wait;
        let is_stopped = || running.transfer.is_cancelled() || self.is_closing();
        while let Some(left) = until.checked_duration_since(Instant::now()).filter(|_| !is_stopped()) {
            std::thread::sleep(left.min(CANCEL_CHECK));
        }
        !is_stopped()
    }

    /// Releases `going`, keeping its part until replaced.
    fn start_again(&self, going: &mut Option<Box<Going>>, at: &Try<'_>, running: &mut Active) {
        let Some(mut kept) = going.take() else { return };
        if kept.validator.is_some()
            && let Sink::File(file) = &mut kept.sink
        {
            self.state.log_err(file.sync(), |cause| Note::save_failed(&part::record_path(at.id), cause));
        }
        drop(kept);
        self.fresh_row(at, running);
    }

    /// The job's row anew, its bytes counted from zero.
    fn fresh_row(&self, at: &Try<'_>, running: &mut Active) {
        let fresh = self.state.begin_install(None, at.name, 0, Versions::default());
        fresh.transfer.carry_cancel(&running.transfer);
        *running = fresh;
    }

    /// Asks once, following redirects, and writes what the answer allows.
    #[optimize(size)]
    fn try_link(
        &self,
        at: &Try<'_>,
        going: &mut Option<Box<Going>>,
        running: &mut Active,
        kept: &mut Option<String>,
    ) -> std::result::Result<(), Short> {
        let transfer = running.transfer.clone();
        let stop = || transfer.is_cancelled();
        let (own, from) = (self.own(), Address::parse(at.link)?);
        let asked = going.as_deref().and_then(Going::proof);
        let rest = asked.as_ref().and_then(Proof::rest);
        let mut url = at.link.to_string();
        for hop in 0..=MOST_REDIRECTS {
            pump::stop_if_cancelled(&transfer).map_err(Fault::from)?;
            if url.len() > MOST_LINK_BYTES {
                return Err(Failure::LinkTooLong.into());
            }
            // Later hops come from the site; the detail names them.
            let refuse = |failure: Failure| Fault { failure, detail: (hop > 0).then(|| logged(&url).into_owned()) };
            let address = Address::parse(&url).map_err(refuse)?;
            if address.is_console(&own) {
                return Err(refuse(Failure::LinkToConsole).into());
            }
            let watch = Watch::new(&stop, LINK_HEAD_TIMEOUT);
            let (mut moved, mut ended) = (None, None);
            let fetched = self.system.link(&url, Trust::Unchecked, rest.as_ref(), &watch, &mut |answer| {
                match answer {
                    Answer::Moved(location) => moved = Some(location),
                    Answer::Body { length, body, said } => {
                        let (asked, host) = (asked.as_ref(), address.host.as_str());
                        let heard = Heard { length, said: &said, asked, from: &from, host, hop: address.hop_digest() };
                        ended = Some(self.answered(at, &heard, body, going, running, kept));
                    }
                }
                Ok(0)
            });
            if let Some(ended) = ended {
                return ended;
            }
            fetched.map_err(|error| failed(Fault::from(carried(error))))?;
            let location = moved.ok_or_else(|| failed(Failure::InvalidReply.into()))?;
            url = address.follow(&location);
        }
        Err(Failure::TooManyRedirects.into())
    }

    /// Writes what one answer allows after what is held.
    #[optimize(size)]
    fn answered(
        &self,
        at: &Try<'_>,
        heard: &Heard<'_>,
        body: &mut dyn Read,
        going: &mut Option<Box<Going>>,
        running: &mut Active,
        kept: &mut Option<String>,
    ) -> std::result::Result<(), Short> {
        let transfer = running.transfer.clone();
        transfer.set_reconnecting(false);
        match proof::decide(heard.asked, heard.said, heard.length, &heard.hop) {
            Decision::Refuse => {
                let status = u32::from(heard.said.status);
                Err(Short::Over(FetchError::Status(status, Some(heard.host.into())).fault()))
            }
            Decision::Again => Err(Short::Unjoined),
            Decision::Start if going.as_deref().is_some_and(Going::is_stream) => Err(Short::Unjoined),
            Decision::Start => {
                // Keep the part until the answer proves a package.
                self.start_again(going, at, running);
                let mut incoming = Incoming::new(body, running.transfer.clone(), heard.length);
                let begun = self.begin(at, heard, &mut incoming, running, kept);
                let fresh =
                    begun.map_err(|fault| if incoming.dropped { Short::Dropped(fault) } else { fault.into() })?;
                if fresh.is_stream() {
                    part::remove(self.fs.as_ref(), at.id);
                }
                self.pump_on(going.insert(fresh), &mut incoming, running)
            }
            Decision::Continue => {
                let Some(going) = going.as_mut() else { return Err(Short::Unjoined) };
                let rest = going.length.map(|length| length.saturating_sub(going.held()));
                let mut incoming = Incoming::new(body, transfer, rest);
                self.pump_on(going, &mut incoming, running)
            }
        }
    }

    /// Pumps a body into `going`; says how it ended.
    fn pump_on(
        &self,
        going: &mut Going,
        incoming: &mut Incoming<'_>,
        running: &Active,
    ) -> std::result::Result<(), Short> {
        match self.pump_into(going, incoming, running) {
            Ok(()) => {
                let held = going.held();
                going.length.get_or_insert(held);
                Ok(())
            }
            Err(_) if running.transfer.is_cancelled() => Err(Short::Over(Fault::cancelled())),
            Err(error) if incoming.dropped && !going.tally.has_broken() && !matches!(going.sink, Sink::Lost) => {
                Err(Short::Dropped(error.into()))
            }
            Err(error) => Err(Short::Over(error.into())),
        }
    }
}
