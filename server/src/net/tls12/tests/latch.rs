//! Fatal errors latch on Tls12: later calls fail closed.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use super::super::Tls12;
use super::super::keys::Suite;
use super::super::record::Kind;
use super::server::{Counted, HOST, Script, serve};
use crate::failure::Failure;
use crate::homebrew::fetch::FetchError;
use crate::tests::waiting::PATIENCE;

fn pair() -> (UnixStream, UnixStream) {
    let (client, server) = UnixStream::pair().unwrap();
    for end in [&client, &server] {
        end.set_read_timeout(Some(PATIENCE)).unwrap();
        end.set_write_timeout(Some(PATIENCE)).unwrap();
    }
    (client, server)
}

/// Checks every later call fails closed with `wanted`.
fn stays_failed(tls: &mut Tls12<impl Read + Write>, wanted: &FetchError, name: &str) {
    let mut buffer = [0; 16];
    let again = tls.read(&mut buffer).expect_err(&format!("{name}: second read succeeded"));
    assert_eq!(FetchError::of_io(&again), *wanted, "{name}: second read");
    let empty_read = tls.read(&mut []).expect_err(&format!("{name}: empty read succeeded"));
    assert_eq!(FetchError::of_io(&empty_read), *wanted, "{name}: empty read");
    let written = tls.write(b"more").expect_err(&format!("{name}: write succeeded"));
    assert_eq!(FetchError::of_io(&written), *wanted, "{name}: write");
    let empty_write = tls.write(&[]).expect_err(&format!("{name}: empty write succeeded"));
    assert_eq!(FetchError::of_io(&empty_write), *wanted, "{name}: empty write");
    let flushed = tls.flush().expect_err(&format!("{name}: flush succeeded"));
    assert_eq!(FetchError::of_io(&flushed), *wanted, "{name}: flush");
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn fatal_read_errors_latch_and_never_resume() {
    let base = || Script::new(Suite::RsaAes128);
    let mut idle_after = vec![(Kind::Data, Vec::new()); 33];
    idle_after.push((Kind::Data, b"after".to_vec()));
    let tampered = Script {
        after: vec![(Kind::Data, b"tampered".to_vec()), (Kind::Data, b"after".to_vec())],
        second: |out| out[6 + 45 + 36] ^= 1,
        ..base()
    };
    let cases = [
        ("fatal alert", vec![(Kind::Alert, vec![2, 80]), (Kind::Data, b"after".to_vec())], "TLS 1.2 Data: alert 80"),
        ("fatal goodbye", vec![(Kind::Alert, vec![2, 0]), (Kind::Data, b"after".to_vec())], "TLS 1.2 Data: alert 0"),
        (
            "malformed alert",
            vec![(Kind::Alert, vec![1, 112, 0]), (Kind::Data, b"after".to_vec())],
            "TLS 1.2 Data: Malformed",
        ),
        ("idle limit", idle_after, "TLS 1.2 Data: Idle"),
    ];
    let scripts = cases.into_iter().map(|(name, after, detail)| (name, Script { after, ..base() }, detail)).chain([(
        "tampered record",
        tampered,
        "TLS 1.2 Data: Unopened",
    )]);
    for (name, script, detail) in scripts {
        let (client, server) = pair();
        let serving = thread::spawn(move || serve(&script, server));
        let mut tls = Tls12::connect(client, &mut Counted(1), HOST).unwrap();
        let wanted = FetchError::Tls(detail.to_string());
        let first = tls.read(&mut [0; 16]).expect_err(&format!("{name}: first read succeeded"));
        assert_eq!(FetchError::of_io(&first), wanted, "{name}: first read");
        stays_failed(&mut tls, &wanted, name);
        drop(tls);
        let _ = serving.join();
    }
}

/// A stream whose writes or flushes fail while flagged.
struct Faulty {
    stream: UnixStream,
    fail_write: Arc<AtomicBool>,
    fail_flush: Arc<AtomicBool>,
}

impl Read for Faulty {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buffer)
    }
}

impl Write for Faulty {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if self.fail_write.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "write broke"));
        }
        self.stream.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.fail_flush.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "flush broke"));
        }
        self.stream.flush()
    }
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn fatal_write_and_flush_errors_latch_and_never_resume() {
    for on_flush in [false, true] {
        let (client, server) = pair();
        let script = Script { after: vec![(Kind::Data, b"after".to_vec())], ..Script::new(Suite::RsaAes128) };
        let serving = thread::spawn(move || serve(&script, server));
        let (fail_write, fail_flush) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let faulty = Faulty { stream: client, fail_write: fail_write.clone(), fail_flush: fail_flush.clone() };
        let mut tls = Tls12::connect(faulty, &mut Counted(1), HOST).unwrap();
        if on_flush {
            fail_flush.store(true, Ordering::Relaxed);
            assert!(tls.flush().is_err());
            fail_flush.store(false, Ordering::Relaxed);
        } else {
            fail_write.store(true, Ordering::Relaxed);
            assert!(tls.write(b"first").is_err());
            fail_write.store(false, Ordering::Relaxed);
        }
        let wanted = FetchError::Lost(Failure::ConnectionClosed.into());
        stays_failed(&mut tls, &wanted, if on_flush { "flush" } else { "write" });
        drop(tls);
        let _ = serving.join();
    }
}
