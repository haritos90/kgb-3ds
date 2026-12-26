use std::path::PathBuf;

use super::*;
use crate::host::HostFs;

fn card(name: &str) -> HostFs {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/server-unit").join(name);
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    HostFs::new(&dir).unwrap()
}

fn sample(source: ResumeSource) -> Resume {
    Resume {
        track_path: "/music/Coastal Drive/03 Low Tide.mp3".into(),
        title: "Low Tide Radio".into(),
        artist: "Northbound Tide".into(),
        elapsed_ms: 83_450,
        length_ms: Some(198_000),
        source,
    }
}

#[test]
fn roundtrip_save_load_covers_every_source_and_clear() {
    let fs = card("music-resume-roundtrip");
    assert_eq!(load(&fs), None, "missing file loads as none");
    clear(&fs).unwrap();

    let cases = [
        sample(ResumeSource::Folder("/music/Coastal Drive".into())),
        sample(ResumeSource::Playlist("u-12".into())),
        sample(ResumeSource::Playlist("favorites".into())),
        sample(ResumeSource::Artist("Northbound Tide".into())),
        sample(ResumeSource::Artist(String::new())),
        sample(ResumeSource::Album("Coastal Drive".into())),
        sample(ResumeSource::Album(String::new())),
        sample(ResumeSource::ArtistAlbum { artist: "Northbound Tide".into(), album: "Coastal Drive".into() }),
        sample(ResumeSource::ArtistAlbum { artist: String::new(), album: String::new() }),
        Resume { length_ms: None, elapsed_ms: 0, artist: String::new(), ..sample(ResumeSource::Single) },
    ];
    for expected in cases {
        save(&fs, &expected).unwrap();
        assert_eq!(load(&fs), Some(expected));
    }

    clear(&fs).unwrap();
    assert_eq!(load(&fs), None, "clear removes saved resume file");
    assert!(fs.stat(MUSIC_RESUME_FILE).is_err());
    clear(&fs).unwrap();
}

#[test]
fn special_characters_and_unicode_escape_and_roundtrip_safely() {
    let fs = card("music-resume-escape");
    let expected = Resume {
        track_path: "/music/Folder\tA/01\\Track\nName.flac".into(),
        title: "Tab\tLine\nBreak\rSlash\\あいう".into(),
        artist: "A\\B\tC\nD".into(),
        elapsed_ms: 12_345,
        length_ms: Some(240_000),
        source: ResumeSource::Folder("/music/Folder\tA".into()),
    };
    save(&fs, &expected).unwrap();
    assert_eq!(load(&fs), Some(expected));

    let escaped_sources = [
        ResumeSource::Artist("Band\tA\\B\nC\r日本".into()),
        ResumeSource::Album("Disk\t1\\2\n3\ré".into()),
        ResumeSource::ArtistAlbum { artist: "Art\t1\\x\ny".into(), album: "Alb\t2\\z\rw".into() },
    ];
    for source in escaped_sources {
        let item = sample(source);
        save(&fs, &item).unwrap();
        assert_eq!(load(&fs), Some(item));
    }
}

#[test]
fn v1_wire_format_remains_backward_compatible_and_rejects_malformed_sources() {
    let v1_body = "music-resume\t1\nr\t/music/a.wav\tSong\tBand\t5000\t12000\tfolder\t/music\n";
    let v1_sum = crc32fast::hash(v1_body.as_bytes());
    let v1_raw = format!("{v1_body}end\t1\t{v1_sum:08x}\n");
    assert_eq!(
        decode(v1_raw.as_bytes()),
        Some(Resume {
            track_path: "/music/a.wav".into(),
            title: "Song".into(),
            artist: "Band".into(),
            elapsed_ms: 5000,
            length_ms: Some(12_000),
            source: ResumeSource::Folder("/music".into()),
        })
    );

    let malformed_records = [
        "r\t/music/a.wav\tSong\tBand\t5000\t12000\tartist_album\tOnlyArtist\n",
        "r\t/music/a.wav\tSong\tBand\t5000\t12000\tartist\tBand\tExtraField\n",
        "r\t/music/a.wav\tSong\tBand\t5000\t12000\talbum\tDisk\tExtraField\n",
        "r\t/music/a.wav\tSong\tBand\t5000\t12000\tartist_album\tBand\tDisk\tExtra\n",
    ];
    for record in malformed_records {
        let body = format!("music-resume\t1\n{record}");
        let sum = crc32fast::hash(body.as_bytes());
        let raw = format!("{body}end\t1\t{sum:08x}\n");
        assert_eq!(decode(raw.as_bytes()), None, "must reject: {record}");
    }
}

#[test]
fn oversized_library_source_tags_are_rejected_on_decode() {
    let wrap = |record: &str| {
        let body = format!("music-resume\t1\n{record}");
        let sum = crc32fast::hash(body.as_bytes());
        format!("{body}end\t1\t{sum:08x}\n")
    };
    let over = "a".repeat(TEXT_BYTES_MAX + 1);
    let exact = "a".repeat(TEXT_BYTES_MAX);
    let oversized = [
        format!("r\t/music/a.wav\tSong\tBand\t5000\t12000\tartist\t{over}\n"),
        format!("r\t/music/a.wav\tSong\tBand\t5000\t12000\talbum\t{over}\n"),
        format!("r\t/music/a.wav\tSong\tBand\t5000\t12000\tartist_album\t{over}\tDisk\n"),
        format!("r\t/music/a.wav\tSong\tBand\t5000\t12000\tartist_album\tBand\t{over}\n"),
    ];
    for record in oversized {
        let raw = wrap(&record);
        assert!(raw.len() <= FILE_BYTES_MAX);
        assert_eq!(decode(raw.as_bytes()), None, "must reject oversized source tag");
    }

    let valid = [
        format!("r\t/music/a.wav\tSong\tBand\t5000\t12000\tartist\t{exact}\n"),
        format!("r\t/music/a.wav\tSong\tBand\t5000\t12000\talbum\t{exact}\n"),
        format!("r\t/music/a.wav\tSong\tBand\t5000\t12000\tartist_album\t{exact}\t{exact}\n"),
    ];
    for record in valid {
        let raw = wrap(&record);
        assert!(decode(raw.as_bytes()).is_some(), "exact max tag length decodes");
    }
}

#[test]
fn corrupted_checksum_truncated_or_oversized_file_is_rejected() {
    let fs = card("music-resume-corrupt");
    let item = sample(ResumeSource::Folder("/music".into()));
    let encoded = encode(&item).unwrap();
    assert!(encoded.len() <= FILE_BYTES_MAX);
    assert_eq!(decode(encoded.as_bytes()), Some(item));

    // Flip one byte inside the body to break CRC32.
    let mut bad_crc = encoded.clone().into_bytes();
    let idx = encoded.find("Low Tide").unwrap();
    bad_crc[idx] ^= 0x01;
    assert_eq!(decode(&bad_crc), None);

    // Write bad file on disk; load returns none.
    card::ensure_dirs(&fs, dirs::APP).unwrap();
    card::write_whole(&fs, MUSIC_RESUME_FILE, &bad_crc).unwrap();
    assert_eq!(load(&fs), None);

    // Reject truncated, CRLF, unknown version, dangling escape, and oversized payloads.
    assert_eq!(decode(&encoded.as_bytes()[..encoded.len() / 2]), None);
    assert_eq!(decode(encoded.replace('\n', "\r\n").as_bytes()), None);
    assert_eq!(decode(encoded.replace("music-resume\t1", "music-resume\t2").as_bytes()), None);
    assert_eq!(decode(&vec![b'x'; FILE_BYTES_MAX + 1]), None);
    let mut bad_escape = false;
    let _ = unescape("trailing\\", &mut bad_escape);
    assert!(bad_escape);
}

#[test]
fn a_song_from_an_unsaved_playlist_is_kept_alone() {
    let fs = card("music-resume-early");
    let kept = sample(ResumeSource::Playlist("u:1".into()));
    save(&fs, &kept).unwrap();
    assert_eq!(load(&fs), Some(Resume { source: ResumeSource::Single, ..kept }));
}

#[test]
fn invalid_paths_and_playlist_ids_are_refused() {
    let fs = card("music-resume-invalid");
    let bad_cases = [
        Resume { track_path: "relative/song.mp3".into(), ..sample(ResumeSource::Single) },
        Resume { track_path: "/music/\0bad.mp3".into(), ..sample(ResumeSource::Single) },
        sample(ResumeSource::Folder("no-leading-slash".into())),
        sample(ResumeSource::Playlist(String::new())),
        sample(ResumeSource::Playlist("bad id!".into())),
        sample(ResumeSource::Artist("bad\0artist".into())),
        sample(ResumeSource::Album("bad\0album".into())),
        sample(ResumeSource::ArtistAlbum { artist: "ok".into(), album: "bad\0".into() }),
    ];
    for bad in bad_cases {
        assert_eq!(encode(&bad), None);
        assert_eq!(save(&fs, &bad).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }

    // Overly long text and library source tags truncate cleanly.
    let long = Resume {
        title: "あ".repeat(400),
        artist: "b".repeat(1000),
        ..sample(ResumeSource::ArtistAlbum { artist: "あ".repeat(400), album: "c".repeat(1000) })
    };
    let encoded = encode(&long).unwrap();
    assert!(encoded.len() <= FILE_BYTES_MAX);
    let decoded = decode(encoded.as_bytes()).unwrap();
    assert!(decoded.title.len() <= TEXT_BYTES_MAX);
    assert!(decoded.artist.len() <= TEXT_BYTES_MAX);
    let ResumeSource::ArtistAlbum { artist, album } = decoded.source else { panic!("expected ArtistAlbum") };
    assert!(artist.len() <= TEXT_BYTES_MAX && album.len() <= TEXT_BYTES_MAX);
}
