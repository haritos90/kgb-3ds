//! Links through made-up sites, against a stand-in console.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::super::prefix::cia;
use super::*;
use crate::config::Settings;
use crate::host::{HostFs, HostSystem, Site};
use crate::platform::{Fs, Space, Titles};
use crate::state::{FinishedInstall, Kind, Phase, State, Subject, Transfer};
use crate::title_id;

const TITLE: u64 = 0x0004_0000_00AB_C000;
const SITE: &str = "http://192.168.1.20";
/// The console's own address in these tests.
const OWN: &str = "192.168.1.30";
/// A CIA header's content size, little-endian.
const CONTENT_SIZE_AT: usize = 0x18;

struct Rig {
    installer: Arc<Installer>,
    system: Arc<HostSystem>,
    state: Arc<State>,
    root: PathBuf,
    /// The stand-in card this rig runs against.
    fs: Arc<dyn Fs>,
}

fn rig(name: &str) -> Rig {
    rig_with(name, None)
}

fn rig_with(name: &str, space: Option<Space>) -> Rig {
    let root = rig_root(name);
    let fs = HostFs::new(&root).unwrap();
    let fs = match space {
        Some(space) => fs.with_space(space),
        None => fs,
    };
    rig_on(root, Arc::new(fs))
}

/// An empty folder for the rig `name`.
fn rig_root(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit").join(format!("link-{name}"));
    std::fs::remove_dir_all(&root).ok();
    root
}

/// A rig over `fs`, whose files are under `root`.
fn rig_on(root: PathBuf, fs: Arc<dyn Fs>) -> Rig {
    let mut system = HostSystem::default();
    system.info.ip = OWN.into();
    let system = Arc::new(system);
    let state = State::new(Settings::default());
    let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
    Rig { installer, system, state, root, fs }
}

impl Rig {
    fn serve(&self, link: &str, site: Site) {
        self.system.sites.serve(link, site);
    }

    fn body(&self, link: &str, bytes: &[u8], length: Option<u64>) {
        self.serve(link, Site::Body { bytes: bytes.to_vec(), length });
    }

    /// Sends `text` and waits until every link ended.
    fn send(&self, text: &str) -> Vec<Verdict> {
        let verdicts = self.installer.install_links(text).unwrap();
        self.settle();
        verdicts
    }

    fn settle(&self) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while self.state.is_installing() {
            assert!(Instant::now() < deadline, "a link never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// How the newest install of `name` ended.
    #[expect(clippy::panic, reason = "test helper fails the test")]
    fn ended(&self, name: &str) -> FinishedInstall {
        let installs = self.state.finished_installs();
        installs.into_iter().rfind(|install| install.name == name).unwrap_or_else(|| panic!("{name} never ended"))
    }

    fn failure(&self, name: &str) -> Option<Failure> {
        self.ended(name).failure.map(|fault| fault.failure)
    }

    fn exists(&self, path: &str) -> bool {
        self.root.join(path.trim_start_matches('/')).exists()
    }

    fn installed(&self) -> Vec<u64> {
        self.system.titles(false).unwrap().iter().map(|title| title.id).collect()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.installer.stop();
        std::fs::remove_dir_all(&self.root).ok();
    }
}

/// The whole log as English lines.
fn log_lines(state: &State) -> Vec<String> {
    state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(lang::Language::DEFAULT.locale())).collect())
}

fn ticket(title: u64) -> Vec<u8> {
    let mut bytes = vec![0; 0x350];
    bytes[..4].copy_from_slice(&0x0001_0004u32.to_be_bytes());
    bytes[0x1DC..0x1E4].copy_from_slice(&title.to_be_bytes());
    bytes
}

/// A CIA whose header promises `content` bytes, maybe unsent.
fn promising(content: u64) -> Vec<u8> {
    let mut bytes = cia(TITLE);
    bytes[CONTENT_SIZE_AT..CONTENT_SIZE_AT + 8].copy_from_slice(&content.to_le_bytes());
    bytes
}

fn homebrew(magic: [u8; 4], size: usize) -> Vec<u8> {
    let mut bytes = vec![7; size];
    bytes[..4].copy_from_slice(&magic);
    bytes
}

/// A program of `size` bytes that loads whole: all code.
fn program(size: usize) -> Vec<u8> {
    let mut bytes = homebrew(*b"3DSX", size);
    // A 32-byte header, then no relocations in any segment.
    bytes[4..56].fill(0);
    bytes[4..8].copy_from_slice(&[32, 0, 8, 0]);
    let code = u32::try_from(size - 56).unwrap();
    bytes[0x10..0x14].copy_from_slice(&code.to_le_bytes());
    bytes
}

#[test]
fn a_cia_installs_by_its_content_whatever_its_name() {
    let rig = rig("cia");
    let link = format!("{SITE}/get.php?id=7");
    rig.body(&link, &cia(TITLE), Some(cia(TITLE).len() as u64));
    let verdicts = rig.send(&link);
    assert!(verdicts[0].refused.is_none());
    assert_eq!(rig.failure("get.php"), None);
    assert_eq!(rig.installed(), [TITLE]);
    assert_eq!(*rig.system.installed.lock().unwrap(), cia(TITLE));
}

#[test]
fn tickets_and_homebrew_take_their_places() {
    let rig = rig("kinds");
    rig.body(&format!("{SITE}/t"), &ticket(TITLE), None);
    rig.body(&format!("{SITE}/dl/My%20App.3dsx?raw=1"), &program(5000), Some(5000));
    rig.body(&format!("{SITE}/dl/My%20App.smdh"), &homebrew(*b"SMDH", 0x36C0), None);
    std::fs::create_dir_all(rig.root.join("3ds/tool")).unwrap();
    std::fs::write(rig.root.join("3ds/tool/tool.3dsx"), b"old").unwrap();
    rig.body(&format!("{SITE}/tool.3dsx"), &program(64), None);
    let text = format!("{SITE}/t\n{SITE}/dl/My%20App.3dsx?raw=1\n{SITE}/dl/My%20App.smdh\n{SITE}/tool.3dsx");
    rig.send(&text);
    assert_eq!(rig.failure("t"), None);
    assert_eq!(rig.installed(), [TITLE]);
    assert_eq!(rig.failure("My App.3dsx"), None);
    assert_eq!(std::fs::read(rig.root.join("3ds/My App.3dsx")).unwrap(), program(5000));
    assert_eq!(std::fs::read(rig.root.join("3ds/My App.smdh")).unwrap(), homebrew(*b"SMDH", 0x36C0));
    assert_eq!(std::fs::read(rig.root.join("3ds/tool/tool.3dsx")).unwrap(), program(64));
    assert!(!rig.exists("/3ds/tool.3dsx"));
    std::fs::write(rig.root.join("...3dsx"), b"kept").unwrap();
    rig.body(&format!("{SITE}/...x"), &program(64), None);
    rig.send(&format!("{SITE}/...x"));
    assert_eq!(std::fs::read(rig.root.join("...3dsx")).unwrap(), b"kept");
    assert_eq!(std::fs::read(rig.root.join("3ds/...3dsx")).unwrap(), program(64));
}

#[test]
fn a_link_never_brings_this_app_though_it_runs_as_a_program() {
    let rig = rig("ours");
    assert_eq!(rig.system.own_title(), None);
    // Its update title would run in its place.
    let update = title_id::OWN | 0xE_0000_0000;
    for (name, package) in
        [("own.cia", cia(title_id::OWN)), ("update.cia", cia(update)), ("ticket.tik", ticket(title_id::OWN))]
    {
        let link = format!("{SITE}/{name}");
        rig.body(&link, &package, Some(package.len() as u64));
        rig.send(&link);
        assert_eq!(rig.failure(name), Some(Failure::UnsignedRelease), "{name}");
    }
    assert!(rig.installed().is_empty());
}

#[test]
fn a_cut_program_or_an_icon_of_another_size_leaves_the_old_file() {
    let rig = rig("whole");
    std::fs::create_dir_all(rig.root.join("3ds")).unwrap();
    let names = ["cut.3dsx", "short.smdh", "long.smdh"];
    for name in names {
        std::fs::write(rig.root.join("3ds").join(name), b"old").unwrap();
    }
    rig.body(&format!("{SITE}/cut.3dsx"), &program(5000)[..3000], None);
    rig.body(&format!("{SITE}/short.smdh"), &homebrew(*b"SMDH", 0x1000), None);
    rig.body(&format!("{SITE}/long.smdh"), &homebrew(*b"SMDH", 0x36C1), None);
    rig.send(&names.map(|name| format!("{SITE}/{name}")).join("\n"));
    let failures = [Failure::NotAProgram, Failure::ConnectionClosed, Failure::TooLarge];
    for (name, failure) in names.into_iter().zip(failures) {
        assert_eq!(rig.failure(name), Some(failure), "{name}");
        assert_eq!(std::fs::read(rig.root.join("3ds").join(name)).unwrap(), b"old", "{name}");
        assert!(!rig.exists(&format!("/3ds/{name}.kgb-part")), "{name}");
    }
}

#[test]
fn other_kinds_are_refused_unwritten() {
    let rig = rig("others");
    for (name, bytes) in
        [("a.zip", b"PK\x03\x04rest".to_vec()), ("page", b"<!DOCTYPE html>".to_vec()), ("tiny", vec![0x20])]
    {
        rig.body(&format!("{SITE}/{name}"), &bytes, None);
        rig.send(&format!("{SITE}/{name}"));
        assert_eq!(rig.failure(name), Some(Failure::UnsupportedPackage), "{name}");
    }
    assert!(rig.installed().is_empty());
    assert_eq!(std::fs::read_dir(rig.root.join("3ds")).unwrap().count(), 1);
}

#[test]
fn redirects_stop_at_fbis_limit() {
    let rig = rig("redirects");
    let hop = |chain: &str, n: usize| format!("{SITE}/{chain}{n}");
    for (chain, hops) in [("ok", MOST_REDIRECTS), ("over", MOST_REDIRECTS + 1)] {
        for n in 0..hops {
            rig.serve(&hop(chain, n), Site::Moved(format!("/{chain}{}", n + 1)));
        }
        rig.body(&hop(chain, hops), &cia(TITLE), None);
    }
    rig.send(&hop("ok", 0));
    assert_eq!(rig.failure("ok0"), None);
    rig.send(&hop("over", 0));
    assert_eq!(rig.failure("over0"), Some(Failure::TooManyRedirects));
    assert!(!rig.system.sites.asked().contains(&hop("over", MOST_REDIRECTS + 1)));
    let far = format!("/{}", "a".repeat(MOST_LINK_BYTES));
    rig.serve(&format!("{SITE}/far"), Site::Moved(far.clone()));
    rig.send(&format!("{SITE}/far"));
    assert_eq!(rig.failure("far"), Some(Failure::LinkTooLong));
    assert!(!rig.system.sites.asked().contains(&format!("{SITE}{far}")));
}

#[test]
fn redirects_cross_between_http_and_https_but_go_nowhere_else() {
    let rig = rig("schemes");
    rig.serve("https://files.example.com/app", Site::Moved("http://mirror.example.com/app".into()));
    rig.serve("http://mirror.example.com/app", Site::Moved("https://cdn.example.com/app.cia".into()));
    rig.body("https://cdn.example.com/app.cia", &cia(TITLE), None);
    rig.serve("https://files.example.com/ftp", Site::Moved("ftp://files.example.com/app.cia".into()));
    rig.serve("https://files.example.com/home", Site::Moved("http://127.0.0.1:8080/app.cia".into()));
    rig.serve("https://files.example.com/self", Site::Moved(format!("http://{OWN}/app.cia")));
    rig.send("https://files.example.com/app\nhttps://files.example.com/ftp");
    rig.send("https://files.example.com/home\nhttps://files.example.com/self");
    assert_eq!(rig.failure("app"), None);
    let ftp = rig.ended("ftp").failure.unwrap();
    assert_eq!(
        (ftp.failure, ftp.detail.as_deref()),
        (Failure::LinkUnsupported, Some("ftp://files.example.com/app.cia"))
    );
    assert_eq!(rig.failure("home"), Some(Failure::LinkToConsole));
    assert_eq!(rig.failure("self"), Some(Failure::LinkToConsole));
    assert!(!rig.system.sites.asked().iter().any(|link| link.contains("127.0.0.1") || link.contains(OWN)));
}

#[test]
fn sizes_come_from_the_site_or_the_header_and_meet_the_room() {
    let space = Space { free: 64 * 1024, total: 1 << 30 };
    let rig = rig_with("sizes", Some(space));
    rig.body(&format!("{SITE}/plain.cia"), &cia(TITLE), None);
    let mut padded = cia(TITLE);
    padded.resize(0x4000, 0);
    rig.body(&format!("{SITE}/stated.cia"), &padded, Some(1 << 20));
    rig.body(&format!("{SITE}/promising.cia"), &promising(1 << 20), None);
    rig.body(&format!("{SITE}/big.3dsx"), &program(64), Some(1 << 20));
    rig.body(&format!("{SITE}/endless.3dsx"), &program(80 * 1024), None);
    rig.body(&format!("{SITE}/big.smdh"), &homebrew(*b"SMDH", 0x36C1), Some(0x36C1));
    rig.send(&format!("{SITE}/plain.cia"));
    assert_eq!(rig.failure("plain.cia"), None);
    let names = ["stated.cia", "promising.cia", "big.3dsx", "endless.3dsx", "big.smdh"];
    rig.send(&names.map(|name| format!("{SITE}/{name}")).join("\n"));
    let failures = names.map(|name| rig.failure(name));
    let wanted = [Failure::SdFull, Failure::SdFull, Failure::SdFull, Failure::SdFull, Failure::TooLarge];
    assert_eq!(failures, wanted.map(Some));
    assert!(!rig.exists("/3ds/endless.3dsx") && !rig.exists("/3ds/endless.3dsx.kgb-part"));
}

#[test]
fn a_site_that_ends_early_installs_nothing() {
    let rig = rig("early");
    let whole = cia(TITLE);
    rig.body(&format!("{SITE}/cut.cia"), &whole[..0x2100], Some(whole.len() as u64));
    rig.body(&format!("{SITE}/short.cia"), &promising(1 << 16), None);
    rig.body(&format!("{SITE}/cut.3dsx"), &program(100), Some(200));
    rig.send(&format!("{SITE}/cut.cia\n{SITE}/short.cia\n{SITE}/cut.3dsx"));
    for name in ["cut.cia", "short.cia", "cut.3dsx"] {
        assert_eq!(rig.failure(name), Some(Failure::ConnectionClosed), "{name}");
    }
    assert!(rig.installed().is_empty());
    assert!(!rig.exists("/3ds/cut.3dsx") && !rig.exists("/3ds/cut.3dsx.kgb-part"));
}

#[test]
fn a_cancel_mid_way_stops_that_link_alone() {
    let rig = rig("cancel");
    let mut big = cia(TITLE);
    big.resize(big.len() + 256 * 1024, 0);
    let paused = [("big.cia", big, 0x4000), ("big.3dsx", program(64 * 1024), 0x1000)];
    let gates = paused.map(|(name, bytes, at)| {
        let go = Arc::new(AtomicBool::new(false));
        rig.serve(&format!("{SITE}/{name}"), Site::Paused { bytes, at, go: go.clone() });
        (name, go)
    });
    rig.body(&format!("{SITE}/next.cia"), &cia(TITLE), None);
    rig.installer.install_links(&format!("{SITE}/big.cia\n{SITE}/big.3dsx\n{SITE}/next.cia")).unwrap();
    for (name, go) in gates {
        let deadline = Instant::now() + Duration::from_secs(30);
        let is_running = |transfer: &Arc<Transfer>| {
            transfer.job().kind == Kind::Install && transfer.job().subject == Subject::Name(name.into())
        };
        let running = loop {
            if let Some(found) = rig.state.transfers().into_iter().find(is_running) {
                break found;
            }
            assert!(Instant::now() < deadline, "{name} never started");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(rig.state.is_writing(), "power off waits");
        running.cancel();
        go.store(true, Ordering::Release);
    }
    rig.settle();
    assert_eq!(rig.failure("big.cia"), Some(Failure::Cancelled));
    assert_eq!(rig.failure("big.3dsx"), Some(Failure::Cancelled));
    assert!(!rig.exists("/3ds/big.3dsx") && !rig.exists("/3ds/big.3dsx.kgb-part"));
    assert_eq!(rig.failure("next.cia"), None);
    assert_eq!(rig.installed(), [TITLE]);
}

#[test]
fn a_failed_link_lets_the_next_go_on_and_a_twice_sent_link_installs_twice() {
    let rig = rig("order");
    rig.body(&format!("{SITE}/app.cia"), &cia(TITLE), None);
    rig.send(&format!("{SITE}/missing.cia\n{SITE}/app.cia\n{SITE}/app.cia"));
    let missing = rig.ended("missing.cia").failure.unwrap();
    assert_eq!((missing.failure, missing.detail.as_deref()), (Failure::SiteMissing, Some("404 192.168.1.20")));
    let ended = rig.state.finished_installs().into_iter().filter(|install| install.name == "app.cia").count();
    assert_eq!(ended, 2);
    assert_eq!(rig.state.installs_ok(), 2);
    let asked = rig.system.sites.asked();
    assert_eq!(asked, [format!("{SITE}/missing.cia"), format!("{SITE}/app.cia"), format!("{SITE}/app.cia")]);
}

#[test]
fn lines_are_checked_one_by_one() {
    let own = &Own { ip: OWN.parse().ok(), name: None };
    let text = "  192.168.1.20/a.cia \r\n\r\nHTTPS://example.com/b.cia\nftp://example.com/c\nhttp://127.0.0.1/d\n";
    let verdicts = check(text, own).unwrap();
    let links: Vec<&str> = verdicts.iter().map(|verdict| verdict.link.as_str()).collect();
    assert_eq!(
        links,
        ["http://192.168.1.20/a.cia", "HTTPS://example.com/b.cia", "ftp://example.com/c", "http://127.0.0.1/d"]
    );
    let refused: Vec<Option<Failure>> =
        verdicts.iter().map(|verdict| verdict.refused.as_ref().map(|fault| fault.failure)).collect();
    assert_eq!(refused, [None, None, Some(Failure::LinkUnsupported), Some(Failure::LinkToConsole)]);
    let long = format!("http://example.com/{}", "a".repeat(MOST_LINK_BYTES));
    assert_eq!(check(&long, own).unwrap()[0].refused.as_ref().map(|fault| fault.failure), Some(Failure::LinkTooLong));
    let edge = format!("http://example.com/{}", "a".repeat(MOST_LINK_BYTES - "http://example.com/".len()));
    assert!(check(&edge, own).unwrap()[0].refused.is_none());
    let many = vec!["example.com/a"; MOST_LINKS + 1].join("\n");
    assert_eq!(check(&many, own).err().map(|fault| fault.failure), Some(Failure::TooManyLinks));
    assert!(check(&many[..many.rfind('\n').unwrap()], own).is_ok());
    assert_eq!(check(" \n\t\n", own).err().map(|fault| fault.failure), Some(Failure::MissingLink));
}

#[test]
fn only_accepted_links_are_kept_for_next_time() {
    let rig = rig("last");
    assert_eq!(rig.installer.last_links(), None);
    rig.body(&format!("{SITE}/a.cia"), &cia(TITLE), None);
    rig.send("ftp://example.com/x\nhttp://127.0.0.1/y");
    assert_eq!(rig.installer.last_links(), None);
    let verdicts = rig.send(&format!("{SITE}/a.cia\nftp://example.com/x\n{SITE}/gone.cia"));
    assert_eq!(verdicts.iter().filter(|verdict| verdict.refused.is_none()).count(), 2);
    assert_eq!(rig.installer.last_links(), Some(format!("{SITE}/a.cia\n{SITE}/gone.cia\n")));
    rig.send("mailto:someone");
    assert_eq!(rig.installer.last_links(), Some(format!("{SITE}/a.cia\n{SITE}/gone.cia\n")));
    assert!(rig.exists(LAST_LINKS_FILE));
}

mod bound;
mod card;
mod crowd;
mod joins;
mod keeps;
mod landing;
#[test]
fn logs_and_details_name_links_without_their_query() {
    let link = format!("{SITE}/dl/app.cia?token=SECRET1");
    let rig = rig("query");
    rig.serve(&link, Site::Moved("ftp://mirror.example/app.cia?sig=SECRET2#part".into()));
    rig.send(&link);
    let detail = rig.ended("app.cia").failure.and_then(|fault| fault.detail);
    assert_eq!(detail.as_deref(), Some("ftp://mirror.example/app.cia"));
    let log = log_lines(&rig.state).join("\n");
    assert!(log.contains(&format!("QUEUE {SITE}/dl/app.cia\n")) && !log.contains("SECRET"), "{log}");
    assert_eq!(rig.installer.last_links(), Some(format!("{link}\n")), "the kept link stays whole");
}

mod resume;
mod room;
mod slow;
mod spellings;
