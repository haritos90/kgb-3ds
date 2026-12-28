//! Unit tests for store extras parsers and verifiers.

mod collections;
mod index;
mod ranks;
mod shard;

use super::{ExtrasError, heapsort_by, split_cols};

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

#[test]
fn split_cols_and_heapsort_handle_exact_widths_and_edge_cases() {
    let mut cols = [""; 3];
    split_cols("a\tb\tc", &mut cols).unwrap();
    assert_eq!(cols, ["a", "b", "c"]);
    assert_eq!(split_cols("a\tb", &mut cols), Err(ExtrasError::MalformedRow));
    assert_eq!(split_cols("a\tb\tc\td", &mut cols), Err(ExtrasError::MalformedRow));

    let mut empty: [i32; 0] = [];
    heapsort_by(&mut empty, Ord::cmp);
    let mut one = [42];
    heapsort_by(&mut one, Ord::cmp);
    assert_eq!(one, [42]);
    let mut nums = [5, 1, 4, 1, 9, 2, 6, 5, 3, 5];
    heapsort_by(&mut nums, Ord::cmp);
    assert_eq!(nums, [1, 1, 2, 3, 4, 5, 5, 5, 6, 9]);
}
