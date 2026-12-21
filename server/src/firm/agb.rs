//! What Luma3DS starts for a GBA-mode title.

use std::io;

use super::search::{self, CHUNK_BYTES, Needle};
use crate::card::read_capped;
use crate::platform::Fs;
use crate::roms::places::ini_value;

/// Luma3DS's settings, and the GBA mode it may load instead.
const CONFIG: &str = "/luma/config.ini";
const AGB_FIRM: &str = "/luma/agb.firm";
/// Luma3DS reads no more of its settings than this.
const CONFIG_MAX_BYTES: u64 = 0x2400;
const EXTERNAL_FIRMS: &str = "[boot]enable_external_firm_and_modules";
const ON: &str = "1";
const OFF: &str = "0";
/// The work folder open_agb_firm's build names.
const OPEN_AGB_FIRM_FOLDER: &[u8] = b"sdmc:/3ds/open_agb_firm";

/// What starts GBA-mode titles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaMode {
    /// The console's own, from NAND or the card.
    Nintendo,
    /// open_agb_firm, wrapped to stand in for it.
    OpenAgbFirm,
}

/// Luma3DS's choice; none when its settings do not say.
pub fn gba_mode(fs: &dyn Fs) -> Option<GbaMode> {
    let config = read_capped(fs, CONFIG, CONFIG_MAX_BYTES).ok()?;
    match ini_value(&String::from_utf8_lossy(&config), EXTERNAL_FIRMS)? {
        OFF => Some(GbaMode::Nintendo),
        ON => match fs.stat(AGB_FIRM) {
            Ok(_) => holds_open_agb_firm(fs)
                .ok()
                .map(|is_open| if is_open { GbaMode::OpenAgbFirm } else { GbaMode::Nintendo }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Some(GbaMode::Nintendo),
            Err(_) => None,
        },
        _ => None,
    }
}

/// Whether the FIRM on the card carries open_agb_firm's folder.
fn holds_open_agb_firm(fs: &dyn Fs) -> io::Result<bool> {
    let mut file = fs.open(AGB_FIRM)?;
    let size = file.size();
    let mut buffer = vec![0u8; CHUNK_BYTES];
    let find = |bytes: &[u8], starts: usize| {
        bytes.windows(OPEN_AGB_FIRM_FOLDER.len()).take(starts).position(|window| window == OPEN_AGB_FIRM_FOLDER)
    };
    let needle = Needle { keep: OPEN_AGB_FIRM_FOLDER.len(), find: &find };
    Ok(search::search(file.as_mut(), 0..size, &mut buffer, &needle)?.is_some())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::host::HostFs;

    /// A card holding `config` and, when given, `agb.firm`.
    fn card(name: &str, config: Option<&str>, firm: Option<&[u8]>) -> HostFs {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/agb-unit").join(name);
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("luma")).unwrap();
        config.into_iter().for_each(|text| std::fs::write(root.join("luma/config.ini"), text).unwrap());
        firm.into_iter().for_each(|bytes| std::fs::write(root.join("luma/agb.firm"), bytes).unwrap());
        HostFs::new(&root).unwrap()
    }

    fn settings(value: &str) -> String {
        format!(
            "[meta]\nconfig_version_major = 3\n\n[boot]\nautoboot_emunand = 0\nenable_external_firm_and_modules = {value}\n"
        )
    }

    /// A FIRM of `size` bytes with open_agb_firm's folder at `at`.
    fn wrapped(size: usize, at: usize) -> Vec<u8> {
        let mut bytes: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        bytes[..4].copy_from_slice(b"FIRM");
        bytes[at..at + OPEN_AGB_FIRM_FOLDER.len()].copy_from_slice(OPEN_AGB_FIRM_FOLDER);
        bytes
    }

    #[test]
    fn gba_mode_is_the_consoles_own_unless_luma_loads_open_agb_firm() {
        let nintendo = vec![0x5Au8; 3 * CHUNK_BYTES];
        // Across a chunk's end, and at the file's end.
        let straddling = wrapped(3 * CHUNK_BYTES, CHUNK_BYTES - 5);
        let last = wrapped(3 * CHUNK_BYTES, 3 * CHUNK_BYTES - OPEN_AGB_FIRM_FOLDER.len());
        let mode = |name: &str, value: &str, firm: Option<&[u8]>| gba_mode(&card(name, Some(&settings(value)), firm));
        assert_eq!(mode("no-firm", "1", None), Some(GbaMode::Nintendo));
        assert_eq!(mode("copy", "1", Some(&nintendo)), Some(GbaMode::Nintendo));
        assert_eq!(mode("straddling", "1", Some(&straddling)), Some(GbaMode::OpenAgbFirm));
        assert_eq!(mode("last", "1", Some(&last)), Some(GbaMode::OpenAgbFirm));
        assert_eq!(mode("off", "0", Some(&straddling)), Some(GbaMode::Nintendo));
    }

    #[test]
    fn gba_mode_is_unknown_without_luma_settings_that_say() {
        assert_eq!(gba_mode(&card("none", None, None)), None);
        assert_eq!(gba_mode(&card("other", Some(&settings("yes")), None)), None);
        assert_eq!(gba_mode(&card("absent", Some("[boot]\nautoboot_emunand = 0\n"), None)), None);
    }
}
