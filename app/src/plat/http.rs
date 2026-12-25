//! HTTPS over TLS 1.3, and TLS 1.2 for some links.

mod link;
mod plain;
mod random;
mod socket;

use std::io::{self, Read};
use std::net::Ipv4Addr;
use std::sync::atomic::Ordering;
use std::time::Duration;

use ctru::services::ps::Ps;
use server::homebrew::fetch::{FetchError, Trust};
use server::homebrew::response::{Target, ask_link};
use server::install::link::{Address, is_console_ip, shown_host};
use server::lock::LockExt;
use server::message::Level;
use server::net::anchors::carried;
use server::net::dns::Names;
use server::net::https::{self, CLIENT, Reach, agent};
use server::net::tls12::{Duplex, hop};
use server::net::tls13::Anchors;
use server::net::waits::{LINK_HEAD_TIMEOUT, LOOKUP_TIMEOUT, SLOW_BYTES, SLOW_TIMEOUT, Watch, never};
use server::platform::{Answer, Rest, Sockets};
use server::state::Note;

use super::{Notes, Plat, dns_servers};
use crate::platform::{Body, Download};
use link::Linked;
use plain::Plain;
use random::ConsoleRandom;
use socket::Socket;

/// Downloads for one job; each host is looked up once.
pub struct Client<'a> {
    sockets: &'a dyn Sockets,
    names: Names<'a>,
    ps: Option<&'a Ps>,
    notes: &'a Notes,
    /// Whether verbose lines are wanted.
    is_verbose: bool,
}

impl<'a> Client<'a> {
    pub fn new(plat: &'a Plat) -> Client<'a> {
        let is_verbose = plat.is_verbose.load(Ordering::Relaxed);
        let names = Names::new(plat, dns_servers(), LOOKUP_TIMEOUT);
        Client { sockets: plat, names, ps: plat.ps.as_ref(), notes: &plat.notes, is_verbose }
    }

    /// GETs `url`, its body into `sink`, until `stop` says so.
    pub fn get<T>(
        &mut self,
        url: &str,
        trust: Trust,
        stop: &dyn Fn() -> bool,
        sink: impl FnOnce(&mut dyn Read) -> T,
    ) -> Result<T, FetchError> {
        let watch = Watch::new(stop, LINK_HEAD_TIMEOUT).paced(SLOW_TIMEOUT, SLOW_BYTES);
        https::get(self, url, trust, &watch, sink)
    }

    /// Times a handshake to `url`'s host, checked as `trust` asks.
    pub fn handshake(&mut self, url: &str, trust: Trust) -> Result<Duration, FetchError> {
        https::shake(self, url, trust, &Watch::new(&never, LINK_HEAD_TIMEOUT))
    }

    /// GETs a link once; redirects come back.
    pub fn link(
        &mut self,
        url: &str,
        trust: Trust,
        own: Option<Ipv4Addr>,
        rest: Option<&Rest>,
        watch: &'a Watch<'a>,
        take: &mut dyn FnMut(Answer<'_>) -> io::Result<u64>,
    ) -> Result<io::Result<u64>, FetchError> {
        let address = Address::parse(url).map_err(|failure| FetchError::Lost(failure.into()))?;
        let found = self.names.addresses(&address.host, watch).map_err(FetchError::Unresolved)?;
        if found.iter().any(|ip| is_console_ip(*ip, own)) {
            return Err(FetchError::Console);
        }
        let target = Target { host: address.host.clone(), port: address.port, path: address.path.clone() };
        let request = address.request(&agent(), rest);
        let named = shown_host(url).unwrap_or_default();
        if trust != Trust::Unchecked {
            if !address.is_secure {
                return Err(FetchError::Insecure(url.into()));
            }
            self.note(Note::https_request(&named, CLIENT));
            return https::checked(self, &target, &named, trust, watch, |stream| {
                ask_link(stream, url, &request, watch, take)
            });
        }
        // Other links check no certificate, as in FBI's remote install.
        if !address.is_secure {
            let socket = Socket::connect(self.sockets, &mut self.names, &target, watch)?;
            return ask_link(Plain(socket), url, &request, watch, take);
        }
        self.note(Note::https_request(&named, CLIENT));
        let random = ConsoleRandom::new(self.ps.ok_or(FetchError::Refused)?);
        let (sockets, notes) = (self.sockets, self.is_verbose.then_some(self.notes));
        let mut linked =
            Linked { sockets, names: &mut self.names, target: &target, named: &named, watch, random, notes };
        let mut asked = |stream: &mut dyn Duplex| ask_link(stream, url, &request, watch, take);
        hop(&mut linked, watch, &target.host, &mut asked)
    }
}

impl<'a> Reach for Client<'a> {
    type Socket<'w>
        = Socket<'w>
    where
        Self: 'w;
    type Random = ConsoleRandom<'a>;

    fn random(&mut self) -> Result<ConsoleRandom<'a>, FetchError> {
        Ok(ConsoleRandom::new(self.ps.ok_or(FetchError::Refused)?))
    }

    fn connect<'w>(&mut self, target: &Target, watch: &'w Watch<'w>) -> Result<Socket<'w>, FetchError>
    where
        Self: 'w,
    {
        Socket::connect(self.sockets, &mut self.names, target, watch)
    }

    fn anchors(&self) -> Anchors<'_> {
        carried()
    }

    fn note(&mut self, note: Note) {
        if self.is_verbose || note.message.level() != Level::Verbose {
            self.notes.locked().push(note);
        }
    }
}

/// The client's downloads, every one checked as `trust` asks.
pub struct Downloads<'a> {
    pub client: Client<'a>,
    pub trust: Trust,
}

impl Download for Downloads<'_> {
    fn get(
        &mut self,
        url: &str,
        stop: &dyn Fn() -> bool,
        sink: &mut dyn FnMut(&mut dyn Read) -> Body,
    ) -> Result<Body, FetchError> {
        self.client.get(url, self.trust, stop, sink)
    }
}
