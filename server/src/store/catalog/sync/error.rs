//! Structured error type for verified catalog sync operations.

use std::error::Error;
use std::fmt;
use std::io;

use super::super::super::extras::ExtrasError;
use crate::failure::{Failure, Fault};
use crate::homebrew::fetch::FetchError;

/// Why a verified store catalog sync step failed.
#[derive(Debug)]
pub enum SyncError {
    InvalidInput,
    UnsafeUrl,
    NotPublished,
    Rollback,
    Cancelled,
    TooLarge,
    HttpStatus(u16),
    Network(Box<FetchError>),
    Extras(ExtrasError),
    Io(io::Error),
}

impl SyncError {
    /// Machine-readable snake_case key for this error.
    pub fn key(&self) -> &'static str {
        match self {
            SyncError::InvalidInput => "invalid_input",
            SyncError::UnsafeUrl => "unsafe_url",
            SyncError::NotPublished => "not_published",
            SyncError::Rollback => "rollback",
            SyncError::Cancelled => "cancelled",
            SyncError::TooLarge => "too_large",
            SyncError::HttpStatus(_) => "http_status",
            SyncError::Network(_) => "network",
            SyncError::Extras(err) => err.key(),
            SyncError::Io(_) => "io",
        }
    }

    /// Structured failure cause for KGB's log.
    #[optimize(size)]
    pub fn fault(&self) -> Fault {
        match self {
            SyncError::InvalidInput => Failure::InvalidRequest.into(),
            SyncError::UnsafeUrl => Failure::LinkInvalid.into(),
            SyncError::NotPublished => Failure::NotFound.into(),
            SyncError::Rollback => Failure::ListOlder.into(),
            SyncError::Cancelled => Failure::Cancelled.into(),
            SyncError::TooLarge | SyncError::Extras(ExtrasError::TooLarge) => Failure::ReplyTooLarge.into(),
            SyncError::HttpStatus(status) => Fault::answered(None, u32::from(*status)),
            SyncError::Network(inner) => inner.fault(),
            SyncError::Extras(ExtrasError::BadSignature) => Failure::PublishedSignatureWrong.into(),
            SyncError::Extras(ExtrasError::HashMismatch) => Failure::HashMismatch.into(),
            SyncError::Extras(other) => {
                Fault { failure: Failure::PublishedUnreadable, detail: Some(other.key().into()) }
            }
            SyncError::Io(err) => Fault::of_io(err),
        }
    }
}

impl fmt::Display for SyncError {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt.write_str(self.key())
    }
}

impl Error for SyncError {}

impl From<ExtrasError> for SyncError {
    fn from(err: ExtrasError) -> SyncError {
        SyncError::Extras(err)
    }
}

impl From<io::Error> for SyncError {
    fn from(err: io::Error) -> SyncError {
        SyncError::Io(err)
    }
}

impl From<FetchError> for SyncError {
    fn from(err: FetchError) -> SyncError {
        match err {
            FetchError::Status(code, _) => SyncError::HttpStatus(code as u16),
            FetchError::Lost(ref fault) if fault.failure == Failure::Cancelled => SyncError::Cancelled,
            other => SyncError::Network(Box::new(other)),
        }
    }
}
