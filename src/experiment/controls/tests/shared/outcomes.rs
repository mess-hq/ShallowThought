use super::*;

/// The first case matches. Both use the same bytes and distinct attempts.
fn after_match(last: &[u8]) -> [Replay; 2] {
    let evidence = frozen(&[case("first"), case("last")], pins());
    let saved = evidence
        .submit::<Error, _>(&mut Ledger::default(), |request, _| {
            Ok(match request.attempt {
                "b1" => BUILD.to_vec(),
                "r1" => RUN.to_vec(),
                "r2" => edit(last, |r| r["attempt"] = "r2".into()),
                _ => panic!("unexpected dispatch"),
            })
        })
        .unwrap();
    let results = both(saved);

    for result in &results {
        assert_eq!(result.findings[0].judgments["first"], Judgment::Matched);
    }

    results
}

#[test]
fn only_clean_trials_can_fail_a_control() {
    for bytes in [ANSWER, WRONG, b"{", &[255]] {
        let run = edit(RUN, |r| r["stdout"] = json!(bytes));

        for result in after_match(&run) {
            let finding = &result.findings[0];
            let trial = &finding.judgments["last"];
            assert_eq!(run_of(&result, "last").stdout, bytes);

            if bytes == ANSWER {
                assert_eq!(finding.outcome(), Outcome::Passed);
                assert_eq!(trial, &Judgment::Matched);
            } else {
                assert_eq!(finding.outcome(), Outcome::Failed);
                assert_eq!(finding.decisive.as_deref(), Some("last"));

                if bytes == WRONG {
                    assert!(matches!(trial, Judgment::Mismatch(_)));
                } else {
                    assert!(matches!(trial, Judgment::Rejected(_)));
                }
            }
        }
    }
}

#[test]
fn incomplete_executions_never_admit_even_the_right_answer() {
    for (status, code, cleanup, truncated) in [
        ("exit", Some(2), "confirmed", false),
        ("exit", Some(0), "confirmed", true),
        ("timeout", None, "confirmed", false),
        ("signal", Some(9), "confirmed", false),
        ("resource_limit", None, "confirmed", false),
        ("output_limit", None, "confirmed", true),
        ("cancelled", None, "confirmed", false),
        ("unavailable", None, "not_started", false),
        ("io_error", None, "confirmed", false),
        ("uncertain", None, "unknown", true),
    ] {
        let run = edit(RUN, |r| {
            r["status"] = status.into();
            r["code"] = json!(code);
            r["cleanup"] = cleanup.into();
            r["truncated"] = truncated.into();
            r["stderr"] = json!([255, 0, 65]);

            if status == "output_limit" {
                r["stderr"] = json!(vec![255; 4096]);
            }
        });

        for result in after_match(&run) {
            let finding = &result.findings[0];
            assert_eq!(finding.outcome(), Outcome::Incomplete, "{status}");
            assert_eq!(finding.decisive.as_deref(), Some("last"));
            let Judgment::Incomplete(reason) = &finding.judgments["last"] else {
                panic!("expected an incomplete trial");
            };
            assert!(reason.contains(status) && reason.contains(cleanup));
            let record = run_of(&result, "last");
            assert_eq!(record.truncated, truncated);
            assert_eq!(record.stdout, ANSWER);
            assert_eq!(record.code, code);
            assert_eq!(record.stderr[0], 255);

            if status == "uncertain" {
                assert_eq!(record.status, Status::Uncertain);
                assert_eq!(record.cleanup, Cleanup::Unknown);
            }
        }
    }
}

#[test]
fn invalid_status_combinations_are_integrity_errors() {
    for (status, code, cleanup) in [
        ("exit", None, "confirmed"),
        ("signal", Some(0), "confirmed"),
        ("signal", None, "confirmed"),
        ("timeout", Some(0), "confirmed"),
        ("exit", Some(0), "unknown"),
        ("uncertain", None, "confirmed"),
        ("unavailable", None, "confirmed"),
        ("output_limit", None, "confirmed"),
        ("uncertain", Some(2), "unknown"),
    ] {
        let broken = edit(RUN, |r| {
            r["status"] = status.into();
            r["code"] = json!(code);
            r["cleanup"] = cleanup.into();
        });
        assert!(
            matches!(pair(BUILD, &broken), Err(Error::Inconsistent(_))),
            "{status}"
        );
    }
}

#[test]
fn host_diagnostics_must_agree_with_the_phase_status_and_cleanup() {
    let io_run = edit(RUN, |r| {
        r["status"] = "io_error".into();
        r["code"] = Value::Null;
    });

    for (run, detail) in [
        (RUN, IoFailure::Collect(IoCause::Other)),
        (&io_run, IoFailure::ReadArtifact(IoCause::NotFound)),
        (&io_run, IoFailure::VerifyArtifact(IoCause::NotFound)),
        (&io_run, IoFailure::Launch(IoCause::PermissionDenied)),
    ] {
        let result = frozen(&[case("zero")], pins()).submit::<Error, _>(
            &mut Ledger::default(),
            |_, input| {
                Ok(match input {
                    None => BUILD.to_vec().into(),
                    Some(_) => Delivery {
                        bytes: run.to_vec(),
                        notes: Notes {
                            io: Some(detail),
                            runner: None,
                        },
                    },
                })
            },
        );
        assert!(matches!(result, Err(Error::Inconsistent(_))));

        // A renewed outer digest must still reach the same consistency check.
        let (saved, _) = pair(BUILD, run).unwrap();
        let changed = edit(&saved, |v| {
            v["captures"]["r1"]["recorded"]["io"] = json!(detail)
        });
        assert!(matches!(
            replay(&changed, &digest(&changed)),
            Err(Error::Inconsistent(_))
        ));
    }
}

#[test]
fn an_unsuccessful_build_cannot_dispatch_any_trial() {
    for (status, code, cleanup, truncated) in [
        ("exit", Some(2), "confirmed", false),
        ("exit", Some(0), "confirmed", true),
        ("timeout", None, "confirmed", false),
        ("unavailable", None, "not_started", false),
        ("uncertain", None, "unknown", true),
    ] {
        let build = edit(BUILD, |r| {
            r["status"] = status.into();
            r["code"] = json!(code);
            r["cleanup"] = cleanup.into();
            r["truncated"] = truncated.into();
            r["artifact_sha256"] = Value::Null;
        });
        let mut dispatched = 0;
        let saved = frozen(&[case("a"), case("b")], pins())
            .submit::<Error, _>(&mut Ledger::default(), |request, input| {
                assert!(input.is_none() && request.artifact.is_none());
                dispatched += 1;
                Ok(build.clone())
            })
            .unwrap();
        assert_eq!(dispatched, 1);

        for result in both(saved) {
            assert_eq!(result.findings[0].outcome(), Outcome::Incomplete);
            assert!(
                result.findings[0]
                    .judgments
                    .values()
                    .all(|j| matches!(j, Judgment::Unstarted(_)))
            );
            assert!(render("numbers", &result, "again").contains(status));
        }
    }
}

#[test]
fn a_mismatch_is_decisive_on_either_side_of_a_timeout() {
    for (timeout, attempt) in [("first", "r1"), ("second", "r2")] {
        let saved = frozen(&[case("first"), case("second")], pins())
            .submit::<Error, _>(&mut Ledger::default(), |request, _| {
                if request.input_sha256.is_none() {
                    return Ok(BUILD.to_vec());
                }

                Ok(edit(RUN, |r| {
                    r["attempt"] = request.attempt.into();

                    if request.attempt == attempt {
                        r["status"] = "timeout".into();
                        r["code"] = Value::Null;
                    } else {
                        r["stdout"] = json!(WRONG);
                    }
                }))
            })
            .unwrap();

        for result in both(saved) {
            let finding = &result.findings[0];
            assert_eq!(finding.outcome(), Outcome::Failed);
            let decisive = finding.decisive.as_ref().unwrap();
            assert_ne!(decisive, timeout);
            assert!(matches!(finding.judgments[decisive], Judgment::Mismatch(_)));
            assert!(matches!(
                finding.judgments[timeout],
                Judgment::Incomplete(_)
            ));
        }
    }
}

#[test]
fn the_two_appendix_variants_keep_their_exact_r1_bytes() {
    let raw = std::str::from_utf8(RUN).unwrap();
    let timeout = raw.replace(
        r#""status":"exit","code":0"#,
        r#""status":"timeout","code":null"#,
    );
    let invalid = raw.replace(&json!(ANSWER).to_string(), "[255]");

    for (bytes, expected, stdout) in [
        (timeout, Outcome::Incomplete, ANSWER),
        (invalid, Outcome::Failed, &[255][..]),
    ] {
        let (bundle, live) = pair(BUILD, bytes.as_bytes()).unwrap();
        let saved: Value = serde_json::from_slice(&bundle).unwrap();
        assert_eq!(saved["captures"]["r1"]["recorded"]["raw"], bytes);

        for result in both((bundle, live)) {
            let record = run_of(&result, "zero");
            assert_eq!(record.stdout, stdout);
            assert_eq!(result.findings[0].outcome(), expected);
        }
    }
}
