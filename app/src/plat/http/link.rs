//! A link's two tries: TLS 1.3, then TLS 1.2.

use std::net::Ipv4Addr;

use server::homebrew::fetch::{FetchError, Trust};
use server::homebrew::response::Target;
use server::lock::LockExt;
use server::net::anchors::carried;
use server::net::dns::Names;
use server::net::https::{Tried, open};
use server::net::tls12::{Dial, Modern, Suite, Talk};
use server::net::waits::Watch;
use server::platform::Sockets;
use server::state::Note;

use super::Notes;
use super::plain::Plain;
use super::random::ConsoleRandom;
use super::socket::Socket;

/// The console's side of one link hop.
pub struct Linked<'a, 'n> {
    pub sockets: &'a dyn Sockets,
    pub names: &'n mut Names<'a>,
    pub target: &'n Target,
    /// The host as the Log shows it.
    pub named: &'n str,
    pub watch: &'a Watch<'a>,
    pub random: ConsoleRandom<'a>,
    pub notes: Option<&'a Notes>,
}

impl<'a> Dial for Linked<'a, '_> {
    type Socket = Plain<'a>;
    type Random = ConsoleRandom<'a>;

    fn modern<T>(&mut self, talk: &mut Talk<'_, T>) -> Modern<T> {
        let socket = match Socket::connect(self.sockets, self.names, self.target, self.watch) {
            Ok(socket) => socket,
            Err(error) => return Modern::Ended(Err(error)),
        };
        let peer = socket.peer();
        let mut random = ConsoleRandom::new(self.random.ps());
        let host = &self.target.host;
        let (tried, _) = open(socket, host, Trust::Unchecked, carried(), &mut random, |mut stream| talk(&mut stream));
        match tried {
            Tried::Ended(ended) => Modern::Ended(ended),
            Tried::Refused(refusal) => Modern::Refused { refusal, peer },
        }
    }

    fn redial(&mut self, peer: Ipv4Addr) -> Result<Plain<'a>, FetchError> {
        Socket::dial(self.sockets, peer, self.target.port, self.watch).map(Plain)
    }

    fn random(&mut self) -> &mut ConsoleRandom<'a> {
        &mut self.random
    }

    fn agreed(&mut self, suite: Suite) {
        if let Some(notes) = self.notes {
            notes.locked().push(Note::https_request(self.named, &format!("TLS 1.2, {}", suite.name())));
        }
    }
}
