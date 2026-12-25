use super::*;

fn damaged(bytes: &[u8]) -> Error {
    replay(bytes, &digest(bytes)).unwrap_err()
}

#[track_caller]
fn refused(build: &[u8], run: &[u8]) {
    let err = pair(build, run).unwrap_err();

    // Recompute both the outer and per-attempt hashes. The structural
    // checks and host links must stand on their own.
    let (whole, _) = pair(BUILD, RUN).unwrap();
    let bytes = edit(&whole, |v| {
        for (id, raw) in [("b1", build), ("r1", run)] {
            let entry = &mut v["captures"][id]["recorded"];
            entry["sha256"] = digest(raw).into();
            entry["raw"] = std::str::from_utf8(raw).unwrap().into();
        }
    });
    assert_eq!(damaged(&bytes).to_string(), err.to_string());
}

#[test]
fn every_field_is_required_even_when_null() {
    for base in [BUILD, RUN] {
        let record: Value = serde_json::from_slice(base).unwrap();

        for key in record.as_object().unwrap().keys() {
            let removed = edit(base, |r| {
                r.as_object_mut().unwrap().remove(key);
            });

            if base == BUILD {
                refused(&removed, RUN);
            } else {
                refused(BUILD, &removed);
            }
        }
    }

    let timeout = edit(RUN, |r| {
        r["status"] = "timeout".into();
        r.as_object_mut().unwrap().remove("code");
    });
    refused(BUILD, &timeout);
}

#[test]
fn exact_records_reject_duplicates_extra_keys_types_and_trailing_values() {
    let raw = std::str::from_utf8(RUN).unwrap();

    for changed in [
        format!("{raw} null"),
        raw.replace("\"version\":1", "\"version\":1,\"version\":1"),
        raw.replace("\"code\":0", r#""code":0,"co\u0064e":0"#),
        raw.replace("\"cpu_ms\":null", "\"cpu_ms\":null,\"cpu_ms\":null"),
        raw.replace("\"processes\":1", "\"processes\":1,\"processes\":1"),
        raw.replace("\"processes\":1", "\"processes\":1,\"extra\":false"),
        raw.replace("\"processes\":1", "\"processes\":1.0"),
        raw.replace("\"stderr\":[]", "\"stderr\":[],\"extra\":0"),
        raw.replace("\"elapsed_ms\":5", "\"elapsed_ms\":5.0"),
    ] {
        refused(BUILD, changed.as_bytes());
    }

    for (key, value) in [
        ("version", json!(2)),
        ("version", json!("1")),
        ("mode", json!("other")),
        ("mode", json!({"simulated":null})),
        ("phase", json!({"run":null})),
        ("status", json!({"exit":null})),
        ("cleanup", json!({"confirmed":null})),
        ("attempt", json!(1)),
        ("runner", Value::Null),
        ("status", json!("ok")),
        ("code", Value::Null),
        ("code", json!(-1)),
        ("cpu_ms", json!(-1)),
        ("elapsed_ms", json!(-1)),
        ("peak_bytes", json!(-1)),
        ("stdout", json!("answer")),
        ("stdout", json!([256])),
        ("stderr", json!([-1])),
        (
            "limits",
            json!([1000, 500, 67108864, 1048576, 1, 4096, 4096]),
        ),
        ("truncated", json!(1)),
        ("cleanup", json!("unknown")),
        ("cleanup", json!("not_started")),
        ("source_sha256", json!(digest(b"source-v1").to_uppercase())),
        ("artifact_sha256", Value::Null),
        ("input_sha256", Value::Null),
    ] {
        refused(BUILD, &edit(RUN, |r| r[key] = value));
    }
}

#[test]
fn the_host_checks_attempt_phase_input_artifact_and_all_pins() {
    for (field, changed) in [
        ("phase", "build"),
        ("attempt", "b1"),
        ("attempt", "other"),
        ("runner", "fixture-2"),
        ("toolchain", "go-2"),
        ("policy", "looser"),
        ("mode", "isolated"),
        ("mode", "reviewed_fixture"),
    ] {
        refused(BUILD, &edit(RUN, |r| r[field] = changed.into()));
    }

    for field in ["input_sha256", "artifact_sha256", "source_sha256"] {
        refused(BUILD, &edit(RUN, |r| r[field] = digest(b"another").into()));
    }

    for (field, value) in [
        ("input_sha256", json!(digest(INPUT.as_bytes()))),
        ("artifact_sha256", Value::Null),
        ("source_sha256", json!(digest(b"another"))),
        ("phase", json!("run")),
        ("mode", json!("reviewed_fixture")),
        ("attempt", json!("r1")),
        ("code", json!(1)),
    ] {
        refused(&edit(BUILD, |b| b[field] = value), RUN);
    }

    let as_build = edit(BUILD, |v| v["attempt"] = "r1".into());
    assert!(
        pair(BUILD, &as_build)
            .unwrap_err()
            .to_string()
            .contains("phase")
    );
    let other = edit(RUN, |r| r["artifact_sha256"] = digest(b"another").into());
    assert!(
        pair(BUILD, &other)
            .unwrap_err()
            .to_string()
            .contains("another build artifact")
    );
}

#[test]
fn hashes_cover_exact_bytes_and_all_host_assignments() {
    let spaced = [b" \n", RUN, b" \t"].concat();
    let (bytes, _) = pair(BUILD, &spaced).unwrap();
    let trusted = digest(&bytes);
    let saved: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        saved["captures"]["r1"]["recorded"]["sha256"],
        digest(&spaced)
    );
    assert_ne!(RUN_SHA, digest(&spaced));
    assert!(replay(&bytes, &trusted).is_ok());

    let changed = edit(&bytes, |v| {
        v["captures"]["r1"]["recorded"]["raw"] = std::str::from_utf8(RUN).unwrap().into()
    });
    assert!(matches!(replay(&changed, &trusted), Err(Error::Untrusted)));
    assert!(
        damaged(&changed)
            .to_string()
            .contains("changed execution record")
    );

    for field in ["revision", "rule", "format", "suite", "index"] {
        let changed = edit(&bytes, |v| {
            let manifest = &mut v["manifest"];
            match field {
                "revision" => manifest["revision"] = json!(3),
                "rule" => manifest["rule"] = "changed".into(),
                "format" => manifest["format"] = "quantities_v1".into(),
                "suite" => manifest["suite"]["plan"]["stop"] = "changed".into(),
                _ => manifest["index"]["programs"][0]["runs"][0]["attempt"] = "b1".into(),
            }
        });
        assert!(
            damaged(&changed)
                .to_string()
                .contains("changed frozen manifest")
        );
    }

    let missing = edit(&bytes, |v| {
        v["captures"].as_object_mut().unwrap().remove("r1");
    });
    assert!(
        damaged(&missing)
            .to_string()
            .contains("missing execution record")
    );
}

#[test]
fn phase_limits_can_differ_but_no_record_may_choose_them() {
    let long_build = edit(BUILD, |b| b["limits"]["wall_ms"] = 30_000.into());
    refused(&long_build, RUN);
    let mut selected = pins();
    selected.build.wall_ms = positive(30_000);
    let bundle = frozen(&[case("zero")], selected)
        .submit::<Error, _>(&mut Ledger::default(), |_, input| {
            Ok(if input.is_some() {
                RUN.to_vec()
            } else {
                long_build.clone()
            })
        })
        .unwrap();

    for result in both(bundle) {
        assert_eq!(result.findings[0].outcome(), Outcome::Passed);
    }

    let changed = edit(RUN, |r| r["limits"]["cpu_ms"] = 0.into());
    refused(BUILD, &changed);

    for stream in ["stdout", "stderr"] {
        refused(BUILD, &edit(RUN, |r| r[stream] = json!(vec![0; 4097])));
        let mut selected = pins();
        selected.run.stdout_bytes = positive(70_000);
        selected.run.stderr_bytes = positive(70_000);
        let oversized = edit(RUN, |r| {
            r["limits"] = json!(selected.run);
            r[stream] = json!(vec![0; 65_537]);
        });
        let error = frozen(&[case("zero")], selected)
            .submit::<Error, _>(&mut Ledger::default(), |_, input| {
                Ok(if input.is_some() {
                    oversized.clone()
                } else {
                    BUILD.to_vec()
                })
            })
            .unwrap_err();
        assert!(error.to_string().contains("oversized"));
    }
}

#[test]
fn identical_inputs_need_distinct_host_assignments() {
    let cases = [case("a"), case("b")];
    let duplicated = Evidence::freeze(
        suite(&cases, &["positive"]),
        1,
        format(),
        pins(),
        [("sign", "source-v1")],
        |_| "same".into(),
    );
    assert!(
        duplicated
            .unwrap_err()
            .to_string()
            .contains("repeated attempt")
    );

    let mut number = 0;
    let recorded = frozen(&cases, pins())
        .submit::<Error, _>(&mut Ledger::default(), |request, input| {
            if input.is_none() {
                return Ok(BUILD.to_vec());
            }

            assert_eq!(input, Some(INPUT));
            number += 1;
            Ok(edit(RUN, |r| r["attempt"] = request.attempt.into()))
        })
        .unwrap();
    assert_eq!(number, 2);
    let swapped = edit(&recorded.0, |v| {
        v["captures"]["r2"] = v["captures"]["r1"].clone();
    });
    assert!(damaged(&swapped).to_string().contains("wrong attempt"));

    for result in both(recorded) {
        assert_eq!(result.findings[0].outcome(), Outcome::Passed);
        assert_ne!(run_of(&result, "a").attempt, run_of(&result, "b").attempt);
    }
}

#[test]
fn each_trial_requires_its_own_input_even_when_both_are_in_the_manifest() {
    let mut other = case("b");
    other["input"]["n"] = json!(-1);
    let recorded = frozen(&[case("a"), other], pins())
        .submit::<Error, _>(&mut Ledger::default(), |request, input| {
            let Some(input) = input else {
                return Ok(BUILD.to_vec());
            };
            assert_eq!(
                request.input_sha256,
                Some(digest(input.as_bytes()).as_str())
            );
            Ok(edit(RUN, |r| {
                r["attempt"] = request.attempt.into();
                r["input_sha256"] = json!(request.input_sha256);
            }))
        })
        .unwrap();
    let changed = edit(&recorded.0, |v| {
        let capture = &mut v["captures"]["r2"]["recorded"];
        let raw = edit(RUN, |r| r["attempt"] = "r2".into());
        capture["sha256"] = digest(&raw).into();
        capture["raw"] = String::from_utf8(raw).unwrap().into();
    });
    assert!(damaged(&changed).to_string().contains("wrong case input"));

    for result in both(recorded) {
        assert_eq!(result.findings[0].outcome(), Outcome::Passed);
    }
}

#[test]
fn nested_input_and_plan_keys_are_unambiguous_before_quotes_or_references_are_read() {
    let plan = r#"{"stop":"nonpositive"}"#;
    let cases = json!({"version":1,"cases":[case("zero")]}).to_string();

    for (plan, written) in [
        (r#"{"stop":"ignore","stop":"nonpositive"}"#, cases.clone()),
        (plan, cases.replace(INPUT, r#"{"n":[{"x":0,"x":0}]}"#)),
    ] {
        let suite = Suite::new(
            plan,
            r#"{"version":1,"checks":[{"name":"positive"}]}"#,
            "",
            &written,
        )
        .unwrap();
        let err = Evidence::freeze(
            suite,
            1,
            format(),
            pins(),
            [("sign", "source-v1")],
            attempts(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("repeated key"), "{err}");
    }
}
