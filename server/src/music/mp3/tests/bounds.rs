use super::*;
use crate::music::ring::BLOCK_FRAMES;

const MIB: usize = 1024 * 1024;

/// Plays to the end or a refusal, and its cause.
fn play(decoder: &mut Mp3) -> (Vec<Frame>, Option<io::Error>) {
    let mut out = Vec::new();
    let mut block = [[0; 2]; 1000];
    loop {
        match decoder.read(&mut block) {
            Ok(0) => return (out, None),
            Ok(count) => out.extend(&block[..count]),
            Err(cause) => return (out, Some(cause)),
        }
    }
}

#[test]
fn what_follows_the_sound_is_read_only_so_far() {
    let song = mp3(&tone(RATE, 440.0, 1.0, 1), RATE, 1, false);
    for (name, filler) in [("zeros", 0x00), ("syncs", 0xFF)] {
        let fs = Counting::on(&format!("mp3-long-tail-{name}"));
        put(&fs.card, "/song.mp3", &[song.clone(), vec![filler; 8 * MIB]].concat());
        let mut decoder = Mp3::new();
        decoder.open(fs.open("/song.mp3").unwrap()).unwrap();
        let (frames, cause) = play(&mut decoder);
        assert!(frames.len() >= RATE as usize * 9 / 10, "{name}: {} frames", frames.len());
        assert!(fs.bytes() < song.len() + MIB, "{name}: {} bytes read", fs.bytes());
        assert_eq!(cause.as_ref().and_then(Failure::carried), Some(Failure::SongDamaged), "{name}");
    }
}

#[test]
fn songs_joined_with_a_large_cover_between_them_all_play() {
    let first = mp3(&tone(RATE, 440.0, 0.5, 1), RATE, 1, false);
    let second = mp3(&tone(RATE, 440.0, 0.5, 1), RATE, 1, false);
    let cover = id3_v3(&[(b"APIC", &vec![0xD8; 2 * MIB])]);
    let alone = drain(&mut open("mp3-joined-first", &first).0).len();
    let fs = Counting::on("mp3-joined");
    put(&fs.card, "/song.mp3", &[first, cover, second].concat());
    let mut decoder = Mp3::new();
    decoder.open(fs.open("/song.mp3").unwrap()).unwrap();
    let (frames, cause) = play(&mut decoder);
    assert!(cause.is_none(), "{cause:?}");
    assert!(frames.len() as u64 + 2 * FRAME_SAMPLES >= 2 * alone as u64, "{} of twice {alone}", frames.len());
    sounds_like_the_tone(&frames[alone + 2 * FRAME_SAMPLES as usize..], 440.0);
    assert!(fs.bytes() < MIB, "{} bytes read", fs.bytes());
}

#[test]
fn a_seek_table_of_zeros_does_not_decode_its_way_to_the_place() {
    let audio = mp3(&tone(RATE, 440.0, 1.0, 2), RATE, 2, false).repeat(60);
    let count = nanomp3::frames(&audio).count() as u32;
    let mut bytes = build_xing_frame(count, 0, &[0; 100], None);
    bytes.extend(&audio);
    let fs = Counting::on("mp3-zero-table");
    put(&fs.card, "/song.mp3", &bytes);
    let mut decoder = Mp3::new();
    let total = decoder.open(fs.open("/song.mp3").unwrap()).unwrap().frames.unwrap();
    let before = fs.bytes();
    assert_eq!(decoder.seek(total / 2).unwrap(), total / 2);
    let mut block = [[0; 2]; 1000];
    assert_eq!(decoder.read(&mut block).unwrap(), block.len());
    assert!(fs.bytes() - before < 256 * 1024, "{} bytes read", fs.bytes() - before);
    let rest = drain(&mut decoder).len() as u64;
    assert!(rest.abs_diff(total / 2) < total / 20, "{rest} after the middle of {total}");
}

/// Songs whose good frames each end a window of zeros.
fn scattered_frames(holes: usize) -> Vec<u8> {
    let mut bytes = mp3(&tone(RATE, 440.0, 0.3, 1), RATE, 1, false);
    let next = |from: usize| from + 1 + bytes[from + 1..].windows(2).position(|two| *two == bytes[..2]).unwrap();
    let second = next(0);
    let pair = bytes[..next(second)].to_vec();
    let mut end = READ_BYTES;
    for _ in 0..holes {
        bytes.resize(end - pair.len(), 0);
        bytes.extend(&pair);
        // The pair's second frame starts the next window.
        end += 4 * READ_BYTES - (pair.len() - second);
    }
    bytes
}

#[test]
fn a_block_of_scattered_frames_reads_only_so_far() {
    let fs = Counting::on("mp3-scattered");
    put(&fs.card, "/song.mp3", &scattered_frames(20));
    let mut decoder = Mp3::new();
    decoder.open(fs.open("/song.mp3").unwrap()).unwrap();
    let mut block = vec![[0; 2]; BLOCK_FRAMES];
    let cause = loop {
        let before = fs.bytes();
        let read = decoder.read(&mut block);
        assert!(fs.bytes() - before < 640 * 1024, "{} bytes read for a block", fs.bytes() - before);
        match read {
            Ok(0) => break None,
            Ok(_) => {}
            Err(cause) => break Some(cause),
        }
    };
    assert_eq!(cause.as_ref().and_then(Failure::carried), Some(Failure::SongDamaged));
}

#[test]
fn songs_joined_with_an_ape_tag_between_them_all_play() {
    let part = mp3(&tone(RATE, 440.0, 0.5, 1), RATE, 1, false);
    let alone = drain(&mut open("mp3-joined-ape-one", &part).0).len();
    for (name, tag) in [("cover", apev2_tag(2 * MIB, true)), ("no-head", apev2_tag(8 * 1024, false))] {
        let fs = Counting::on(&format!("mp3-joined-ape-{name}"));
        put(&fs.card, "/song.mp3", &[part.clone(), tag, part.clone()].concat());
        let mut decoder = Mp3::new();
        decoder.open(fs.open("/song.mp3").unwrap()).unwrap();
        let (frames, cause) = play(&mut decoder);
        assert!(cause.is_none(), "{name}: {cause:?}");
        assert!(frames.len() as u64 + 2 * FRAME_SAMPLES >= 2 * alone as u64, "{name}: {} of {alone}", frames.len());
        sounds_like_the_tone(&frames[alone + 2 * FRAME_SAMPLES as usize..], 440.0);
        assert!(fs.bytes() < MIB, "{name}: {} bytes read", fs.bytes());
    }
}
