//! Error enum for core template cache and sync operations.

use std::{fmt, io};

use crate::failure::Failure;

/// Failure returned by core template cache or sync operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncError {
    InvalidPath,
    InvalidUrl,
    Cancelled,
    NeedsNewConsole,
    CoreMissing,
    BadSignature,
    InvalidManifest,
    Rollback,
    TooLarge,
    HashMismatch,
    KctMismatch,
    HttpStatus(u32),
    Network(Failure),
    Io(Failure),
}

impl SyncError {
    /// Maps this sync error to its table-backed `Failure`.
    pub fn failure(self) -> Failure {
        match self {
            SyncError::InvalidPath => Failure::InvalidPath,
            SyncError::InvalidUrl => Failure::LinkInvalid,
            SyncError::Cancelled => Failure::Cancelled,
            SyncError::NeedsNewConsole => Failure::NeedsNewConsole,
            SyncError::CoreMissing => Failure::CoreMissing,
            SyncError::BadSignature => Failure::PublishedSignatureWrong,
            SyncError::InvalidManifest => Failure::PublishedUnreadable,
            SyncError::Rollback => Failure::ListOlder,
            SyncError::TooLarge => Failure::ReplyTooLarge,
            SyncError::HashMismatch => Failure::HashMismatch,
            SyncError::KctMismatch => Failure::InvalidData,
            SyncError::HttpStatus(404 | 410) => Failure::SiteMissing,
            SyncError::HttpStatus(_) => Failure::SiteAnswered,
            SyncError::Network(fail) | SyncError::Io(fail) => fail,
        }
    }
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.failure().key())
    }
}

impl std::error::Error for SyncError {}

pub(crate) fn io_err(err: &io::Error) -> SyncError {
    SyncError::Io(Failure::of_io(err))
}

pub(crate) fn io_fail<T>(res: io::Result<T>) -> Result<T, SyncError> {
    res.map_err(|err| io_err(&err))
}
