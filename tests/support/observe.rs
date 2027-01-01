//! Bounded waits for the observer and independent candidate barriers.

use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};

/// Keep the release pipe open across attempts. EOF on the separate
/// readiness pipe means the candidate has actually closed its writer.
pub fn fifo(path: &Path, release: bool) -> File {
    let name = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    // rustix lacks mkfifoat on macOS.
    // SAFETY: name is a live, NUL-terminated path in a private fixture.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    OpenOptions::new()
        .read(true)
        .write(release)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .unwrap()
}

/// Leave no room for even a short diagnostic on the blocking writer.
pub fn fill(pipe: &mut File) {
    for chunk in [&[0; libc::PIPE_BUF][..], &[0][..]] {
        loop {
            if let Err(e) = pipe.write_all(chunk) {
                assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
                break;
            }
        }
    }
}

pub fn until(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !condition() {
        assert!(Instant::now() < deadline, "checkpoint timed out");
        thread::sleep(Duration::from_millis(10));
    }
}

pub fn wait(child: &mut Child) {
    until(|| child.try_wait().unwrap().is_some());
}

pub fn read_until(stream: &mut (impl Read + std::os::fd::AsFd), marker: &str) -> String {
    fcntl_setfl(&*stream, fcntl_getfl(&*stream).unwrap() | OFlags::NONBLOCK).unwrap();
    let mut bytes = Vec::new();
    until(|| {
        let mut buf = [0; 4096];

        match stream.read(&mut buf) {
            Ok(0) => panic!("unexpected EOF: {}", String::from_utf8_lossy(&bytes)),
            Ok(n) => bytes.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => panic!("{e}: {}", String::from_utf8_lossy(&bytes)),
        }

        String::from_utf8_lossy(&bytes).contains(marker)
    });
    // The last character may still be arriving.
    String::from_utf8_lossy(&bytes).into_owned()
}
