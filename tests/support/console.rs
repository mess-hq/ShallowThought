//! Private pseudo-terminals for the real binary, with bounded waits.

use std::fs::File;
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use rustix::fs::{Mode, OFlags, fcntl_getfl, fcntl_setfl, open};

const TARGET: &str = "THO_TEST_TTY";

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
    read_when(stream, |text| text.contains(marker))
}

/// The body may arrive before queued input has been dropped. Wait for
/// the final caret in the same read loop, even if both arrived together.
pub fn prompt(stream: &mut (impl Read + std::os::fd::AsFd), marker: &str) -> String {
    read_when(stream, |text| {
        text.rsplit_once(marker)
            .is_some_and(|(_, rest)| rest.ends_with("› "))
    })
}

/// Reads until everything read so far satisfies `done`.
pub fn read_when(
    stream: &mut (impl Read + std::os::fd::AsFd),
    done: impl Fn(&str) -> bool,
) -> String {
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

        done(&String::from_utf8_lossy(&bytes))
    });
    // The last character may still be arriving.
    String::from_utf8_lossy(&bytes).into_owned()
}

pub fn pty() -> (File, PathBuf) {
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    rustix::io::fcntl_setfd(&master, rustix::io::FdFlags::CLOEXEC).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let name = ptsname(&master, vec![]).unwrap();
    (
        master.into(),
        Path::new(std::ffi::OsStr::from_bytes(name.as_bytes())).to_owned(),
    )
}

pub fn terminal_pair() -> (File, File) {
    let (master, path) = pty();
    let slave = File::from(
        open(
            path,
            OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .unwrap(),
    );
    (master, slave)
}

/// Starts `bin` in the foreground of its own terminal. Closing the returned
/// master hangs that terminal up.
pub fn session(bin: &Path, args: &[&str], configure: impl FnOnce(&mut Command)) -> (File, Child) {
    let (master, slave) = terminal_pair();
    let mut target = vec![bin.to_str().unwrap()];
    target.extend(args);
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", "console::controlling_terminal", "--nocapture"]);
    configure(&mut command);
    let child = command
        .env(TARGET, serde_json::to_string(&target).unwrap())
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave)
        .spawn()
        .unwrap();
    (master, child)
}

// Become a real controlling session, then replace this shell stand-in with
// the attached client. Closing the master hangs up its foreground group.
#[test]
fn controlling_terminal() {
    let Ok(target) = std::env::var(TARGET) else {
        return;
    };
    let target: Vec<String> = serde_json::from_str(&target).unwrap();
    rustix::process::setsid().unwrap();
    rustix::process::ioctl_tiocsctty(io::stdin()).unwrap();
    panic!(
        "{}",
        Command::new(&target[0])
            .args(&target[1..])
            .env_remove(TARGET)
            .exec()
    );
}
