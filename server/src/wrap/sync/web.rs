//! Concrete HTTPS streaming `CoreFetcher` over `platform::Internet`.

use std::io::{self, Read};
use std::net::Ipv4Addr;

use super::url::{validate_core_url, validate_redirect_url};
use super::{CoreFetcher, SyncError};
use crate::failure::Failure;
use crate::homebrew::fetch::FetchError;
use crate::install::link::Own;
use crate::net::waits::{LINK_HEAD_TIMEOUT, SLOW_BYTES, SLOW_TIMEOUT, Watch};
use crate::platform::{Answer, Internet, STATUS_OK, Said, System, Trust};
use crate::wrap::install::StopRef;

/// Heap buffer size used while streaming HTTP bodies.
pub const STREAM_CHUNK_BYTES: usize = 4 * 1024;
const MAX_REDIRECTS: usize = 5;

/// Concrete body sink avoiding indirect closure dispatch.
enum BodyTarget<'a> {
    Small { max_bytes: usize, out: &'a mut Vec<u8> },
    Stream { max_bytes: u64, writer: &'a mut dyn io::Write, written: &'a mut u64 },
}

impl BodyTarget<'_> {
    #[inline(never)]
    fn consume(&mut self, length: Option<u64>, body: &mut dyn Read, stop: StopRef<'_>) -> Result<(), SyncError> {
        let max_bytes = match self {
            BodyTarget::Small { max_bytes, .. } => *max_bytes as u64,
            BodyTarget::Stream { max_bytes, .. } => *max_bytes,
        };
        if length.is_some_and(|len| len > max_bytes) {
            return Err(SyncError::TooLarge);
        }
        let chunk_len = match self {
            BodyTarget::Small { max_bytes, out } => {
                let reserve = length.map_or(0, |len| (len as usize).min(*max_bytes));
                out.clear();
                out.try_reserve_exact(reserve).map_err(|_| SyncError::Io(Failure::Failed))?;
                STREAM_CHUNK_BYTES.min(max_bytes.saturating_add(1))
            }
            BodyTarget::Stream { .. } => STREAM_CHUNK_BYTES,
        };
        let mut chunk = vec![0u8; chunk_len];
        let mut total = 0u64;
        loop {
            if stop.is_stopped() {
                return Err(SyncError::Cancelled);
            }
            let remaining = max_bytes - total;
            let cap = usize::try_from(remaining.saturating_add(1)).map_or(chunk.len(), |left| left.min(chunk.len()));
            let count = match body.read(&mut chunk[..cap]) {
                Ok(0) => break,
                Ok(count) => count,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(map_transport_err(&err, stop)),
            };
            if count as u64 > remaining {
                return Err(SyncError::TooLarge);
            }
            match self {
                BodyTarget::Small { out, .. } => out.extend_from_slice(&chunk[..count]),
                BodyTarget::Stream { writer, .. } => {
                    writer.write_all(&chunk[..count]).map_err(|err| map_writer_err(&err))?;
                }
            }
            total += count as u64;
        }
        if stop.is_stopped() {
            return Err(SyncError::Cancelled);
        }
        if let BodyTarget::Stream { writer, written, .. } = self {
            writer.flush().map_err(|err| map_writer_err(&err))?;
            **written = total;
        }
        Ok(())
    }
}

/// Streaming HTTPS core fetcher backed by `platform::Internet`.
pub struct WebCoreFetcher<'a> {
    internet: &'a dyn Internet,
    own_ip: Option<Ipv4Addr>,
}

impl<'a> WebCoreFetcher<'a> {
    /// Creates a strict HTTPS fetcher backed by `system`.
    pub fn new(system: &'a dyn System) -> WebCoreFetcher<'a> {
        WebCoreFetcher::with_internet(system, system.cached_ip())
    }

    /// Creates a strict HTTPS fetcher over `internet`.
    pub fn with_internet(internet: &'a dyn Internet, own_ip: Option<Ipv4Addr>) -> WebCoreFetcher<'a> {
        WebCoreFetcher { internet, own_ip }
    }

    #[inline(never)]
    #[optimize(size)]
    fn fetch_body(&self, url: &str, stop: StopRef<'_>, target: &mut BodyTarget<'_>) -> Result<(), SyncError> {
        let own = Own { ip: self.own_ip, name: None };
        let stop_fn = stop_check(stop);
        let mut current = url.to_string();
        for hop in 0..=MAX_REDIRECTS {
            if stop.is_stopped() {
                return Err(SyncError::Cancelled);
            }
            let address =
                if hop == 0 { validate_core_url(&current, &own)? } else { validate_redirect_url(&current, &own)? };
            let watch = Watch::new(&stop_fn, LINK_HEAD_TIMEOUT).paced(SLOW_TIMEOUT, SLOW_BYTES);
            let mut moved: Option<String> = None;
            let mut taken: Option<Result<(), SyncError>> = None;
            let asked = self.internet.link(&current, Trust::Public, None, &watch, &mut |answer| {
                match answer {
                    Answer::Moved(location) => moved = Some(location),
                    Answer::Body { length, body, said } => {
                        taken = Some(check_response(&said).and_then(|()| target.consume(length, body, stop)));
                    }
                }
                Ok(0)
            });
            if let Some(Err(err)) = taken {
                return Err(err);
            }
            if let Err(err) = asked {
                return Err(map_transport_err(&err, stop));
            }
            if let Some(Ok(())) = taken {
                return Ok(());
            }
            let location = moved.ok_or(SyncError::Network(Failure::InvalidReply))?;
            if location.is_empty() || location.bytes().any(|byte| byte.is_ascii_control()) {
                return Err(SyncError::InvalidUrl);
            }
            current = address.follow(&location);
        }
        Err(SyncError::Network(Failure::TooManyRedirects))
    }
}

fn check_response(said: &Said) -> Result<(), SyncError> {
    if said.status != STATUS_OK {
        return Err(SyncError::HttpStatus(u32::from(said.status)));
    }
    let is_identity = said.encoding.as_deref().is_none_or(|coding| coding.eq_ignore_ascii_case("identity"));
    if !is_identity || said.is_doubled {
        return Err(SyncError::Network(Failure::InvalidReply));
    }
    Ok(())
}

fn map_writer_err(err: &io::Error) -> SyncError {
    match Failure::of_io(err) {
        Failure::Cancelled => SyncError::Cancelled,
        Failure::ReplyTooLarge | Failure::TooLarge => SyncError::TooLarge,
        Failure::StorageFull | Failure::SdFull => SyncError::Io(Failure::SdFull),
        fail => SyncError::Io(fail),
    }
}

fn stop_check(stop: StopRef<'_>) -> impl Fn() -> bool + Sync + '_ {
    move || stop.is_stopped()
}

#[inline(never)]
#[optimize(size)]
fn map_transport_err(err: &io::Error, stop: StopRef<'_>) -> SyncError {
    if stop.is_stopped() {
        return SyncError::Cancelled;
    }
    match FetchError::of_io(err) {
        FetchError::Status(code, _) => SyncError::HttpStatus(code),
        FetchError::Lost(fault) if fault.failure == Failure::Cancelled => SyncError::Cancelled,
        FetchError::Insecure(_) | FetchError::Console => SyncError::InvalidUrl,
        other => SyncError::Network(other.fault().failure),
    }
}

impl CoreFetcher for WebCoreFetcher<'_> {
    #[optimize(size)]
    fn fetch_small(&self, url: &str, max_bytes: usize, stop: StopRef<'_>) -> Result<Vec<u8>, SyncError> {
        let mut collected = Vec::new();
        let mut target = BodyTarget::Small { max_bytes, out: &mut collected };
        self.fetch_body(url, stop, &mut target)?;
        Ok(collected)
    }

    #[optimize(size)]
    fn stream_to_writer(
        &self,
        url: &str,
        max_bytes: u64,
        writer: &mut dyn io::Write,
        stop: StopRef<'_>,
    ) -> Result<u64, SyncError> {
        let mut written = 0u64;
        let mut target = BodyTarget::Stream { max_bytes, writer, written: &mut written };
        self.fetch_body(url, stop, &mut target)?;
        Ok(written)
    }
}
