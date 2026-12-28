//! Unit tests for store extras parsers and verifiers.

mod collections;
mod index;
mod ranks;
mod shard;

use super::ExtrasError;

#[test]
fn extras_error_display_uses_snake_case_keys() {
    let all = [
        ExtrasError::TooLarge,
        ExtrasError::CorruptCompression,
        ExtrasError::InvalidUtf8,
        ExtrasError::BadSignature,
        ExtrasError::HashMismatch,
        ExtrasError::BadHeader,
        ExtrasError::MalformedRow,
        ExtrasError::UnsortedKeys,
        ExtrasError::DuplicateKey,
        ExtrasError::OutOfBounds,
        ExtrasError::InvalidUrl,
        ExtrasError::InvalidFolder,
        ExtrasError::InvalidCommit,
        ExtrasError::InvalidText,
        ExtrasError::LimitExceeded,
        ExtrasError::PlatformMismatch,
    ];
    for err in all {
        let key = err.to_string();
        assert!(
            !key.is_empty()
                && key.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'),
            "unexpected display key for {err:?}: {key:?}"
        );
    }
}
