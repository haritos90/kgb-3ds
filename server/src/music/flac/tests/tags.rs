use super::{FlacSpec, encode_flac, probe};
use crate::music::tests::{Counting, put};
use crate::platform::Fs;

#[test]
fn streaming_flac_extracts_all_tags_after_300kib_comment_picture() {
    let picture = "A".repeat(320 * 1024);
    let huge_title = "x".repeat(5 * 1024);
    let samples = vec![100i32; 2048];
    let bytes = encode_flac(
        &samples,
        &FlacSpec {
            rate: 44_100,
            channels: 1,
            bits: 16,
            block_size: 1024,
            with_seektable: false,
            with_picture: false,
            comments: &[
                ("METADATA_BLOCK_PICTURE", &picture),
                ("TITLE", &huge_title),
                ("TITLE", "Harbour Bell"),
                ("ARTIST", "Driftwood Ensemble"),
                ("ALBUM", "Quiet Pier"),
                ("TRACKNUMBER", "07/14"),
                ("DISCNUMBER", "2/2"),
                ("ALBUMARTIST", "Driftwood"),
            ],
        },
    );

    let fs = Counting::on("flac-tags-after-picture");
    put(&fs.card, "/art-first.flac", &bytes);
    let before = fs.reads();
    let (format, tags) = probe(fs.open("/art-first.flac").unwrap().as_mut()).unwrap();
    let reads = fs.reads() - before;

    assert_eq!(format.frames, Some(2048));
    assert_eq!(
        (
            tags.title.as_str(),
            tags.artist.as_str(),
            tags.album_artist.as_str(),
            tags.album.as_str(),
            tags.track,
            tags.disc,
        ),
        ("Harbour Bell", "Driftwood Ensemble", "Driftwood", "Quiet Pier", Some(7), Some(2))
    );
    assert!(reads <= 14, "320 KiB picture comment should be skipped without reading, got {reads} reads");

    // Spaced "ALBUM ARTIST" key also parses after large picture.
    let spaced = encode_flac(
        &samples,
        &FlacSpec {
            rate: 44_100,
            channels: 1,
            bits: 16,
            block_size: 1024,
            with_seektable: false,
            with_picture: false,
            comments: &[
                ("METADATA_BLOCK_PICTURE", &picture),
                ("TITLE", "Harbour Bell"),
                ("ALBUM ARTIST", "Spaced Ensemble"),
            ],
        },
    );
    put(&fs.card, "/spaced.flac", &spaced);
    let (_, spaced_tags) = probe(fs.open("/spaced.flac").unwrap().as_mut()).unwrap();
    assert_eq!(spaced_tags.album_artist, "Spaced Ensemble");
    assert_eq!(spaced_tags.artist, "Spaced Ensemble");
}
