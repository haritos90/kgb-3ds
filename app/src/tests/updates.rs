//! A console running as an installed title, online.

use std::time::Instant;

use ed25519_compact::{KeyPair, Seed};
use server::bytes::hex;
use server::config::{AppUpdates, Settings};
use server::games::check::TABLE as GAMES;
use server::homebrew::fetch::{DATA_BASE, HASH_NAME, TABLE_NAME};
use server::homebrew::icons::ICONS_NAME;
use server::homebrew::latest::LATEST_URL;
use server::homebrew::update::PACKAGE_NAME;
use server::period::UPDATE_CHECK_SETTLE;
use server::signature::{Key, Keys, signature_path};
use server::state::{Finished, JobEnd, Kind, Transfer};
use sha2::{Digest, Sha256};

use super::{Bench, Fake, Served, SlowFs, answered};
use crate::tests::wait_some;

/// The title the bench console runs as.
pub const OWN: u64 = 0x0004_0000_0009_9D00;
pub const NEWER: &str = "99.0.0";

/// Stands in for the release key, which stays private.
pub fn stand_in() -> KeyPair {
    KeyPair::from_seed(Seed::new([7; Seed::BYTES]))
}

/// Stands in for the homebrew table's key, which stays private.
pub fn table_signer() -> KeyPair {
    KeyPair::from_seed(Seed::new([8; Seed::BYTES]))
}

/// Stands in for the games table's key, which stays private.
pub fn games_signer() -> KeyPair {
    KeyPair::from_seed(Seed::new([9; Seed::BYTES]))
}

/// Stands in for the retro catalog index key.
pub fn retro_signer() -> KeyPair {
    KeyPair::from_seed(Seed::new([10; Seed::BYTES]))
}

/// Stands in for the store extras index key.
pub fn extras_signer() -> KeyPair {
    KeyPair::from_seed(Seed::new([11; Seed::BYTES]))
}

/// The keys the stand-ins sign for.
pub fn trusted() -> Keys {
    Keys { release: Key(*stand_in().pk), table: Key(*table_signer().pk), games: Key(*games_signer().pk) }
}

/// A made-up app's row in the homebrew table.
pub fn row(name: &str, version: &str, ids: &str, files: &str) -> String {
    let app = "0123456789abcdef0123456789abcdef";
    format!("{name}\t{version}\t2026-05-01\t{ids}\t{files}\tPat\tapp\tmit\t4\tA test.\t{app}\t\n")
}

/// The homebrew table of `rows`, as `signer` published it.
pub fn table_site(rows: &str, signer: &KeyPair) -> Served {
    published(table_of(rows).into_bytes(), [DATA_BASE, HASH_NAME, TABLE_NAME], signer)
}

/// The homebrew table of `rows`, as the card keeps it.
pub fn table_of(rows: &str) -> String {
    let header = "name\tversion\treleased\tids\tfiles\tauthor\tcategories\tlicence\tstars\tdescription\tapp\tsaves";
    format!("{header}\n{rows}")
}

/// An icon as published: half red, half clear.
pub const ICON: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x000\0\0\x000\x01\x03\0\0\0m\xcck\xc4\
\0\0\0\x06PLTE\0\0\0\xff\0\0\x1b\xff\x8d\"\0\0\0\x01tRNS\0@\xe6\xd8f\
\0\0\0\x12IDATx\xdac\xf8\xff\xff?\x03\x10\x8cR\xd4\xa1\0\xffz\x8fq\x9a\xbf3k\0\0\0\0IEND\xaeB`\x82";

/// The file with an `ICON` for each app in `names`.
pub fn icons_of(names: &[&str]) -> Vec<u8> {
    let mut keys: Vec<Vec<u8>> = names.iter().map(|name| Sha256::digest(name)[..8].to_vec()).collect();
    keys.sort_unstable();
    let (count, size) = (names.len() as u32, ICON.len() as u32);
    let entries = (0..).zip(keys).flat_map(|(n, key): (u32, _)| {
        let at = 8 + 16 * count + size * n;
        [key, at.to_le_bytes().to_vec(), size.to_le_bytes().to_vec()].concat()
    });
    [b"UHI1", &count.to_le_bytes()[..], &entries.collect::<Vec<u8>>(), &ICON.repeat(names.len())].concat()
}

/// `table_site` with an icon for each app in `names`.
pub fn icon_site(rows: &str, names: &[&str], signer: &KeyPair) -> Served {
    let (mut site, icons) = (table_site(rows, signer), icons_of(names));
    let named = hex(&Sha256::digest(&icons)[..16]);
    site[0].1.extend(format!("signed\t1795700000\nicons\t{}\n", named.to_ascii_lowercase()).bytes());
    site[1].1 = signer.sk.sign(&site[0].1, None).to_vec();
    site.push((format!("{DATA_BASE}/{ICONS_NAME}"), icons));
    site
}

/// The games table's first line.
pub const GAMES_HEADER: &str =
    "title\tkind\tupdate\tdlc\treleased\tgenres\tfeatures\tlanguages\tplatform\tname\tpublisher\tproduct";

/// A made-up game's row in the games table.
pub fn game_row(name: &str, id: u64, publisher: &str) -> String {
    format!("{id:016X}\tgame\t\t\t15549\tpuzzle\t\ten\tcard_download\t{name}\t{publisher}\t\n")
}

/// The games table of `rows`, as `signer` published it.
pub fn games_site(rows: &str, signer: &KeyPair) -> Served {
    published(format!("{GAMES_HEADER}\n{rows}").into_bytes(), [GAMES.base, GAMES.hash_name, GAMES.name], signer)
}

/// `table` with its signed hash, named as `[base, hash, table]`.
fn published(table: Vec<u8>, [base, hash_name, name]: [&str; 3], signer: &KeyPair) -> Served {
    let hash = format!("{}\n", hex(&Sha256::digest(&table)).to_ascii_lowercase()).into_bytes();
    let signature = signer.sk.sign(&hash, None).to_vec();
    let at = |name: &str| format!("{base}/{name}");
    vec![(at(hash_name), hash), (signature_path(&at(hash_name)), signature), (at(name), table)]
}

/// A package of the running title, sized by its header.
pub fn package() -> Vec<u8> {
    let content = 640;
    let mut bytes = vec![0xAB; 0x2240 + content];
    bytes[..0x2040].fill(0);
    bytes[..4].copy_from_slice(&0x2020u32.to_le_bytes());
    bytes[0x10..0x14].copy_from_slice(&0x200u32.to_le_bytes());
    bytes[0x18..0x20].copy_from_slice(&(content as u64).to_le_bytes());
    bytes[0x2040..0x2044].copy_from_slice(&0x10004u32.to_be_bytes());
    bytes[0x21CC..0x21D4].copy_from_slice(&OWN.to_be_bytes());
    bytes
}

/// Where the release `version` has `file`.
fn release_url(version: &str, file: &str) -> String {
    LATEST_URL.replace("latest/download/version.txt", &format!("download/v{version}/{file}"))
}

/// Where the release `version` has its version file's signature.
pub fn signature_url(version: &str) -> String {
    release_url(version, "version.txt.sig")
}

/// Where the release `version` has its package.
pub fn package_url(version: &str) -> String {
    release_url(version, PACKAGE_NAME)
}

/// The release `version` of `bytes`, as `signer` published it.
pub fn site(version: &str, bytes: &[u8], signer: &KeyPair) -> Served {
    let file = format!("{version}\t{}\n", hex(&Sha256::digest(bytes)));
    let signature = signer.sk.sign(file.as_bytes(), None).to_vec();
    vec![
        (LATEST_URL.into(), file.into_bytes()),
        (signature_url(version), signature),
        (package_url(version), bytes.to_vec()),
    ]
}

/// A launch with `updates` set, the tables' checks off.
pub fn launched(name: &str, updates: AppUpdates, fake: Fake) -> Bench {
    let settings = Settings { app_check: updates, has_list_check: false, has_games_check: false, ..answered() };
    Bench::on_console(name, &settings, fake)
}

impl Bench {
    /// A tick once the launch has settled, online, nothing edited.
    pub fn tick(&self) {
        self.app.install_when_free();
        self.app.tick_homebrew(true, Instant::now() + UPDATE_CHECK_SETTLE);
    }

    pub fn asked(&self) -> Vec<String> {
        self.fake.asked.lock().unwrap().clone()
    }

    /// How the download job ended, if one ran.
    pub fn download_end(&self) -> Option<JobEnd> {
        self.app.state.finished().into_iter().find_map(|finished| match finished {
            Finished::Job(ended) if ended.job.kind == Kind::Download => Some(ended.end),
            _ => None,
        })
    }

    /// Waits for the release's install; whether it went in.
    pub fn installed(&self) -> bool {
        let ended = || self.app.state.finished_installs().into_iter().find(|install| install.name == PACKAGE_NAME);
        wait_some(ended, "the install never ended").is_ok()
    }
}

/// The app started again on `bench`'s card, online to `site`.
pub fn restarted(bench: &Bench, site: Served) -> Bench {
    let fake = std::sync::Arc::new(Fake::installed(OWN, site));
    let app = crate::app::App::trusting(fake.clone(), bench.app.sd.clone(), trusted());
    Bench::with(app, fake)
}

/// Cancels every check's row whenever `card` opens a file.
pub fn cancel_checks(card: &SlowFs, app: &crate::app::App) {
    let state = app.state.clone();
    card.open_gate.watch(move || {
        let is_check = |row: &&std::sync::Arc<Transfer>| row.job().kind == Kind::Check;
        state.with_transfers(|list| list.iter().filter(is_check).for_each(|row| row.cancel()));
    });
}
