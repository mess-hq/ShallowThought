//! Exact publications from earlier builds. Codex v7 to v9 come from
//! 670a82196fcb, before portable research. Claude v10 comes from
//! f760058cfcb5, before Claude Code had options. Never regenerate them.
//! Quoting used the wrong-escape control. The cache runs used planted.
//! Only the candidate, submission and nonempty streams need extra copies.

use super::*;

const PINS: [(u32, &str); 4] = [
    (
        7,
        "34145fcb38ea097b050a95b86b6cba31c54758598c983e0566817bf2ecb37022",
    ),
    (
        8,
        "51f5dc0b2ed0377d567e54269d252f6aa015404e4045d0d3ec0cef25f60e0132",
    ),
    (
        9,
        "2b08397265f253e43d1d565ef65a8ca3463fe55d6f1af84008201049cff32744",
    ),
    (
        10,
        "07245e668b19472b655be06e35ee6bdc822d2ff5b1cf03067dbecef7c859a7d5",
    ),
];

fn historical(version: u32, checksum: &str) -> TempDir {
    let root = tempdir().unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
    let examples = repo.join("examples");
    let pins = repo.join("src/experiment/tests/portable");

    let (source, contract, captures) = if version == 7 {
        ("ferret", "follow-up", "quoting.json")
    } else {
        ("cache-challenge", "cache-challenge", "cache.json")
    };

    for name in ["record.json", "report.txt"] {
        fs::copy(
            pins.join(format!("v{version}-{name}")),
            root.path().join(name),
        )
        .unwrap();
    }

    fs::write(
        root.path().join("record.sha256"),
        format!("{checksum}  record.json\n"),
    )
    .unwrap();

    for (file, role) in [
        (format!("{source}/baseline.go"), "baseline"),
        (format!("{source}/evaluator.go"), "evaluator"),
        (format!("{contract}/contract.json"), "contract.json"),
        ("dedup/evaluate.sh".to_owned(), "evaluate.sh"),
    ] {
        fs::copy(examples.join(file), root.path().join(role)).unwrap();
    }

    let data: Value = serde_json::from_slice(&fs::read(pins.join(captures)).unwrap()).unwrap();

    for (file, data) in data.as_object().unwrap() {
        fs::write(root.path().join(file), data.as_str().unwrap()).unwrap();

        if file.ends_with(".stdout") {
            fs::write(root.path().join(file).with_extension("stderr"), []).unwrap();
        }
    }

    root
}

#[test]
fn v7_to_v10_rebuild_the_original_identities_reports_and_replay_steps() {
    for (v, hash) in PINS {
        let root = historical(v, hash);
        let path = root.path();
        verification::check_views(path);
        let saved = Saved::open(path).unwrap();
        assert_eq!(serde_json::to_value(&saved.record).unwrap()["version"], v);
        let mut record = serde_json::to_vec_pretty(&saved.record).unwrap();
        record.push(b'\n');
        assert_eq!(record, fs::read(path.join("record.json")).unwrap());

        let mut steps = Vec::new();
        replay_with(path, |_, step| {
            steps.push(step);
            success(&fs::read_to_string(path.join(format!("{}.stdout", step.name()))).unwrap())
        })
        .unwrap();

        if v == 7 {
            assert_eq!(steps, Step::INVESTIGATION);
        } else {
            assert_eq!(steps, Step::CHALLENGE);
        }
    }
}
