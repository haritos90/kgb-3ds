//! Errands take turns with installs and end like them.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;
use crate::config::Settings;
use crate::failure::Failure;
use crate::host::{HostFs, HostSystem};
use crate::install::prefix::cia;
use crate::platform::{Media, Title, Titles};
use crate::state::FinishedInstall;
use crate::title_id;

const TITLE: u64 = 0x0004_0000_0009_9900;

struct Rig {
    root: std::path::PathBuf,
    system: Arc<HostSystem>,
    state: Arc<State>,
    installer: Arc<Installer>,
}

fn rig(test: &str, system: HostSystem) -> Rig {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/errand-unit").join(test);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let (system, state) = (Arc::new(system), State::new(Settings::default()));
    let fs = Arc::new(HostFs::new(&root).unwrap());
    let installer = Installer::start(system.clone(), fs, state.clone()).unwrap();
    Rig { root, system, state, installer }
}

impl Rig {
    /// The rows once `count` installs have ended.
    fn ended(&self, count: usize) -> Vec<FinishedInstall> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.state.finished_installs().len() < count || !self.installer.is_idle() {
            assert!(Instant::now() < deadline, "{:?}", self.state.finished_installs());
            std::thread::sleep(Duration::from_millis(5));
        }
        self.state.finished_installs()
    }

    /// Runs `work` in its turn and returns its row.
    fn run(&self, work: impl FnOnce(&mut Turn<'_>) -> Result<()> + Send + 'static) -> FinishedInstall {
        let before = self.state.finished_installs().len();
        self.installer.queue_errand("Sample", Versions::default(), Box::new(Does(work))).unwrap();
        self.ended(before + 1).pop().unwrap()
    }
}

struct Does<F>(F);

impl<F: FnOnce(&mut Turn<'_>) -> Result<()> + Send> Errand for Does<F> {
    fn run(self: Box<Self>, turn: &mut Turn<'_>) -> Result<()> {
        (self.0)(turn)
    }
}

/// Notes that it ran, or was dropped unrun.
struct Told(Arc<Mutex<Vec<&'static str>>>, &'static str);

impl Errand for Told {
    fn run(self: Box<Self>, turn: &mut Turn<'_>) -> Result<()> {
        assert!(turn.state().transfers().iter().any(|row| row.id() == turn.transfer().id()), "it is listed");
        self.0.locked().push(self.1);
        Ok(())
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        self.0.locked().push("dropped");
    }
}

#[test]
fn errands_wait_their_turn_and_run_in_order() {
    let rig = rig("order", HostSystem::default());
    let told = Arc::new(Mutex::default());
    let slot = rig.installer.reserve().unwrap();
    for name in ["first", "second"] {
        rig.installer.queue_errand(name, Versions::default(), Box::new(Told(told.clone(), name))).unwrap();
    }
    std::thread::sleep(Duration::from_millis(50));
    assert!(told.locked().is_empty() && rig.state.transfers().len() == 2);
    drop(slot);
    let ended = rig.ended(2);
    assert!(ended.iter().all(FinishedInstall::is_ok), "{ended:?}");
    assert_eq!(*told.locked(), ["first", "dropped", "second", "dropped"]);
    assert!(rig.state.transfers().is_empty());
}

#[test]
fn an_errand_cancelled_while_it_waits_never_runs() {
    let rig = rig("cancelled", HostSystem::default());
    let told = Arc::new(Mutex::default());
    let slot = rig.installer.reserve().unwrap();
    let row = rig.installer.queue_errand("Sample", Versions::default(), Box::new(Told(told.clone(), "ran"))).unwrap();
    row.cancel();
    drop(slot);
    assert!(rig.ended(1)[0].failure.as_ref().is_some_and(Fault::is_cancelled));
    assert_eq!(*told.locked(), ["dropped"]);
    // A stopping queue gives up what waits.
    let slot = rig.installer.reserve().unwrap();
    rig.installer.queue_errand("Sample", Versions::default(), Box::new(Told(told.clone(), "ran"))).unwrap();
    rig.installer.stop();
    drop(slot);
    assert!(rig.ended(2).iter().all(|row| !row.is_ok()));
    assert!(!told.locked().contains(&"ran"));
    let refused = rig.installer.queue_errand("Sample", Versions::default(), Box::new(Told(told, "ran")));
    assert_eq!(refused.err(), Some(Fault::closing()));
}

#[test]
fn an_errand_installs_a_package_of_the_card() {
    let rig = rig("installs", HostSystem::default());
    let bytes = cia(TITLE);
    std::fs::write(rig.root.join("a.part"), &bytes).unwrap();
    let size = bytes.len() as u64;
    let row = rig.run(|turn| {
        assert_eq!(turn.install("/a.part", "sample.cia", &mut |_, _, _| Ok(()))?, TITLE);
        Ok(())
    });
    assert_eq!((row.failure, row.size), (None, size));
    assert_eq!(rig.system.titles(false).unwrap()[0].id, TITLE);
    assert!(rig.root.join("a.part").exists(), "the errand owns its files");
}

#[test]
fn a_package_that_may_not_install_ends_the_errand() {
    let mut system = HostSystem::default();
    (system.own, system.replaces) = (Some((TITLE, Media::Sd)), true);
    let rig = rig("refused", system);
    std::fs::write(rig.root.join("own.cia"), cia(TITLE)).unwrap();
    std::fs::write(rig.root.join("app.cia"), cia(title_id::OWN)).unwrap();
    std::fs::write(rig.root.join("bad.cia"), vec![0; 0x2300]).unwrap();
    let of = |path: &'static str| {
        rig.run(move |turn| turn.install(path, "sample.cia", &mut |_, _, _| Ok(())).map(drop))
            .failure
            .map(|fault| fault.failure)
    };
    assert_eq!(of("/own.cia"), Some(Failure::RunningAppReplace));
    assert_eq!(of("/app.cia"), Some(Failure::RunningAppReplace), "whatever it runs as");
    assert_eq!(of("/bad.cia"), Some(Failure::InvalidCiaHeader));
    assert_eq!(of("/none.cia"), Some(Failure::NotFound));
    assert!(rig.system.titles(false).unwrap().is_empty());
}

/// A package whose first content asks for a seed.
fn seeded(title: u64) -> Vec<u8> {
    let (mut bytes, content) = (cia(title), 0x3040);
    bytes.resize(0x4000, 0);
    bytes[0x10..0x14].copy_from_slice(&0x1000_u32.to_le_bytes());
    bytes[content + 0x100..content + 0x104].copy_from_slice(b"NCCH");
    bytes[content + 0x18F] = 0x20;
    bytes
}

#[test]
fn a_row_keeps_what_every_package_raised() {
    const DSIWARE: u64 = 0x0004_8004_4B4A_0000;
    let rig = rig("raised", HostSystem::default());
    for at in 1..=40 {
        rig.system.add_title(Title { id: DSIWARE + at, media: Some(Media::Nand), ..Title::default() });
    }
    // A failure after them changes nothing about it.
    for (held, end) in [(41, Ok(())), (42, Err(Failure::NotFound.into()))] {
        let packages = [cia(DSIWARE + held as u64), seeded(TITLE), cia(TITLE + 0x100)];
        for (bytes, name) in packages.iter().zip(["a", "b", "c"]) {
            std::fs::write(rig.root.join(name), bytes).unwrap();
        }
        let is_ok = end.is_ok();
        let row = rig.run(move |turn| {
            for path in ["/a", "/b", "/c"] {
                turn.install(path, path, &mut |_, _, _| Ok(()))?;
            }
            assert_eq!((turn.transfer().dsiware(), turn.transfer().needs_seed()), (Some(held), true));
            end
        });
        assert_eq!((row.failure.is_none(), row.dsiware, row.needs_seed), (is_ok, Some(held), true));
    }
}
