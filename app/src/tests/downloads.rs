//! What a console's downloads find.

use std::io::{self, Read};
use std::sync::Arc;

use server::failure::{Failure, Fault};
use server::homebrew::fetch::{FetchError, Trust};
use server::homebrew::response::Target;
use server::lock::LockExt;

use super::Fake;
use crate::platform::{Body, Download};

/// Bodies a site serves, by address.
pub type Served = Vec<(String, Vec<u8>)>;
/// Hears the address of each body as it starts.
pub type Watch = Arc<dyn Fn(&str) + Send + Sync>;

impl Fake {
    /// The site has `served` from now on.
    pub fn serve(&self, served: Served) {
        *self.site.locked() = Some(served);
    }
}

/// Downloads from the fake's site, or no network; heeds `stop`.
pub(super) struct Site<'a>(pub(super) &'a Fake, pub(super) Trust);

impl Download for Site<'_> {
    fn get(
        &mut self,
        url: &str,
        stop: &dyn Fn() -> bool,
        sink: &mut dyn FnMut(&mut dyn Read) -> Body,
    ) -> Result<Body, FetchError> {
        self.0.asked.locked().push(url.to_string());
        self.0.trusted.locked().push(self.1);
        let site = self.0.site.locked().clone().ok_or(FetchError::NoNetwork)?;
        let (_, body) = site
            .iter()
            .find(|(at, _)| at == url)
            .ok_or_else(|| FetchError::Status(404, Target::parse(url).map(|target| target.host)))?;
        // Cloned, so that a held one holds no other download.
        let during = self.0.during.locked().clone();
        if let Some(during) = during {
            during(url);
        }
        if stop() {
            return Err(FetchError::Lost(Fault::cancelled()));
        }
        if self.0.cut.as_deref() == Some(url) {
            return Ok(sink(&mut Stopped { body: body[..body.len() / 2].chain(Closing), stop }));
        }
        Ok(sink(&mut Stopped { body: body.as_slice(), stop }))
    }
}

/// A body that ends once `stop` says so.
struct Stopped<'a, R> {
    body: R,
    stop: &'a dyn Fn() -> bool,
}

impl<R: Read> Read for Stopped<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if (self.stop)() { Err(io::Error::other(FetchError::Lost(Fault::cancelled()))) } else { self.body.read(buffer) }
    }
}

/// A connection that closes before its body ends.
struct Closing;

impl Read for Closing {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(Failure::ConnectionClosed.io(io::ErrorKind::UnexpectedEof))
    }
}
