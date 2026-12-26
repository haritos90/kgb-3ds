//! Coders of a 7z that read from one another.

use sevenz_rust2::EncoderMethod;

use super::*;

/// The most coders that a stream passes through.
const DEEPEST: u8 = 4;

/// Works on a stack as small as the console's.
#[expect(clippy::disallowed_methods, reason = "bounded-stack host test")]
fn on_small_stack<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    let small = std::thread::Builder::new().stack_size(128 * 1024);
    std::thread::scope(|scope| small.spawn_scoped(scope, work).unwrap().join().unwrap())
}

/// A 7z whose list of files is packed `coders` times.
fn list_packed(coders: u8) -> Vec<u8> {
    let mut packed = vec![1, 5, 1, 0x0E, 1, 0x80, 0x0F, 1, 0x80, 0x11, 5, 0, b'a', 0, 0, 0, 0, 0];
    let mut sizes = Vec::new();
    for _ in 0..coders {
        let length = u8::try_from(packed.len()).unwrap();
        sizes.push(length);
        // One LZMA2 chunk that is stored, then the end.
        packed = [&[1, 0, length - 1][..], &packed, &[0]].concat();
    }
    let mut header = vec![0x17, 6, 0, 1, 9, u8::try_from(packed.len()).unwrap(), 0, 7, 0x0B, 1, 0, coders];
    header.extend([0x21, 0x21, 1, 0].repeat(coders.into()));
    header.extend((1..coders).flat_map(|n| [n - 1, n]));
    header.push(0x0C);
    header.extend(sizes);
    header.extend([0, 0]);
    framed(&packed, &header)
}

#[test]
fn files_come_out_of_every_chain_up_to_the_deepest() {
    let large = pattern(300_000);
    let [delta, x86] = [EncoderMethod::DELTA_FILTER, EncoderMethod::BCJ_X86_FILTER];
    let [lzma, lzma2] = [EncoderMethod::LZMA, EncoderMethod::LZMA2];
    let chains = [vec![lzma2], vec![x86, lzma], vec![lzma, lzma2], vec![lzma2, lzma2], vec![delta, lzma2, lzma, lzma2]];
    assert_eq!(chains.last().map(Vec::len), Some(DEEPEST.into()));
    for chain in chains {
        let packed = seven_zip_packed(&large, chain.iter().map(|&coder| coder.into()).collect());
        let (root, fs, state) = card("7z-chain", "pack.7z", &packed);
        let inspected = on_small_stack(|| {
            extract(&fs, &state, "/pack.7z", Unpack::default(), Reach::Anywhere);
            inspect(&fs, "/pack.7z").unwrap()
        });
        assert!(inspected.refusal.is_none(), "{chain:?}");
        assert!(std::fs::read(root.join("pack/deep/er/big.bin")).unwrap() == large, "{chain:?}: {}", last(&state));
        assert_eq!(std::fs::read(root.join("pack/docs/read me.txt")).unwrap(), b"seven");
    }
}

#[test]
fn a_chain_too_deep_is_refused_before_anything_is_unpacked() {
    let chain = vec![EncoderMethod::LZMA2.into(); usize::from(DEEPEST) + 1];
    let (root, fs, state) = card("7z-deep", "pack.7z", &seven_zip_packed(&pattern(300), chain));
    extract(&fs, &state, "/pack.7z", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).ends_with("EXTRACT pack.7z: unsupported compression"), "{}", last(&state));
    assert!(!root.join("pack").exists() && state.transfers().is_empty());
    let refused = inspect(&fs, "/pack.7z").unwrap_err();
    assert_eq!(Failure::of_io(&refused), Failure::ArchiveUnsupported);
}

#[test]
fn a_packed_list_of_files_has_the_same_bound() {
    let look = |coders: u8| {
        let (_, fs, _) = card("7z-list", "pack.7z", &list_packed(coders));
        on_small_stack(|| inspect(&fs, "/pack.7z")).map(|found| found.contents.unwrap().files)
    };
    for coders in 1..=DEEPEST {
        assert_eq!(look(coders).unwrap(), 1);
    }
    for coders in [DEEPEST + 1, 20] {
        assert_eq!(Failure::of_io(&look(coders).unwrap_err()), Failure::ArchiveUnsupported);
    }
}
