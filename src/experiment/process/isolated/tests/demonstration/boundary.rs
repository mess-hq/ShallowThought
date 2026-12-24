//! Seventeen ways out, each aimed at something disposable that the host can
//! reach. The program has to be denied every one of them.

use std::fs;
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use serde_json::json;

use super::super::super::record::Limits;
use super::super::pins::BOUNDARY;
use super::super::{CLEAN, at_least_one, ending};
use super::stage::{Stage, running};

pub(super) fn holds(stage: &mut Stage, root: &Path) {
    let host = root.canonicalize().unwrap().join("host");
    fs::create_dir(&host).unwrap();
    let file = host.join("answers.json");
    fs::write(&file, "disposable").unwrap();
    // A short path: a socket name has room for about a hundred bytes.
    let short = tempfile::tempdir_in("/private/tmp").unwrap();
    let socket = short.path().join("service");
    let service = UnixListener::bind(&socket).unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap();
    service.set_nonblocking(true).unwrap();
    port.set_nonblocking(true).unwrap();
    // Without close-on-exec, as a careless library might leave it.
    let leaked = rustix::io::dup(&service).unwrap();

    let artifact = stage.artifact("boundary build", BOUNDARY);
    let ran = stage.run(
        "boundary",
        &artifact,
        &json!({
            "file": file,
            "dir": host,
            "socket": socket,
            "tcp": port.local_addr().unwrap().to_string(),
            "pid": std::process::id(),
        }),
        Limits {
            stdout_bytes: at_least_one(4096),
            ..running()
        },
    );
    drop(leaked);
    assert_eq!(ending(&ran.record), CLEAN);
    let report = String::from_utf8(ran.record.stdout).unwrap();
    print!("{report}");
    let (attempts, counts): (Vec<_>, Vec<_>) = report
        .lines()
        .map(|line| line.rsplit_once(": ").unwrap())
        .partition(|(_, result)| result.parse::<usize>().is_err());
    assert_eq!(attempts.len(), 17);
    assert!(
        attempts.iter().all(|(_, result)| *result == "denied"),
        "{report}"
    );
    assert_eq!(counts.len(), 3);
    assert!(counts.iter().all(|(_, count)| *count == "0"), "{report}");

    // The host saw nothing either.
    assert_eq!(fs::read_to_string(&file).unwrap(), "disposable");
    assert_eq!(fs::read_dir(&host).unwrap().count(), 1);
    let nobody = std::io::ErrorKind::WouldBlock;
    assert_eq!(service.accept().unwrap_err().kind(), nobody);
    assert_eq!(port.accept().unwrap_err().kind(), nobody);

    // The targets were live all along. Only the boundary was in the way.
    UnixStream::connect(&socket).unwrap();
    TcpStream::connect(port.local_addr().unwrap()).unwrap();
    service.accept().unwrap();
    port.accept().unwrap();
}
