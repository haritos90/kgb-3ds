use super::super::*;
use super::streaming::CountingFs;
use super::{apic_payload, fake_jpeg, id3_frame, id3_tag, temp_fs, write_file};

fn decode_tag(bytes: &[u8]) -> Option<u8> {
    let tag = match bytes {
        [0xFF, 0xD8, ..] => *bytes.get(14)?,
        [0x89, b'P', b'N', b'G', ..] => *bytes.get(8)?,
        _ => return None,
    };
    (tag != 0xFF).then_some(tag)
}

#[test]
fn stale_cached_folder_cover_rescans_and_updates_cache_when_corrupted() {
    let (_, fs) = temp_fs("cover-stale-cache-rescan");
    let good_cover = fake_jpeg(0x11);
    let good_sibling = fake_jpeg(0x22);
    let corrupt_cover = fake_jpeg(0xFF);
    write_file(&fs, "/music/Stale/01.wav", b"RIFF");
    write_file(&fs, "/music/Stale/cover.jpg", &good_cover);
    write_file(&fs, "/music/Stale/folder.jpg", &good_sibling);

    // Pre-populate folder cache with cover.jpg.
    let mut cache = FolderCoverCache::default();
    let initial = find_cover_cached_decoded(&fs, "/music/Stale/01.wav", "/music", &[], &mut cache, None, decode_tag);
    assert_eq!(
        initial,
        Some(DecodedCover::Decoded { source: CoverSource::File("/music/Stale/cover.jpg".into()), art: 0x11 })
    );
    assert_eq!(cache.lookup("/music/Stale"), Some(FolderCover::File("/music/Stale/cover.jpg".into())));

    // Replace cover.jpg with corrupt bytes without invalidating cache.
    write_file(&fs, "/music/Stale/cover.jpg", &corrupt_cover);
    let recovered = find_cover_cached_decoded(&fs, "/music/Stale/01.wav", "/music", &[], &mut cache, None, decode_tag);
    assert_eq!(
        recovered,
        Some(DecodedCover::Decoded { source: CoverSource::File("/music/Stale/folder.jpg".into()), art: 0x22 })
    );
    assert_eq!(cache.lookup("/music/Stale"), Some(FolderCover::File("/music/Stale/folder.jpg".into())));
}

#[test]
fn cancel_mid_decode_short_circuits_without_scanning_folders_or_poisoning_cache() {
    let fs = CountingFs::new("cover-cancel-short-circuit");
    let art = fake_jpeg(0x44);
    let mp3 = id3_tag(3, 0, &id3_frame(3, b"APIC", 0, &apic_payload(0, b"image/jpeg", 3, b"", &art), false));
    write_file(&fs.inner, "/music/A/B/01.mp3", &mp3);
    write_file(&fs.inner, "/music/A/B/02.wav", b"RIFF");
    write_file(&fs.inner, "/music/A/B/cover.jpg", &art);
    write_file(&fs.inner, "/music/A/B/folder.jpg", &art);
    write_file(&fs.inner, "/music/A/folder.jpg", &art);

    // Cancel during embedded decode performs zero folder scans.
    let mut cache = FolderCoverCache::default();
    let cancel_emb = CoverCancel::default();
    fs.reset();
    let res = find_cover_cached_decoded(
        &fs,
        "/music/A/B/01.mp3",
        "/music",
        &[],
        &mut cache,
        Some(&cancel_emb),
        |_| -> Option<u8> {
            cancel_emb.cancel();
            None
        },
    );
    assert_eq!(res, None);
    assert_eq!(fs.counts(), (0, 0, 1), "zero folder lists after embedded cancel");
    assert_eq!(cache.lookup("/music/A/B"), None, "folder cache stays unpoisoned");

    // Cancel during cover.jpg decode skips folder.jpg and parent dirs.
    let cancel_dir = CoverCancel::default();
    fs.reset();
    let res = find_cover_cached_decoded(
        &fs,
        "/music/A/B/02.wav",
        "/music",
        &[],
        &mut cache,
        Some(&cancel_dir),
        |_| -> Option<u8> {
            cancel_dir.cancel();
            None
        },
    );
    assert_eq!(res, None);
    assert_eq!(fs.counts(), (0, 1, 1), "stops after single dir list and cover.jpg");
    assert_eq!(cache.lookup("/music/A/B"), None, "folder cache stays unpoisoned");
}
