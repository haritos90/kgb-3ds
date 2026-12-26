//! Thread, socket, console and randomness impls for `Fake`.

use std::io;
use std::net::{Ipv4Addr, TcpStream};
use std::os::fd::RawFd;
use std::sync::atomic::Ordering;

use server::failure::Failure;
use server::lock::LockExt;
use server::net::waits::{Deadline, Wake, Watch};
use server::platform::{
    Answer, Console, Internet, Io, Pacing, Power, Random, Rest, Sockets, SysInfo, Threads, Trust, Worker,
};

use super::Fake;
use crate::crash;

impl Threads for Fake {
    /// Runs apart when requested; queue, scan and music always wait.
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn spawn(&self, worker: Worker, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        if worker == Worker::Lane {
            self.lane_spawns.fetch_add(1, Ordering::AcqRel);
        }
        if self.is_full.load(Ordering::Relaxed) {
            return Err(Failure::NoThread.io(io::ErrorKind::Other));
        }
        if matches!(worker, Worker::UploadIo | Worker::DownloadIo) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let workers = self.workers_apart.load(Ordering::Relaxed) || self.all_workers_apart.load(Ordering::Relaxed);
        let apart = match worker {
            Worker::Lane | Worker::Keep | Worker::Card | Worker::ClockChange => {
                self.lanes_apart.load(Ordering::Relaxed) || workers
            }
            _ => workers,
        };
        match worker {
            Worker::Scan if self.scan_full.load(Ordering::Relaxed) => {
                return Err(Failure::NoThread.io(io::ErrorKind::Other));
            }
            Worker::Scan => {
                self.scan_spawns.fetch_add(1, Ordering::AcqRel);
                drop(std::thread::spawn(work));
            }
            Worker::InstallQueue | Worker::Music => drop(std::thread::spawn(work)),
            _ if apart => {
                let (pause, working) = (self.lane_pause.clone(), self.workers.begin(worker));
                drop(std::thread::spawn(move || {
                    crash::name_thread(worker.as_str());
                    pause.pass_as(Some(worker));
                    work();
                    drop(working);
                }));
            }
            _ => work(),
        }
        Ok(())
    }
}

impl Sockets for Fake {
    fn tune(&self, _stream: &TcpStream) {}

    fn readable(&self, _fd: RawFd, _until: Deadline, _wake: Wake<'_>) -> io::Result<bool> {
        Ok(false)
    }

    fn writable(&self, _fd: RawFd, _until: Deadline) -> io::Result<bool> {
        Ok(false)
    }
}

impl Pacing for Fake {
    fn io(&self) -> Io {
        let io = self.host.io();
        if let Some(late) = self.late_io.locked().take() {
            self.set_io(late);
        }
        io
    }

    fn set_io(&self, io: Io) -> bool {
        if io.relistens(&self.host.io()) {
            self.is_relistening.store(true, Ordering::Relaxed);
        }
        self.host.set_io(io)
    }

    fn is_relistening(&self) -> bool {
        self.is_relistening.load(Ordering::Relaxed)
    }
}

impl Console for Fake {
    fn info(&self) -> SysInfo {
        self.guard.check("Console::info");
        SysInfo::default()
    }

    fn cached_ip(&self) -> Option<Ipv4Addr> {
        *self.cached_ip.locked()
    }

    fn wifi_bars(&self) -> u8 {
        0
    }

    fn clock_mhz(&self) -> u32 {
        if self.is_new_3ds { 804 } else { 268 }
    }

    /// As the console's: one request until the app closes.
    fn power(&self, action: Power) -> io::Result<()> {
        if !self.host.power.locked().is_empty() {
            return Err(Failure::AlreadyClosing.io(io::ErrorKind::AlreadyExists));
        }
        self.host.power(action)
    }
}

impl Random for Fake {
    fn secret(&self, buffer: &mut [u8]) -> io::Result<()> {
        if self.is_secret_gone.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        if let Some(offer) = self.secret_offers.locked().pop_front() {
            buffer.fill(0);
            let bytes = offer.to_be_bytes();
            let take = buffer.len().min(bytes.len());
            buffer[..take].copy_from_slice(&bytes[..take]);
            return Ok(());
        }
        self.random(buffer);
        if let Some(first) = buffer.first_mut() {
            *first ^= self.secret_twist.load(Ordering::Relaxed);
        }
        Ok(())
    }

    fn random(&self, buffer: &mut [u8]) {
        buffer.iter_mut().enumerate().for_each(|(i, byte)| *byte = i as u8);
    }
}

impl Internet for Fake {
    fn link(
        &self,
        url: &str,
        trust: Trust,
        rest: Option<&Rest>,
        watch: &Watch<'_>,
        take: &mut dyn FnMut(Answer<'_>) -> io::Result<u64>,
    ) -> io::Result<u64> {
        self.guard.check("Internet::link");
        self.host.link(url, trust, rest, watch, take)
    }
}
