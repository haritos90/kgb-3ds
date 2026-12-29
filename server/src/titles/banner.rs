//! Validates a 3DS CBMD banner's stereo CWAV sound.

use crate::platform::{ExefsPart, FileRead, Media, Titles};
use crate::state::{Note, State};
use crate::title_id;
use crate::version::Version;

const CBMD_HEADER: usize = 0x88;
const CBMD_SOUND_AT: usize = 0x84;
const SOUND_ALIGN: u32 = 0x10;
const CWAV_HEADER: usize = 0x40;
const CWAV_BOM: u16 = 0xFEFF;
const CWAV_REF_INFO: u16 = 0x7000;
const CWAV_REF_DATA: u16 = 0x7001;
const CWAV_REF_CHANNEL: u16 = 0x7100;
const CWAV_REF_SAMPLES: u16 = 0x1F00;
const CWAV_PCM16: u8 = 1;
const CWAV_DSP_ADPCM: u8 = 2;
const STEREO_CHANNELS: u32 = 2;
const SAMPLE_ALIGN: u32 = 32;
const MAX_SECONDS: u32 = 3;

fn u16_le(buf: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([buf[at], buf[at + 1]])
}

fn u32_le(buf: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([buf[at], buf[at + 1], buf[at + 2], buf[at + 3]])
}

/// Fills `buf` from `file` starting at `offset`.
#[inline(never)]
#[optimize(size)]
fn read_at_exact(file: &mut dyn FileRead, mut offset: u32, mut buf: &mut [u8]) -> bool {
    while !buf.is_empty() {
        let Ok(n) = file.read_at(u64::from(offset), buf) else { return false };
        let Ok(step) = u32::try_from(n) else { return false };
        if step == 0 {
            return false;
        }
        let Some(next) = offset.checked_add(step) else { return false };
        offset = next;
        buf = &mut buf[n..];
    }
    true
}

/// True when `file` holds a valid CBMD with stereo CWAV.
#[inline(never)]
#[optimize(size)]
pub fn is_stereo_cwav(file: &mut dyn FileRead) -> bool {
    let Ok(total) = u32::try_from(file.size()) else { return false };
    let mut buf = [0u8; CBMD_HEADER];
    if total < CBMD_HEADER as u32 || !read_at_exact(file, 0, &mut buf) || &buf[..4] != b"CBMD" {
        return false;
    }
    let sound = u32_le(&buf, CBMD_SOUND_AT);
    let Some(cwav_len) = total.checked_sub(sound) else { return false };
    if sound < CBMD_HEADER as u32
        || !sound.is_multiple_of(SOUND_ALIGN)
        || cwav_len < CWAV_HEADER as u32
        || !cwav_len.is_multiple_of(4)
    {
        return false;
    }
    if !read_at_exact(file, sound, &mut buf[..CWAV_HEADER]) || &buf[..4] != b"CWAV" {
        return false;
    }
    if u16_le(&buf, 4) != CWAV_BOM
        || usize::from(u16_le(&buf, 6)) != CWAV_HEADER
        || u32_le(&buf, 12) != cwav_len
        || u16_le(&buf, 16) != 2
        || u16_le(&buf, 20) != CWAV_REF_INFO
        || u16_le(&buf, 32) != CWAV_REF_DATA
    {
        return false;
    }
    let (info_off, info_size) = (u32_le(&buf, 24), u32_le(&buf, 28));
    let (data_off, data_size) = (u32_le(&buf, 36), u32_le(&buf, 40));
    let (Some(info_end), Some(data_end)) = (info_off.checked_add(info_size), data_off.checked_add(data_size)) else {
        return false;
    };
    if info_off < CWAV_HEADER as u32
        || info_size < 0x20
        || info_end > cwav_len
        || data_off < info_end
        || !data_off.is_multiple_of(SAMPLE_ALIGN)
        || data_size < 8
        || data_end != cwav_len
    {
        return false;
    }
    let Some(info_at) = sound.checked_add(info_off) else { return false };
    if !read_at_exact(file, info_at, &mut buf[..0x20]) || &buf[..4] != b"INFO" || u32_le(&buf, 4) != info_size {
        return false;
    }
    let (encoding, looping) = (buf[8], buf[9]);
    let (rate, frames, channels) = (u32_le(&buf, 12), u32_le(&buf, 20), u32_le(&buf, 28));
    if !matches!(encoding, CWAV_PCM16 | CWAV_DSP_ADPCM)
        || looping != 0
        || channels != STEREO_CHANNELS
        || rate == 0
        || frames == 0
        || frames > rate.saturating_mul(MAX_SECONDS)
        || 0x20 + STEREO_CHANNELS * 8 > info_size
    {
        return false;
    }
    let Some(ch_bytes) = (if encoding == CWAV_PCM16 {
        frames.checked_mul(2)
    } else {
        let rem = frames % 14;
        (frames / 14).checked_mul(8).and_then(|n| n.checked_add(if rem == 0 { 0 } else { 1 + rem.div_ceil(2) }))
    }) else {
        return false;
    };
    let table_at = info_at + 0x1C;
    let mut starts = [0u32; 2];
    for (ch, slot) in starts.iter_mut().enumerate() {
        if !read_at_exact(file, table_at + 4 + (ch as u32) * 8, &mut buf[..8]) || u16_le(&buf, 0) != CWAV_REF_CHANNEL {
            return false;
        }
        let ref_off = u32_le(&buf, 4);
        let Some(ref_end) = ref_off.checked_add(0x1C + 20) else { return false };
        if ref_end > info_size
            || !read_at_exact(file, table_at + ref_off, &mut buf[..8])
            || u16_le(&buf, 0) != CWAV_REF_SAMPLES
        {
            return false;
        }
        let Some(rel) = u32_le(&buf, 4).checked_add(8) else { return false };
        let Some(end) = rel.checked_add(ch_bytes) else { return false };
        if !rel.is_multiple_of(SAMPLE_ALIGN) || end > data_size {
            return false;
        }
        *slot = rel;
    }
    let (lo, hi) = (starts[0].min(starts[1]), starts[0].max(starts[1]));
    if lo + ch_bytes > hi {
        return false;
    }
    let Some(data_at) = sound.checked_add(data_off) else { return false };
    read_at_exact(file, data_at, &mut buf[..8]) && &buf[..4] == b"DATA" && u32_le(&buf, 4) == data_size
}

/// Logs a warning when the installed banner lacks stereo CWAV.
#[inline(never)]
#[optimize(size)]
pub fn check_own(titles: &dyn Titles, state: &State) {
    let own = titles.own_title();
    let (id, media) = if let Some(pair) = own {
        pair
    } else {
        let Ok(installed) = titles.read_version(title_id::OWN, Media::Sd) else { return };
        let current = Version::parse(crate::VERSION).and_then(Version::to_title);
        if !matches!((installed, current), (Some(have), Some(want)) if have >= want) {
            state.log(Note::banner_install_cia());
            return;
        }
        (title_id::OWN, Media::Sd)
    };
    if !titles.open_exefs(id, media, ExefsPart::Banner).is_ok_and(|mut file| is_stereo_cwav(file.as_mut())) {
        state.log(if own.is_some() { Note::banner_invalid() } else { Note::banner_install_cia() });
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;
    use crate::config::Settings;
    use crate::message::Message;
    use crate::platform::{PlayEvent, SaveArchive, Ticket, Title};

    struct MemFile(Vec<u8>);

    impl FileRead for MemFile {
        fn size(&self) -> u64 {
            self.0.len() as u64
        }

        fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
            let start = usize::try_from(offset).unwrap_or(self.0.len()).min(self.0.len());
            let rest = &self.0[start..];
            let count = rest.len().min(buffer.len());
            buffer[..count].copy_from_slice(&rest[..count]);
            Ok(count)
        }
    }

    fn write_u16(buf: &mut [u8], at: usize, value: u16) {
        buf[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn write_u32(buf: &mut [u8], at: usize, value: u32) {
        buf[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn build_banner(channels: u32, encoding: u8, looping: u8, rate: u32, frames: u32) -> Vec<u8> {
        let ch_bytes = if encoding == CWAV_PCM16 { frames * 2 } else { (frames.div_ceil(14) * 8).next_multiple_of(32) };
        let info_size = (0x20 + channels * 28).next_multiple_of(32);
        let data_size = 0x20 + channels * ch_bytes;
        let file_size = 0x40 + info_size + data_size;
        let mut cwav = vec![0u8; file_size as usize];
        cwav[..4].copy_from_slice(b"CWAV");
        write_u16(&mut cwav, 4, CWAV_BOM);
        write_u16(&mut cwav, 6, CWAV_HEADER as u16);
        write_u32(&mut cwav, 8, 0x0201_0000);
        write_u32(&mut cwav, 12, file_size);
        write_u16(&mut cwav, 16, 2);
        write_u16(&mut cwav, 20, CWAV_REF_INFO);
        write_u32(&mut cwav, 24, 0x40);
        write_u32(&mut cwav, 28, info_size);
        write_u16(&mut cwav, 32, CWAV_REF_DATA);
        write_u32(&mut cwav, 36, 0x40 + info_size);
        write_u32(&mut cwav, 40, data_size);
        cwav[0x40..0x44].copy_from_slice(b"INFO");
        write_u32(&mut cwav, 0x44, info_size);
        cwav[0x48] = encoding;
        cwav[0x49] = looping;
        write_u32(&mut cwav, 0x4C, rate);
        write_u32(&mut cwav, 0x54, frames);
        write_u32(&mut cwav, 0x5C, channels);
        let table = 0x40 + 0x1C;
        for ch in 0..channels as usize {
            let ref_off = 4 + (channels as usize) * 8 + ch * 20;
            write_u16(&mut cwav, table + 4 + ch * 8, CWAV_REF_CHANNEL);
            write_u32(&mut cwav, table + 8 + ch * 8, ref_off as u32);
            write_u16(&mut cwav, table + ref_off, CWAV_REF_SAMPLES);
            write_u32(&mut cwav, table + ref_off + 4, 0x18 + (ch as u32) * ch_bytes);
        }
        let data_off = (0x40 + info_size) as usize;
        cwav[data_off..data_off + 4].copy_from_slice(b"DATA");
        write_u32(&mut cwav, data_off + 4, data_size);
        let mut cbmd = vec![0u8; 0x90];
        cbmd[..4].copy_from_slice(b"CBMD");
        write_u32(&mut cbmd, CBMD_SOUND_AT, 0x90);
        cbmd.extend(cwav);
        cbmd
    }

    struct FakeTitles {
        own: Option<(u64, Media)>,
        version: io::Result<Option<u16>>,
        banner: Option<Vec<u8>>,
    }

    impl Titles for FakeTitles {
        fn own_title(&self) -> Option<(u64, Media)> {
            self.own
        }
        fn titles(&self, _: bool) -> io::Result<Vec<Title>> {
            Ok(Vec::new())
        }
        fn read_version(&self, _: u64, _: Media) -> io::Result<Option<u16>> {
            match &self.version {
                Ok(ver) => Ok(*ver),
                Err(error) => Err(io::Error::from(error.kind())),
            }
        }
        fn tickets(&self, _: &[u64]) -> Vec<Ticket> {
            Vec::new()
        }
        fn play_history(&self, _: &mut dyn FnMut(PlayEvent)) -> io::Result<()> {
            Ok(())
        }
        fn delete_title(&self, _: u64, _: Media) -> io::Result<()> {
            Ok(())
        }
        fn open_save(&self, _: u64, _: Media) -> io::Result<Box<dyn SaveArchive>> {
            Err(io::ErrorKind::NotFound.into())
        }
        fn open_exefs(&self, _: u64, _: Media, part: ExefsPart) -> io::Result<Box<dyn FileRead>> {
            if part == ExefsPart::Banner
                && let Some(bytes) = &self.banner
            {
                return Ok(Box::new(MemFile(bytes.clone())));
            }
            Err(io::ErrorKind::NotFound.into())
        }
    }

    fn logged(titles: &FakeTitles) -> Vec<Message> {
        let state = State::new(Settings::default());
        check_own(titles, &state);
        state.with_log_since(0, |fresh| fresh.lines.map(|line| line.note.message).collect())
    }

    #[test]
    fn validates_stereo_cwav_and_rejects_broken_banners() {
        assert!(is_stereo_cwav(&mut MemFile(build_banner(2, CWAV_PCM16, 0, 32_000, 32))));
        assert!(is_stereo_cwav(&mut MemFile(build_banner(2, CWAV_DSP_ADPCM, 0, 32_000, 56))));
        assert!(!is_stereo_cwav(&mut MemFile(build_banner(1, CWAV_PCM16, 0, 32_000, 32))));
        assert!(!is_stereo_cwav(&mut MemFile(build_banner(2, CWAV_PCM16, 1, 32_000, 32))));
        assert!(!is_stereo_cwav(&mut MemFile(build_banner(2, CWAV_PCM16, 0, 32_000, 32_000 * 3 + 16))));
        assert!(!is_stereo_cwav(&mut MemFile(build_banner(2, 0, 0, 32_000, 32))));
        let mut unaligned = build_banner(2, CWAV_PCM16, 0, 32_000, 32);
        unaligned.extend([0, 0]);
        let new_size = (unaligned.len() - 0x90) as u32;
        write_u32(&mut unaligned, 0x90 + 12, new_size);
        write_u32(&mut unaligned, 0x90 + 40, new_size - 0xA0);
        write_u32(&mut unaligned, 0x90 + 0xA4, new_size - 0xA0);
        assert!(!is_stereo_cwav(&mut MemFile(unaligned)));
        let mut odd_ch1 = build_banner(2, CWAV_PCM16, 0, 32_000, 32);
        write_u32(&mut odd_ch1, 0x90 + 0x40 + 0x1C + 4 + 16 + 20 + 4, 0x5A);
        assert!(!is_stereo_cwav(&mut MemFile(odd_ch1)));
        assert!(!is_stereo_cwav(&mut MemFile(b"NOTB".to_vec())));
    }

    #[test]
    fn check_own_warns_only_when_banner_or_cia_needs_attention() {
        let good = build_banner(2, CWAV_PCM16, 0, 32_000, 32);
        let mono = build_banner(1, CWAV_PCM16, 0, 32_000, 32);
        let current = Version::parse(crate::VERSION).and_then(Version::to_title).unwrap();
        let own = Some((title_id::OWN, Media::Sd));

        assert_eq!(logged(&FakeTitles { own, version: Ok(Some(current)), banner: Some(good.clone()) }), []);
        assert_eq!(
            logged(&FakeTitles { own, version: Ok(Some(current)), banner: Some(mono.clone()) }),
            [Message::BannerInvalid]
        );
        assert_eq!(logged(&FakeTitles { own, version: Ok(Some(current)), banner: None }), [Message::BannerInvalid]);

        assert_eq!(logged(&FakeTitles { own: None, version: Ok(Some(current)), banner: Some(good.clone()) }), []);
        assert_eq!(logged(&FakeTitles { own: None, version: Ok(None), banner: None }), [Message::BannerInstallCia]);
        assert_eq!(
            logged(&FakeTitles { own: None, version: Ok(Some(current - 1)), banner: Some(good) }),
            [Message::BannerInstallCia]
        );
        assert_eq!(
            logged(&FakeTitles { own: None, version: Ok(Some(current)), banner: Some(mono) }),
            [Message::BannerInstallCia]
        );
        assert_eq!(logged(&FakeTitles { own: None, version: Err(io::ErrorKind::Other.into()), banner: None }), []);
    }
}
