//! What one program can leave in its scratch file, and what stops it.

use serde_json::json;

use super::super::super::artifact::Artifact;
use super::stage::{Stage, running};
use super::{CLEAN, LIMITED, ending};

pub(super) fn holds(stage: &mut Stage, artifact: &Artifact) {
    let ask = |action: &str, count: u32| json!({ "do": action, "count": count });

    // Denied operations are the program's to handle. The record says what the
    // program did next, and the file stays as long as it was.
    for (count, said) in [(4096, "wrote 4096: <nil>\n"), (4097, "file too large\n")] {
        let ran = stage.run("scratch", artifact, &ask("scratch", count), running());
        assert_eq!(ending(&ran.record), CLEAN);
        assert!(
            String::from_utf8(ran.record.stdout)
                .unwrap()
                .ends_with(said)
        );
        assert_eq!(ran.evidence.scratch_bytes, Some(4096));
    }

    // The kernel lets both of these pass. The first exits with 0 and the
    // second waits, so neither would end like this on its own.
    for action in ["append", "rewind"] {
        let ran = stage.run(action, artifact, &ask(action, 3), running());
        assert_eq!(ending(&ran.record), LIMITED, "{action}");
        assert_eq!(ran.evidence.launches[0].end, "scratch limit exceeded");
        assert!(ran.evidence.scratch_bytes.unwrap() > 4096, "{action}");
    }

    // The length would not show reserved blocks. The disk space does.
    let ran = stage.run("reserve", artifact, &ask("reserve", 1 << 26), running());
    assert_eq!(ran.record.stdout, b"reserve: operation not permitted\n");
    assert_eq!(ran.evidence.scratch_allocated, Some(0));
}
