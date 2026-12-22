//! What a console's downloads find.

use std::io::{self, Read};

use server::failure::Failure;
use server::homebrew::fetch::{FetchError, Trust};
use server::homebrew::response::Target;
use server::lock::LockExt;

use super::Fake;
use crate::platform::{Body, Download};

/// Bodies a site serves, by address.
pub type Served = Vec<(String, Vec<u8>)>;
/// Hears the address of each body as it starts.
pub type Watch = Box<dyn Fn(&str) + Send>;

/// Downloads from the fake's site, or no network.
pub(super) struct Site<'a>(pub(super) &'a Fake, pub(super) Trust);

impl Download for Site<'_> {
    fn get(&mut self, url: &str, sink: &mut dyn FnMut(&mut dyn Read) -> Body) -> Result<Body, FetchError> {
        self.0.asked.locked().push(url.to_string());
        self.0.trusted.locked().push(self.1);
        let site = self.0.site.as_ref().ok_or(FetchError::NoNetwork)?;
        let (_, body) = site
            .iter()
            .find(|(at, _)| at == url)
            .ok_or_else(|| FetchError::Status(404, Target::parse(url).map(|target| target.host)))?;
        if let Some(during) = self.0.during.locked().as_ref() {
            during(url);
        }
        if self.0.cut.as_deref() == Some(url) {
            return Ok(sink(&mut body[..body.len() / 2].chain(Closing)));
        }
        Ok(sink(&mut body.as_slice()))
    }
}

/// A connection that closes before its body ends.
struct Closing;

impl Read for Closing {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(Failure::ConnectionClosed.io(io::ErrorKind::UnexpectedEof))
    }
}
