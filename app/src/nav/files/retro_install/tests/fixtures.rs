//! KCT and SD title fixtures for retro ROM installation tests.

use std::io;

use server::platform::{Media, Named, Probed, Stage, Title};
use server::titles::kept::Build;
use server::titles::listing::{Details, Found, TitleSource};
use server::wrap::kct::{EXHEADER_BYTES, FLAG_BLZ_COMPRESSED, FLAG_HAS_EXHEADER_ACDESC, FORMAT_VERSION, MAGIC};
use sha2::{Digest, Sha256};

use crate::platform::Platform;
use crate::tests::Bench;
use crate::whole::FsExt;

/// Writes a valid cached `<core>.kct` template into `/3ds/kgb/cores`.
pub(super) fn seed_kct(sd: &dyn server::platform::Fs, core: &str, systems: &str) {
    let services = ["APT:U", "fs:USER", "ps:ps", "soc:U"];
    let mut exheader = [0u8; EXHEADER_BYTES];
    exheader[0x00D] = 0x03;
    exheader[0x00E..0x010].copy_from_slice(&2u16.to_le_bytes());
    exheader[0x208..0x20C].copy_from_slice(&2u32.to_le_bytes());
    for (slot, service) in services.iter().enumerate() {
        for base in [0x250usize, 0x650usize] {
            let at = base + slot * 8;
            exheader[at..at + service.len()].copy_from_slice(service.as_bytes());
        }
    }
    let meta = format!(
        "core={core}\n\
         core_rev=c0d68b5558324305da54bd5d1a31af66c4b0bf5a\n\
         core_ver=1\n\
         license=GPL-2.0\n\
         ra_rev=25c29457b6d21076e1c79d9b3b07d63945a24301\n\
         sac_services=APT:U,fs:USER,ps:ps,soc:U\n\
         systems={systems}\n"
    );
    let code: Vec<u8> = (0..4096).map(|i| ((i * 29 + 7) % 251) as u8).collect();
    let flags = FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC;
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&16_384u32.to_le_bytes());
    out.extend_from_slice(&(code.len() as u32).to_le_bytes());
    out.extend_from_slice(&(exheader.len() as u32).to_le_bytes());
    out.extend_from_slice(&(meta.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&Sha256::digest(&code));
    out.extend_from_slice(&Sha256::digest(exheader));
    out.extend_from_slice(meta.as_bytes());
    out.extend_from_slice(&exheader);
    out.extend_from_slice(&code);
    let path = server::wrap::cache_fs::default_kct_path(core).unwrap();
    sd.mkdirs(server::paths::parent(&path)).unwrap();
    sd.write_all(&path, &out).unwrap();
}

struct SeedSource<'a> {
    titles: &'a [Title],
    lacks_nand: bool,
}

impl TitleSource for SeedSource<'_> {
    fn builds(&self, media: Media) -> io::Result<Vec<Build>> {
        if self.lacks_nand && media == Media::Nand {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(self
            .titles
            .iter()
            .filter(|title| title.media == Some(media))
            .map(|title| Build { id: title.id, media, version: title.version, size: title.size })
            .collect())
    }

    fn build(&self, id: u64, media: Media) -> io::Result<Option<Build>> {
        Ok(self.titles.iter().find(|title| title.id == id && title.media == Some(media)).map(|title| Build {
            id: title.id,
            media,
            version: title.version,
            size: title.size,
        }))
    }

    fn named(&self, build: &Build) -> io::Result<Named> {
        let title = self
            .titles
            .iter()
            .find(|title| title.id == build.id && title.media == Some(build.media))
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        Ok(Named { name: title.name.clone(), ..Named::default() })
    }

    fn details(&self, _build: &Build) -> Details {
        Details::default()
    }
}

fn seed_titles_inner(bench: &Bench, titles: &[Title], lacks_nand: bool) {
    let listing = bench.fake.listing();
    listing.forget();
    for title in titles {
        bench.fake.host.add_title(title.clone());
    }
    let source = SeedSource { titles, lacks_nand };
    let listed = listing.list(&source, None);
    assert_eq!(listed.is_err(), lacks_nand);
    while let Some(task) = listing.next() {
        let found = if task.stage == Stage::Named {
            Found::Named(source.named(&task.build).ok())
        } else {
            let starts = titles
                .iter()
                .find(|title| title.id == task.build.id && title.media == Some(task.build.media))
                .and_then(|title| title.starts.as_deref())
                .map(|starts| Probed { path: starts.path.clone(), runner: starts.runner.clone() });
            Found::Details { details: Details::default(), installed: None, starts }
        };
        listing.take(&task, found);
    }
    listing.check_games(Some(bench.app.sd.as_ref()));
}

/// Seeds `titles` into `HostSystem` and `Listing`, including `starts`.
pub(super) fn seed_sd_titles(bench: &Bench, titles: &[Title]) {
    seed_titles_inner(bench, titles, false);
}

/// Seeds SD `titles` while NAND listing fails (`Known::Sd`).
pub(super) fn seed_sd_titles_only(bench: &Bench, titles: &[Title]) {
    seed_titles_inner(bench, titles, true);
}
