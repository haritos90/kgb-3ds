//! Validates a 3DS CBMD banner's stereo CWAV sound.

use std::io;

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
const CWAV_REF_DSP_ADPCM: u16 = 0x0300;
const CWAV_PCM16: u8 = 1;
const CWAV_DSP_ADPCM: u8 = 2;
const STEREO_CHANNELS: u32 = 2;
const CHANNEL_INFO_SIZE: u32 = 20;
const DSP_ADPCM_INFO_SIZE: u32 = 46;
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
fn read_at_exact(file: &mut dyn FileRead, mut offset: u32, mut buf: &mut [u8]) -> io::Result<bool> {
    while !buf.is_empty() {
        let n = file.read_at(u64::from(offset), buf)?;
        if n == 0 || n > buf.len() {
            return Ok(false);
        }
        let Ok(step) = u32::try_from(n) else { return Ok(false) };
        let Some(next) = offset.checked_add(step) else { return Ok(false) };
        offset = next;
        buf = &mut buf[n..];
    }
    Ok(true)
}

fn channel_bytes(encoding: u8, frames: u32) -> Option<u32> {
    if encoding == CWAV_PCM16 {
        frames.checked_mul(2)
    } else {
        let rem = frames % 14;
        (frames / 14).checked_mul(8).and_then(|n| n.checked_add(if rem == 0 { 0 } else { 1 + rem.div_ceil(2) }))
    }
}

fn valid_adpcm(ch_rel: u32, info_size: u32, buf: &[u8; 16]) -> bool {
    let adpcm_off = u32_le(buf, 12);
    u16_le(buf, 8) == CWAV_REF_DSP_ADPCM
        && adpcm_off >= CHANNEL_INFO_SIZE
        && ch_rel
            .checked_add(adpcm_off)
            .and_then(|at| at.checked_add(DSP_ADPCM_INFO_SIZE))
            .is_some_and(|end| end <= info_size)
}

/// Validates stereo channel info and sample layout in `INFO`.
#[inline(never)]
#[optimize(size)]
fn check_channels(
    file: &mut dyn FileRead,
    info_at: u32,
    info_size: u32,
    data_size: u32,
    encoding: u8,
    ch_bytes: u32,
) -> io::Result<bool> {
    let mut buf = [0u8; 16];
    let table_at = info_at + 0x1C;
    let table_end = 4 + STEREO_CHANNELS * 8;
    let mut refs = [0u32; 2];
    let mut starts = [0u32; 2];
    for ch in 0..2 {
        if !read_at_exact(file, table_at + 4 + (ch as u32) * 8, &mut buf[..8])? || u16_le(&buf, 0) != CWAV_REF_CHANNEL {
            return Ok(false);
        }
        let ref_off = u32_le(&buf, 4);
        let Some(ch_rel) = ref_off.checked_add(0x1C) else { return Ok(false) };
        if ref_off < table_end
            || ch_rel.checked_add(CHANNEL_INFO_SIZE).is_none_or(|end| end > info_size)
            || !read_at_exact(file, table_at + ref_off, &mut buf)?
            || u16_le(&buf, 0) != CWAV_REF_SAMPLES
            || (encoding == CWAV_DSP_ADPCM && !valid_adpcm(ch_rel, info_size, &buf))
        {
            return Ok(false);
        }
        let Some(rel) = u32_le(&buf, 4).checked_add(8) else { return Ok(false) };
        if !rel.is_multiple_of(SAMPLE_ALIGN) || rel.checked_add(ch_bytes).is_none_or(|end| end > data_size) {
            return Ok(false);
        }
        refs[ch] = ref_off;
        starts[ch] = rel;
    }
    let (lo_ref, hi_ref) = (refs[0].min(refs[1]), refs[0].max(refs[1]));
    let (lo, hi) = (starts[0].min(starts[1]), starts[0].max(starts[1]));
    Ok(lo_ref.checked_add(CHANNEL_INFO_SIZE).is_some_and(|end| end <= hi_ref) && lo + ch_bytes <= hi)
}

/// Validates a CBMD banner's stereo CWAV, surfacing I/O errors.
#[inline(never)]
#[optimize(size)]
fn check_stereo_cwav(file: &mut dyn FileRead) -> io::Result<bool> {
    let Ok(total) = u32::try_from(file.size()) else { return Ok(false) };
    let mut buf = [0u8; CBMD_HEADER];
    if total < CBMD_HEADER as u32 || !read_at_exact(file, 0, &mut buf)? || &buf[..4] != b"CBMD" {
        return Ok(false);
    }
    let sound = u32_le(&buf, CBMD_SOUND_AT);
    let Some(cwav_len) = total.checked_sub(sound) else { return Ok(false) };
    if sound < CBMD_HEADER as u32
        || !sound.is_multiple_of(SOUND_ALIGN)
        || cwav_len < CWAV_HEADER as u32
        || !cwav_len.is_multiple_of(4)
    {
        return Ok(false);
    }
    if !read_at_exact(file, sound, &mut buf[..CWAV_HEADER])? || &buf[..4] != b"CWAV" {
        return Ok(false);
    }
    if u16_le(&buf, 4) != CWAV_BOM
        || usize::from(u16_le(&buf, 6)) != CWAV_HEADER
        || u32_le(&buf, 12) != cwav_len
        || u16_le(&buf, 16) != 2
        || u16_le(&buf, 20) != CWAV_REF_INFO
        || u16_le(&buf, 32) != CWAV_REF_DATA
    {
        return Ok(false);
    }
    let (info_off, info_size) = (u32_le(&buf, 24), u32_le(&buf, 28));
    let (data_off, data_size) = (u32_le(&buf, 36), u32_le(&buf, 40));
    let (Some(info_end), Some(data_end)) = (info_off.checked_add(info_size), data_off.checked_add(data_size)) else {
        return Ok(false);
    };
    if info_off < CWAV_HEADER as u32
        || !info_off.is_multiple_of(4)
        || info_size < 0x20
        || info_end > cwav_len
        || data_off < info_end
        || !data_off.is_multiple_of(SAMPLE_ALIGN)
        || data_size < 8
        || data_end != cwav_len
    {
        return Ok(false);
    }
    let Some(info_at) = sound.checked_add(info_off) else { return Ok(false) };
    if !read_at_exact(file, info_at, &mut buf[..0x20])? || &buf[..4] != b"INFO" || u32_le(&buf, 4) != info_size {
        return Ok(false);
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
        return Ok(false);
    }
    let Some(ch_bytes) = channel_bytes(encoding, frames) else { return Ok(false) };
    if !check_channels(file, info_at, info_size, data_size, encoding, ch_bytes)? {
        return Ok(false);
    }
    let Some(data_at) = sound.checked_add(data_off) else { return Ok(false) };
    Ok(read_at_exact(file, data_at, &mut buf[..8])? && &buf[..4] == b"DATA" && u32_le(&buf, 4) == data_size)
}

/// True when `file` holds a valid CBMD with stereo CWAV.
#[inline(never)]
#[optimize(size)]
pub fn is_stereo_cwav(file: &mut dyn FileRead) -> bool {
    check_stereo_cwav(file).unwrap_or(false)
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
    match titles.open_exefs(id, media, ExefsPart::Banner) {
        Ok(mut file) => match check_stereo_cwav(file.as_mut()) {
            Ok(false) => {}
            Ok(true) | Err(_) => return,
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return,
    }
    state.log(if own.is_some() { Note::banner_invalid() } else { Note::banner_install_cia() });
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

    struct ErrFile(io::ErrorKind);

    impl FileRead for ErrFile {
        fn size(&self) -> u64 {
            0x200
        }

        fn read_at(&mut self, _: u64, _: &mut [u8]) -> io::Result<usize> {
            Err(self.0.into())
        }
    }

    struct OverReadFile;

    impl FileRead for OverReadFile {
        fn size(&self) -> u64 {
            0x200
        }

        fn read_at(&mut self, _: u64, buffer: &mut [u8]) -> io::Result<usize> {
            Ok(buffer.len() + 1)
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
        let adpcm_extra = if encoding == CWAV_DSP_ADPCM { channels * DSP_ADPCM_INFO_SIZE } else { 0 };
        let info_size = (0x20 + channels * 28 + adpcm_extra).next_multiple_of(32);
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
        let adpcm_base = 4 + (channels as usize) * 28;
        for ch in 0..channels as usize {
            let ref_off = 4 + (channels as usize) * 8 + ch * 20;
            write_u16(&mut cwav, table + 4 + ch * 8, CWAV_REF_CHANNEL);
            write_u32(&mut cwav, table + 8 + ch * 8, ref_off as u32);
            write_u16(&mut cwav, table + ref_off, CWAV_REF_SAMPLES);
            write_u32(&mut cwav, table + ref_off + 4, 0x18 + (ch as u32) * ch_bytes);
            if encoding == CWAV_DSP_ADPCM {
                let adpcm_at = adpcm_base + ch * (DSP_ADPCM_INFO_SIZE as usize);
                write_u16(&mut cwav, table + ref_off + 8, CWAV_REF_DSP_ADPCM);
                write_u32(&mut cwav, table + ref_off + 12, (adpcm_at - ref_off) as u32);
            }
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

    enum FakeBanner {
        Bytes(Vec<u8>),
        ReadErr(io::ErrorKind),
        OpenErr(io::ErrorKind),
    }

    struct FakeTitles {
        own: Option<(u64, Media)>,
        version: io::Result<Option<u16>>,
        banner: FakeBanner,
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
            if part != ExefsPart::Banner {
                return Err(io::ErrorKind::NotFound.into());
            }
            match &self.banner {
                FakeBanner::Bytes(bytes) => Ok(Box::new(MemFile(bytes.clone()))),
                FakeBanner::ReadErr(kind) => Ok(Box::new(ErrFile(*kind))),
                FakeBanner::OpenErr(kind) => Err((*kind).into()),
            }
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
    fn rejects_bad_adpcm_info_unaligned_info_and_overlapping_channels() {
        let ch0 = 0x90 + 0x40 + 0x1C + 20;
        let adpcm = build_banner(2, CWAV_DSP_ADPCM, 0, 32_000, 56);
        let mut bad_type = adpcm.clone();
        write_u16(&mut bad_type, ch0 + 8, 0);
        assert!(!is_stereo_cwav(&mut MemFile(bad_type)));
        let mut adpcm_overlap = adpcm.clone();
        write_u32(&mut adpcm_overlap, ch0 + 12, 16);
        assert!(!is_stereo_cwav(&mut MemFile(adpcm_overlap)));
        let mut adpcm_oob = adpcm.clone();
        write_u32(&mut adpcm_oob, ch0 + 12, 99);
        assert!(!is_stereo_cwav(&mut MemFile(adpcm_oob)));
        let mut adpcm_max = adpcm;
        write_u32(&mut adpcm_max, ch0 + 12, u32::MAX);
        assert!(!is_stereo_cwav(&mut MemFile(adpcm_max)));

        let mut overlap = build_banner(2, CWAV_PCM16, 0, 32_000, 32);
        let table = 0x90 + 0x40 + 0x1C;
        write_u32(&mut overlap, table + 16, 28);
        write_u16(&mut overlap, table + 28, CWAV_REF_SAMPLES);
        write_u32(&mut overlap, table + 32, 0x58);
        assert!(!is_stereo_cwav(&mut MemFile(overlap)));

        let mut in_table = build_banner(2, CWAV_PCM16, 0, 32_000, 32);
        write_u32(&mut in_table, table + 8, 12);
        assert!(!is_stereo_cwav(&mut MemFile(in_table)));

        let base = build_banner(2, CWAV_PCM16, 0, 32_000, 32);
        let mut unaligned_info = base[..0x90 + 0x40].to_vec();
        unaligned_info.extend([0, 0]);
        unaligned_info.extend(&base[0x90 + 0x40..0x90 + 0xA0]);
        unaligned_info.extend([0u8; 0x1E]);
        unaligned_info.extend(&base[0x90 + 0xA0..]);
        let info_len = (unaligned_info.len() - 0x90) as u32;
        write_u32(&mut unaligned_info, 0x90 + 12, info_len);
        write_u32(&mut unaligned_info, 0x90 + 24, 0x42);
        write_u32(&mut unaligned_info, 0x90 + 36, 0xC0);
        assert!(!is_stereo_cwav(&mut MemFile(unaligned_info)));
    }

    #[test]
    fn read_at_overread_returns_false_without_panicking() {
        assert!(!read_at_exact(&mut OverReadFile, 0, &mut [0u8; 8]).unwrap());
        assert!(!check_stereo_cwav(&mut OverReadFile).unwrap());
    }

    #[test]
    fn check_own_warns_only_when_banner_or_cia_needs_attention() {
        let good = build_banner(2, CWAV_PCM16, 0, 32_000, 32);
        let mono = build_banner(1, CWAV_PCM16, 0, 32_000, 32);
        let current = Version::parse(crate::VERSION).and_then(Version::to_title).unwrap();
        let own = Some((title_id::OWN, Media::Sd));
        let ok_ver = || Ok(Some(current));
        let not_found = || FakeBanner::OpenErr(io::ErrorKind::NotFound);
        let transient_open = || FakeBanner::OpenErr(io::ErrorKind::Other);
        let transient_read = || FakeBanner::ReadErr(io::ErrorKind::Other);

        assert_eq!(logged(&FakeTitles { own, version: ok_ver(), banner: FakeBanner::Bytes(good.clone()) }), []);
        assert_eq!(
            logged(&FakeTitles { own, version: ok_ver(), banner: FakeBanner::Bytes(mono.clone()) }),
            [Message::BannerInvalid]
        );
        assert_eq!(logged(&FakeTitles { own, version: ok_ver(), banner: not_found() }), [Message::BannerInvalid]);
        assert_eq!(logged(&FakeTitles { own, version: ok_ver(), banner: transient_open() }), []);
        assert_eq!(logged(&FakeTitles { own, version: ok_ver(), banner: transient_read() }), []);

        assert_eq!(logged(&FakeTitles { own: None, version: ok_ver(), banner: FakeBanner::Bytes(good.clone()) }), []);
        assert_eq!(
            logged(&FakeTitles { own: None, version: Ok(None), banner: not_found() }),
            [Message::BannerInstallCia]
        );
        assert_eq!(
            logged(&FakeTitles { own: None, version: Ok(Some(current - 1)), banner: FakeBanner::Bytes(good) }),
            [Message::BannerInstallCia]
        );
        assert_eq!(
            logged(&FakeTitles { own: None, version: ok_ver(), banner: FakeBanner::Bytes(mono) }),
            [Message::BannerInstallCia]
        );
        assert_eq!(
            logged(&FakeTitles { own: None, version: ok_ver(), banner: not_found() }),
            [Message::BannerInstallCia]
        );
        assert_eq!(logged(&FakeTitles { own: None, version: ok_ver(), banner: transient_open() }), []);
        assert_eq!(logged(&FakeTitles { own: None, version: ok_ver(), banner: transient_read() }), []);
        assert_eq!(
            logged(&FakeTitles { own: None, version: Err(io::ErrorKind::Other.into()), banner: not_found() }),
            []
        );
    }
}
