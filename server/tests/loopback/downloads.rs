//! Downloads read the card ahead on a second thread.

use std::io::{self, BufRead};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use server::config::Settings;
use server::host::{HostFs, HostSystem};
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};

use crate::fixture::{Fixture, wait_until};
use crate::waiting::linger;

/// Files the slow card holds open.
static OPEN: AtomicUsize = AtomicUsize::new(0);
/// How long each read on the slow card takes.
const READ_TIME: Duration = Duration::from_millis(100);
const FILE_BYTES: usize = 4 << 20;

/// A card that reads slowly and counts its open files.
struct SlowCard(HostFs);

struct SlowFile(Box<dyn FileRead>);

impl FileRead for SlowFile {
    fn size(&self) -> u64 {
        self.0.size()
    }
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        linger(READ_TIME);
        self.0.read_at(offset, buffer)
    }
}

impl Drop for SlowFile {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Fs for SlowCard {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.0.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.0.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        let file = self.0.open(path)?;
        OPEN.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(SlowFile(file)))
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.0.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.0.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.0.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.0.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.0.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.0.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.0.space()
    }
}

#[test]
fn a_cut_download_lets_go_of_its_file_before_it_ends() {
    let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
    let fixture = Fixture::over(&quiet, HostSystem::default(), None, |fs| Arc::new(SlowCard(fs)));
    std::fs::write(fixture.root.join("big.bin"), vec![7u8; FILE_BYTES]).unwrap();
    let mut client = fixture.connect();
    client.send(b"GET /big.bin HTTP/1.1\r\nHost: x\r\n\r\n");
    let mut status = String::new();
    client.input.read_line(&mut status).unwrap();
    assert!(status.contains(" 200 "), "{status}");
    wait_until(|| fixture.state.transfers().len() == 1);
    drop(client);
    wait_until(|| fixture.state.transfers().is_empty());
    assert_eq!(OPEN.load(Ordering::Relaxed), 0);
    // The client left: no failure of the server.
    wait_until(|| fixture.logged().iter().any(|line| line == "LEFT GET /big.bin"));
    assert!(!fixture.logged().iter().any(|line| line.starts_with("GET /big.bin")), "{:?}", fixture.logged());
}
