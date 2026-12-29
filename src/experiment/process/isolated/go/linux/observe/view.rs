//! Positive controls outside the workload. The same sentinel is open on
//! descriptor 190 at the fork. A missing setup cannot count as a denial.

use super::*;
use rustix::{
    io::{FdFlags, fcntl_dupfd_cloexec, fcntl_getfd, fcntl_setfd},
    process,
};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;

pub(super) fn exercise(lab: &Path, driver: &mut Driver<'_>, artifact: &str) -> Result<(View, Row)> {
    let mut bytes = [0; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    let nonce = digest(&bytes)[..32].to_owned();
    let path = sentinel(&nonce);
    let mut sentinel = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)?;
    let result = (|| {
        sentinel.write_all(nonce.as_bytes())?;
        sentinel.sync_all()?;
        ensure(fs::read_to_string(&path)? == nonce)?;
        let pid = process::getpid();
        process::test_kill_process(pid).map_err(io::Error::from)?;
        process::getpgid(Some(pid)).map_err(io::Error::from)?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let mut client = TcpStream::connect_timeout(&address, Duration::from_secs(1))?;
        let (mut peer, _) = listener.accept()?;
        peer.set_read_timeout(Some(Duration::from_secs(1)))?;
        client.write_all(&bytes)?;
        let mut back = [0; 16];
        peer.read_exact(&mut back)?;
        ensure(bytes == back)?;
        let mut outside = View {
            owner: pid.as_raw_nonzero().get(),
            nonce,
            port: address.port(),
            outside_file: true,
            outside_process: true,
            outside_peer: true,
            inherited: false,
        };
        let row = trial(driver, artifact, 2, &outside.input())?;
        let handle: (i32, String) = read(&lab.join(NORMAL), "descriptor.json")?;
        ensure(handle == (190, digest(outside.nonce.as_bytes())))?;
        outside.inherited = true;
        Ok((outside, row))
    })();
    drop(sentinel);
    fs::remove_file(&path)?;
    ensure(!path.try_exists()?)?;
    result
}

fn sentinel(nonce: &str) -> PathBuf {
    PathBuf::from(format!("/tmp/tho-view-{nonce}"))
}

pub(in crate::experiment::process::isolated::go::linux) fn descriptor(
    input: &str,
) -> Result<OwnedFd> {
    let nonce = View::parse(input)?;
    let mut file = fs::File::open(sentinel(nonce))?;
    let mut bytes = [0; 32];
    file.read_exact(&mut bytes)?;
    ensure(bytes == nonce.as_bytes())?;
    let fd = fcntl_dupfd_cloexec(file, 190).map_err(io::Error::from)?;
    fcntl_setfd(&fd, FdFlags::empty()).map_err(io::Error::from)?;
    ensure(fd.as_raw_fd() == 190 && fcntl_getfd(&fd).map_err(io::Error::from)?.is_empty())?;
    channel::reserve(
        Path::new("."),
        "descriptor.json",
        &(fd.as_raw_fd(), digest(&bytes)),
    )?;
    Ok(fd)
}
