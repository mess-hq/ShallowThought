use super::*;
use serde_json::{Value, json};

pub(in crate::experiment::planning::review::evaluator) fn setup() -> Setup {
    let mut setup = Setup {
        version: 2,
        sweep_revision: REVISION.into(),
        rustc: "1.100.1".into(),
        build_manifest_sha256: String::new(),
        stock_sha256: digest(b"stock"),
        ten_sha256: digest(b"ten"),
        twenty_five_sha256: digest(b"twenty five"),
        host_sha256: go::tests::selection().candidate.instance_sha256,
        tree_sha256: digest(b"private fixture"),
        root_sha256: digest(b"/fixture"),
        expected_bytes: 920_346_624,
        fixture: "tree-8-5-5-warm-ext4".into(),
        workers: 4,
        scan_ms: 3000,
        total_ms: 300_000,
        predictions: BTreeMap::from([
            ("short".into(), ["L".into(), "P".into()]),
            ("little".into(), ["B".into(), "B".into()]),
            ("both".into(), ["P".into(), "P".into()]),
        ]),
    };
    setup.build_manifest_sha256 = digest(&setup.manifest().unwrap());
    setup
}

pub(in crate::experiment::planning::review::evaluator) fn summary() -> Value {
    json!({
        "schema_version":1, "kind":"scan", "generated_at":"2026-01-01T00:00:00.800Z",
        "tool":{"name":"sweep","version":"0.2.0"},
        "scan":{"started_at":"2026-01-01T00:00:00.720Z","complete":true,"duration_ms":80,"workers":4,
            "entries":224693,"cross_devices":false,"follow_symlinks":false,"interrupted":false},
        "presentation":{"depth":0,"top":20,"min_size_bytes":0,"sort":"allocated"},
        "issues":{"total":0},
        "totals":{"files":187245,"dirs":37448,"symlinks":0,"others":0,
            "unreadable":0,"not_scanned":0,"skipped":0,"warnings":0,"errors":0,"lower_bound":false,
            "logical_bytes":154327329,"allocated_bytes":920346624,"unique_bytes":920346624},
        "roots":[{"status":"scanned","requested":"/fixture","path":"/fixture",
            "entry":{"name":"/fixture","path":"/fixture","kind":"dir","state":"scanned","complete":true,
                     "files":187245,"dirs":37448,"logical_bytes":154327329,"allocated_bytes":920346624,"unique_bytes":920346624}}]
    })
}

#[test]
fn complete_summaries_require_exact_counts_root_scope_and_safeguards() {
    let setup = setup();
    let valid = |doc: &Value| summary::valid(&serde_json::to_vec(doc).unwrap(), &setup, 80_000);
    assert!(valid(&summary()));

    for (path, wrong) in [
        ("/kind", json!("disk")),
        ("/tool/version", json!("older")),
        ("/issues/total", json!(1)),
        ("/scan/interrupted", json!(true)),
        ("/scan/complete", json!(false)),
        ("/scan/cross_devices", json!(true)),
        ("/scan/follow_symlinks", json!(true)),
        ("/scan/workers", json!(1)),
        ("/scan/duration_ms", json!(81)),
        ("/presentation/depth", json!(1)),
        ("/presentation/sort", json!("logical")),
        ("/presentation/top", json!(0)),
        ("/totals/logical_bytes", json!(0)),
        ("/totals/dirs", json!(37449)),
        ("/totals/files", json!(1)),
        ("/totals/unique_bytes", json!(0)),
        ("/totals/skipped", json!(1)),
        ("/roots/0/path", json!("/other")),
        ("/roots/0/entry/complete", json!(false)),
        ("/roots/0/entry/unique_bytes", json!(1)),
    ] {
        let mut doc = summary();
        *doc.pointer_mut(path).unwrap() = wrong;
        assert!(!valid(&doc), "{path}");
    }

    let repeated =
        summary()
            .to_string()
            .replacen("\"workers\":4", "\"workers\":1,\"workers\":4", 1);
    assert!(!summary::valid(repeated.as_bytes(), &setup, 80_000));
}

#[test]
fn choose_first_from_predictions_then_alternate_with_two_checked_warmups() {
    let mut setup = setup();
    setup.validate().unwrap();
    assert_eq!(setup.caps().unwrap(), [10, 25]);
    let order = setup.order().unwrap();
    assert_eq!(order.len(), 52);
    let polls: Vec<_> = order.iter().map(|(_, p)| p.as_str()).collect();
    assert_eq!(
        polls[0..8],
        ["50", "10", "50", "10", "10", "50", "50", "10"]
    );
    assert_eq!(
        polls[26..34],
        ["50", "25", "50", "25", "25", "50", "50", "25"]
    );

    setup.predictions.get_mut("short").unwrap().swap(0, 1);
    assert_eq!(setup.caps().unwrap(), [25, 10]);
    assert!(
        setup.validate().is_err(),
        "the reviewed predictions cannot be changed"
    );
    setup.predictions.retain(|k, _| k == "both");
    assert!(setup.caps().is_err());

    let mut swapped = self::setup();
    std::mem::swap(&mut swapped.ten_sha256, &mut swapped.stock_sha256);
    assert!(swapped.validate().is_err());
}

/// Compare the static operator inputs with separately retained digests.
/// The reader has no grant. No snapshot or launch is needed to verify them.
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
#[test]
#[ignore = "operator only, see examples/sweep-92/poll"]
fn retained_poll_inputs_match_the_independent_walk() {
    let dir = std::path::PathBuf::from(std::env::var_os("ST_POLL_INPUTS").unwrap());
    let manifest = collector::read(&dir.join("builds.json"), 4096).unwrap();
    let mut setup = setup();
    setup.build_manifest_sha256 = std::env::var("ST_POLL_BUILDS_SHA256").unwrap();
    assert_eq!(digest(&manifest), setup.build_manifest_sha256);
    let doc: Value = serde_json::from_slice(&manifest).unwrap();
    let [stock, ten, twenty]: [String; 3] =
        serde_json::from_value(doc["executables"].clone()).unwrap();
    setup.stock_sha256 = stock;
    setup.ten_sha256 = ten;
    setup.twenty_five_sha256 = twenty;
    setup.tree_sha256 = std::env::var("ST_POLL_TREE_SHA256").unwrap();
    setup.expected_bytes = std::env::var("ST_POLL_BYTES").unwrap().parse().unwrap();
    setup.root_sha256 = digest(dir.join("tree").as_os_str().as_encoded_bytes());
    setup.validate().unwrap();
    Images::read_from(&dir, &setup).unwrap();
}
