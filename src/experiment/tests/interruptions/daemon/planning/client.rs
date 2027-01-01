//! Talk to the same test-only library worker as the Python exercises.
//! Keep the client in its own process so its HOME and search path are
//! isolated, and disconnect it while the real owner is paused.

use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use super::*;
use serde_json::Value;

pub(super) struct Client {
    child: Child,
    stream: BufReader<UnixStream>,
    pending: Option<u64>,
}

impl Client {
    pub(super) fn open(f: &Fixture) -> Self {
        let (ours, peer) = UnixStream::pair().unwrap();
        let timeout = Some(Duration::from_secs(20));
        ours.set_read_timeout(timeout).unwrap();
        ours.set_write_timeout(timeout).unwrap();
        let child = f
            .client("tho")
            .env("THO_TEST_MODE", "planning")
            .current_dir(f.root.path().join("project"))
            .stdin(OwnedFd::from(peer.try_clone().unwrap()))
            .stdout(OwnedFd::from(peer))
            .spawn()
            .unwrap();

        Self {
            child,
            stream: BufReader::new(ours),
            pending: None,
        }
    }

    pub(super) fn load(&mut self, id: &str) -> String {
        self.call(json!({"op":"load", "id":id}))
    }

    pub(super) fn round(&mut self, draft: &str) -> String {
        self.load(draft);
        self.call(json!({"op":"roster"}));
        self.call(
            json!({"op":"perspectives", "question":"Which order is clearer?", "agents":"all"}),
        )
    }

    pub(super) fn call(&mut self, operation: Value) -> String {
        writeln!(self.stream.get_mut(), "{operation}").unwrap();
        self.receive().unwrap()
    }

    pub(super) fn submit(&mut self) {
        let handle = self.pending.take().unwrap();
        let operation = json!({"op":"commit", "handle":handle});
        writeln!(self.stream.get_mut(), "{operation}").unwrap();
    }

    pub(super) fn refused(&mut self) -> String {
        self.receive().unwrap_err()
    }

    pub(super) fn accepted(&mut self, prefix: &str) {
        let receipt = self.receive().unwrap();
        assert!(receipt.starts_with(prefix), "{receipt}");
    }

    fn receive(&mut self) -> Result<String, String> {
        loop {
            let mut line = String::new();
            assert_ne!(self.stream.read_line(&mut line).unwrap(), 0);

            if !line.starts_with('{') {
                continue;
            }

            let response: Value = serde_json::from_str(&line).unwrap();
            self.pending = response["handle"].as_u64();

            if let Some(error) = response["error"].as_str() {
                return Err(error.to_owned());
            }

            return Ok(response["text"].as_str().unwrap().to_owned());
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let _ = self.child.kill();
            let _ = self.child.wait();
            return;
        }

        self.stream.get_ref().shutdown(Shutdown::Write).unwrap();
        std::io::copy(&mut self.stream, &mut std::io::sink()).unwrap();
        assert!(self.child.wait().unwrap().success());
    }
}
