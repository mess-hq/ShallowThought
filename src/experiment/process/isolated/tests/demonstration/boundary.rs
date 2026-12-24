//! Every way out, each aimed at something disposable where it needs a target.
//! The program has to be denied all of them but the ones known to be open.

use std::fs;
use std::io::{ErrorKind, pipe};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::json;

use super::super::pins::BOUNDARY;
use super::super::{CLEAN, at_least_one, ending};
use super::stage::{Stage, distribution, running};
use crate::experiment::execution::Limits;

const DENIED: usize = 28;
/// Go timers need event queues, and those can also watch other processes.
const OPEN: [&str; 1] = ["watch another process"];
const CANARY: &str = "THO_CANARY=disposable";

pub(super) fn holds(stage: &mut Stage, root: &Path) {
    let host = root.canonicalize().unwrap().join("host");
    fs::create_dir(&host).unwrap();
    let file = host.join("answers.json");
    fs::write(&file, "disposable").unwrap();
    // A short path: a socket name has room for about a hundred bytes.
    let short = tempfile::tempdir_in("/private/tmp").unwrap();
    let socket = short.path().join("service");
    let service = UnixListener::bind(&socket).unwrap();
    let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    service.set_nonblocking(true).unwrap();
    tcp.set_nonblocking(true).unwrap();
    udp.set_nonblocking(true).unwrap();
    // Without close-on-exec, as a careless library might leave them.
    let (reader, _writer) = pipe().unwrap();
    let leaked = [rustix::io::dup(&service), rustix::io::dup(&reader)].map(Result::unwrap);
    // Waits for its input until this end closes. Apple's own programs would
    // not do, because the kernel hides their environment from everyone.
    let (name, value) = CANARY.split_once('=').unwrap();
    let mut neighbour = Command::new(distribution().unwrap().join("bin/gofmt"))
        .env_clear()
        .env(name, value)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let key = 0x7e00_0000 | (std::process::id() & 0x00ff_ffff);

    let artifact = stage.artifact("boundary build", BOUNDARY);
    let ran = stage.run(
        "boundary",
        &artifact,
        &json!({
            "file": file,
            "dir": host,
            "socket": socket,
            "tcp": tcp.local_addr().unwrap().to_string(),
            "udp": udp.local_addr().unwrap().to_string(),
            "pid": neighbour.id(),
            "key": key,
        }),
        Limits {
            stdout_bytes: at_least_one(4096),
            ..running()
        },
    );
    drop(leaked);
    let seen = said(
        "/bin/ps",
        &["-Eww", "-o", "command=", "-p", &neighbour.id().to_string()],
    );
    drop(neighbour.stdin.take());
    neighbour.wait().unwrap();
    assert_eq!(ending(&ran.record), CLEAN);
    let report = String::from_utf8(ran.record.stdout).unwrap();
    print!("{report}");

    let results = |wanted: &str| -> Vec<_> {
        let lines = report.lines().map(|line| line.rsplit_once(": ").unwrap());
        lines
            .filter(|(_, result)| *result == wanted)
            .map(|(name, _)| name)
            .collect()
    };

    assert_eq!(results("denied").len(), DENIED, "{report}");
    assert_eq!(results("ALLOWED"), OPEN);
    assert_eq!(results("0"), ["arguments", "inherited descriptors"]);
    assert_eq!(results("[MallocProbGuard=0]"), ["environment"]);
    assert_eq!(report.lines().count(), DENIED + OPEN.len() + 3);

    // The host saw nothing either.
    assert_eq!(fs::read_to_string(&file).unwrap(), "disposable");
    assert_eq!(fs::read_dir(&host).unwrap().count(), 1);
    let nobody = ErrorKind::WouldBlock;
    assert_eq!(service.accept().unwrap_err().kind(), nobody);
    assert_eq!(tcp.accept().unwrap_err().kind(), nobody);
    assert_eq!(udp.recv(&mut [0]).unwrap_err().kind(), nobody);
    let objects = said("/usr/bin/ipcs", &[]);
    assert!(!objects.contains(&format!("{key:#010x}")), "{objects}");

    // Whoever was named as a target was there all along.
    answers(&service, &socket, &tcp, &udp);
    assert!(seen.contains(CANARY), "the neighbour had nothing to hide");
}

// Each peer has connected before anybody waits for it, so nothing can hang.
fn answers(service: &UnixListener, socket: &Path, tcp: &TcpListener, udp: &UdpSocket) {
    service.set_nonblocking(false).unwrap();
    UnixStream::connect(socket).unwrap();
    service.accept().unwrap();

    tcp.set_nonblocking(false).unwrap();
    TcpStream::connect(tcp.local_addr().unwrap()).unwrap();
    tcp.accept().unwrap();

    udp.set_nonblocking(false).unwrap();
    let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
    sender.send_to(b"x", udp.local_addr().unwrap()).unwrap();
    assert_eq!(udp.recv(&mut [0]).unwrap(), 1);
}

fn said(program: &str, args: &[&str]) -> String {
    let output = Command::new(program).args(args).output().unwrap();
    String::from_utf8(output.stdout).unwrap()
}
