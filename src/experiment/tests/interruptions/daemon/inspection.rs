//! Observe a status read across real publication, or a replacement of its
//! recovery state. The client and the owner have independent checkpoints.

use super::*;

impl Fixture {
    // Share the daemon's child guard so a failed assertion also reaps clients.
    // A complete view can exceed the capacity of a pipe.
    pub(super) fn observer(&self, args: &str, point: &str) -> Daemon {
        Daemon(
            self.client(args)
                .env("THO_TEST_POINT", point)
                .stdin(Stdio::piped())
                .stderr(Stdio::piped())
                .stdout(File::create(self.root.path().join("view")).unwrap())
                .spawn()
                .unwrap(),
        )
    }

    pub(super) fn hold_path_reader(&self, point: &str) -> Daemon {
        let mut reader = self.observer("tho status result --json", point);
        reader.checkpoint(point);
        reader
    }

    pub(super) fn release_reader(&self) {
        UnixDatagram::unbound()
            .unwrap()
            .send_to(b"x", self.root.path().join("reader.sock"))
            .unwrap();
    }

    pub(super) fn finish_read(&self, mut reader: Daemon) -> Value {
        let db = fs::read(self.database()).unwrap();
        self.release_reader();
        reader.exited();
        self.assert_database_unchanged(&db, "paused path inspection");
        let text = fs::read_to_string(self.root.path().join("view")).unwrap();
        serde_json::from_str(text.lines().find(|s| s.starts_with('{')).unwrap()).unwrap()
    }
}

#[test]
fn local_status_refreshes_the_completed_steps_and_result_together() {
    let f = Fixture::new();
    f.crash("candidate");
    let reader = f.hold_path_reader("pre-intent");
    f.calls(&ALL[..3]);
    finish(&mut f.cmd("resume"), "");
    let after = f.finish_read(reader);
    assert_eq!(after["publication"], "published");
    assert_eq!(after["completed"].as_array().unwrap().len(), ALL.len());
    assert!(after["required"].is_null());
    assert_eq!(after["result"], "passed");
    assert!(
        after == f.snapshot(),
        "local inspection retained stale fields"
    );
    f.calls(&ALL);
}

#[test]
fn a_matching_bundle_cannot_redirect_inspection_to_another_run_or_database() {
    for change_id in [true, false] {
        let f = Fixture::new();
        f.crash("candidate");
        let mut reader = f.hold_path_reader("pre-intent");
        finish(&mut f.cmd("resume"), "");

        if change_id {
            replace_run_id(&f);
        } else {
            let copy = f.root.path().join("copy");
            fs::copy(f.database(), &copy).unwrap();
            fs::rename(copy, f.database()).unwrap();
        }

        // The local v1 bundle still matches this replacement in isolation.
        assert_eq!(f.snapshot()["publication"], "published");
        let db = fs::read(f.database()).unwrap();
        f.release_reader();
        assert_eq!(reader.exit_status().code(), Some(1));
        let error = std::io::read_to_string(reader.0.stderr.as_mut().unwrap()).unwrap();
        assert!(
            error.contains("run changed during inspection"),
            "reader did not report the identity change"
        );
        f.assert_database_unchanged(&db, "identity check");
        f.calls(&ALL);
    }
}

fn replace_run_id(f: &Fixture) {
    let mut store = Store::open(&f.out, false).unwrap();
    let id = &mut store.journal.run_id;
    let first = if id.starts_with('a') { "b" } else { "a" };
    id.replace_range(..1, first);
    store.save().unwrap();
}
