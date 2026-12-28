use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::host::HostFs;
use crate::platform::{FileRead, InstallMode, InstallSink, Installs, Media, Package};
use crate::wrap::kct::tests::{build_kct_bytes, sample_exheader, valid_meta};
use crate::wrap::kct::{FLAG_BLZ_COMPRESSED, FLAG_HAS_EXHEADER_ACDESC, STREAM_BUFFER_BYTES};

#[derive(Clone, Debug)]
pub(super) struct SinkCall {
    pub package: Package,
    pub title_id: u64,
    pub media: Media,
    pub mode: InstallMode,
    pub writes: Vec<usize>,
    pub data: Vec<u8>,
    pub finished: bool,
    pub cancelled: bool,
}

#[derive(Default)]
pub(super) struct MockInstalls {
    pub awaits: AtomicUsize,
    pub await_error: Mutex<Option<io::ErrorKind>>,
    pub fail_write_on_call: AtomicUsize,
    pub fail_write_kind: Mutex<Option<io::ErrorKind>>,
    pub stop_after_write_call: Mutex<Option<(usize, Arc<AtomicBool>)>>,
    pub calls: Arc<Mutex<Vec<SinkCall>>>,
}

impl MockInstalls {
    pub(super) fn snapshot(&self) -> Vec<SinkCall> {
        self.calls.lock().unwrap().clone()
    }
}

struct MockSink {
    index: usize,
    write_count: usize,
    fail_on: usize,
    fail_kind: Option<io::ErrorKind>,
    stop_after: Option<(usize, Arc<AtomicBool>)>,
    calls: Arc<Mutex<Vec<SinkCall>>>,
}

impl InstallSink for MockSink {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        self.write_count += 1;
        if self.fail_on > 0 && self.write_count == self.fail_on {
            return Err(io::Error::from(self.fail_kind.unwrap_or(io::ErrorKind::StorageFull)));
        }
        let mut calls = self.calls.lock().unwrap();
        let entry = &mut calls[self.index];
        entry.writes.push(buffer.len());
        entry.data.extend_from_slice(buffer);
        drop(calls);
        if let Some((limit, ref flag)) = self.stop_after
            && self.write_count >= limit
        {
            flag.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        self.calls.lock().unwrap()[self.index].finished = true;
        Ok(())
    }

    fn cancel(self: Box<Self>) {
        self.calls.lock().unwrap()[self.index].cancelled = true;
    }
}

impl Installs for MockInstalls {
    fn await_install(&self) -> io::Result<()> {
        self.awaits.fetch_add(1, Ordering::SeqCst);
        if let Some(kind) = *self.await_error.lock().unwrap() {
            return Err(io::Error::from(kind));
        }
        Ok(())
    }

    fn begin_install(
        &self,
        package: Package,
        title_id: u64,
        media: Media,
        mode: InstallMode,
    ) -> io::Result<Box<dyn InstallSink>> {
        let mut calls = self.calls.lock().unwrap();
        let index = calls.len();
        calls.push(SinkCall {
            package,
            title_id,
            media,
            mode,
            writes: Vec::new(),
            data: Vec::new(),
            finished: false,
            cancelled: false,
        });
        drop(calls);
        Ok(Box::new(MockSink {
            index,
            write_count: 0,
            fail_on: self.fail_write_on_call.load(Ordering::SeqCst),
            fail_kind: *self.fail_write_kind.lock().unwrap(),
            stop_after: self.stop_after_write_call.lock().unwrap().clone(),
            calls: self.calls.clone(),
        }))
    }
}

pub(super) struct FlipOnPass {
    pub bytes: Vec<u8>,
    pub code_end: u64,
    pub passes_done: usize,
    pub target_pass: usize,
}

impl FileRead for FlipOnPass {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let start = offset as usize;
        let rest = self.bytes.get(start..).unwrap_or_default();
        let take = rest.len().min(buffer.len());
        buffer[..take].copy_from_slice(&rest[..take]);
        if self.passes_done + 1 == self.target_pass && start + take == self.bytes.len() && take > 0 {
            buffer[take - 1] ^= 0xAA;
        }
        if offset + take as u64 >= self.code_end {
            self.passes_done += 1;
        }
        Ok(take)
    }
}

pub(super) fn temp_fs(label: &str) -> (PathBuf, HostFs) {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target"), PathBuf::from);
    let root = target.join("wrap-install-unit").join(label);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let fs = HostFs::new(&root).unwrap();
    (root, fs)
}

/// Multi-block template exceeding 256 KiB so `Blocks` flushes repeatedly.
pub(super) fn large_kct_bytes(core_ver: u16, extra_flags: u32) -> Vec<u8> {
    let services = ["APT:U", "fs:USER", "ps:ps", "soc:U"];
    let exheader = sample_exheader(&services, 0x03);
    let meta = valid_meta(core_ver, "APT:U,fs:USER,ps:ps,soc:U");
    let code: Vec<u8> = (0..(STREAM_BUFFER_BYTES * 3 + 5_432)).map(|i| ((i * 13) % 251) as u8).collect();
    let flags = FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC | extra_flags;
    build_kct_bytes(core_ver, flags, &meta, &exheader, &code, 300_000)
}
