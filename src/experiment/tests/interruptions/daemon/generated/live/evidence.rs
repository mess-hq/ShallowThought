use super::*;

#[test]
fn damaged_source_cannot_be_reviewed_or_approved() {
    for cli in PROVIDERS {
        let f = setup(cli, false);
        let mut owner = f.serve("");
        let receipt = f.json(&cli.submit());
        let id = receipt["run_id"].as_str().unwrap();
        f.wait_state(id, "paused");
        owner.stop(&f);
        Connection::open(f.database())
            .unwrap()
            .execute(
                "UPDATE inputs SET data=? WHERE name='candidate'",
                [SORTED.as_bytes()],
            )
            .unwrap();
        let sha = bundle::digest(ORDERED.as_bytes());
        finish(
            &mut f.client(&format!("tho candidate {id}")),
            "candidate checksum mismatch",
        );
        let mut next = f.serve("");
        finish(
            &mut f.client(&trust(id, &sha)),
            "candidate checksum mismatch",
        );
        finish(
            &mut f.client(&trust(id, &bundle::digest(SORTED.as_bytes()))),
            "candidate checksum mismatch",
        );
        assert_eq!(read_log(&f, "workers"), [cli.verb()]);
        f.calls(&[]);
        next.stop(&f);
    }
}

// Rewrite the committed journal with a valid checksum, as a buggy owner or
// a later code path that skipped the control checks could have saved it.
fn rewrite_journal(f: &Fixture, edit: impl FnOnce(&mut Value)) {
    let db = Connection::open(f.database()).unwrap();
    let bytes: Vec<u8> = db
        .query_row("SELECT journal FROM run WHERE id=1", [], |r| r.get(0))
        .unwrap();
    let mut journal: Value = serde_json::from_slice(&bytes).unwrap();
    edit(&mut journal);
    let bytes = serde_json::to_vec(&journal).unwrap();
    let checksum = bundle::digest(&bytes);
    db.execute(
        "UPDATE run SET journal=?, sha256=? WHERE id=1",
        (bytes, checksum),
    )
    .unwrap();
}

// The owner refuses an unapproved resume first, so these checks never run
// in the lifecycle tests. They must hold on their own.
#[test]
fn the_store_admits_live_execution_only_for_the_approved_digest() {
    for cli in PROVIDERS {
        let f = setup(cli, false);
        let mut owner = f.serve("");
        let receipt = f.json(&cli.submit());
        let id = receipt["run_id"].as_str().unwrap();
        f.wait_state(id, "paused");
        owner.stop(&f);
        let sha = bundle::digest(ORDERED.as_bytes());
        let other = bundle::digest(SORTED.as_bytes());

        // A writable owner that bypassed the control checks still records nothing.
        let before = fs::read(f.database()).unwrap();
        let mut store = Store::open(&f.out, false).unwrap();

        for approval in [None, Some(other.clone())] {
            store.journal.managed = Some(Managed::Open);
            store.journal.approved_candidate_sha256 = approval;
            let error = store.begin(Step::Version).unwrap_err().to_string();
            assert!(error.contains("has not been authorized"), "{error}");
        }

        drop(store);
        assert_eq!(fs::read(f.database()).unwrap(), before);

        // A committed journal cannot claim a grant the owner never made.
        for (managed, approval, reason) in [
            ("open", Value::Null, "missing candidate approval"),
            (
                "paused",
                json!(other),
                "approval disagrees with frozen input",
            ),
        ] {
            rewrite_journal(&f, |j| {
                j["managed"] = json!(managed);
                j["approved_candidate_sha256"] = approval;
            });
            let error = Store::open(&f.out, true).err().unwrap().to_string();
            assert!(error.contains(reason), "{managed}: {error}");
            finish(&mut f.client(&format!("tho candidate {id}")), reason);
        }

        // Control: the matching digest loads and admits the first step.
        rewrite_journal(&f, |j| {
            j["managed"] = json!("open");
            j["approved_candidate_sha256"] = json!(sha);
        });
        let mut store = Store::open(&f.out, false).unwrap();
        assert_eq!(store.journal.approved_candidate_sha256, Some(sha));
        store.begin(Step::Version).unwrap();
        assert_eq!(read_log(&f, "workers"), [cli.verb()]);
        f.calls(&[]);
    }
}

#[test]
fn replay_rejects_inconsistent_approval_and_provider_evidence() {
    for cli in PROVIDERS {
        let f = setup(cli, false);
        let mut owner = f.serve("");
        let receipt = f.json(&cli.submit());
        let id = receipt["run_id"].as_str().unwrap();
        f.wait_state(id, "paused");
        finish(
            &mut f.client(&trust(id, &bundle::digest(ORDERED.as_bytes()))),
            "",
        );
        finished(&f, &receipt);
        owner.stop(&f);
        let record = f.record();
        let (key, policy) = if cli == Codex {
            ("codex", "sandbox")
        } else {
            ("provider", "policy")
        };

        for (path, value) in [
            ("/version", json!(3)),
            ("/version", json!(if cli == Codex { 5 } else { 4 })),
            ("/version", json!(99)),
            ("/plan/effective/assignment/runtime", json!("unregistered")),
            ("/worker/approved_candidate_sha256", Value::Null),
            (
                "/worker/approved_candidate_sha256",
                json!(bundle::digest(SORTED.as_bytes())),
            ),
            ("/worker/attempts/0/observed_model", json!("switched")),
            ("/worker/attempts/0/usage/cached_input_tokens", json!(1500)),
            (
                "/worker/attempts/0/completion/stderr",
                json!("transcript-marker"),
            ),
            ("/worker/attempts/0/completion/status", json!({"exit":9})),
            ("/worker/attempts/0/completion/elapsed_ms", json!(900000)),
            (
                &format!("/plan/effective/assignment/{key}/model"),
                json!("other"),
            ),
            (
                &format!("/plan/effective/assignment/{key}/{policy}"),
                json!("workspace-write"),
            ),
            ("/plan/effective/assignment/max_attempts", json!(2)),
        ] {
            let mut changed = record.clone();

            if path.ends_with("/observed_model") {
                changed["worker"]["attempts"][0]["observed_model"] = value;
            } else {
                *changed.pointer_mut(path).unwrap() = value;
            }

            f.replace_record(&changed);
            let error = refuse_before_execution(&f.out);
            assert!(
                !error.contains("report.txt"),
                "{path} should fail before report verification: {error}"
            );
        }

        f.calls(&ALL);
        assert_eq!(read_log(&f, "workers"), [cli.verb()]);
    }
}

#[test]
fn unknown_or_conflicting_worker_evidence_is_refused_without_rewriting_the_journal() {
    for cli in PROVIDERS {
        let f = setup(cli, false);
        let mut owner = f.serve("");
        let receipt = f.json(&cli.submit());
        let id = receipt["run_id"].as_str().unwrap();
        f.wait_state(id, "paused");
        owner.stop(&f);
        let db = f.database();
        let original = fs::read(&db).unwrap();
        let assert_refused = |reason: &str| {
            let before = fs::read(&db).unwrap();

            for read_only in [true, false] {
                let err = Store::open(&f.out, read_only).err().unwrap().to_string();
                assert!(err.contains(reason), "{cli:?}: {reason} - {err}");
                assert_eq!(fs::read(&db).unwrap(), before);
            }

            finish(&mut f.client(&format!("tho candidate {id}")), reason);
            assert_eq!(fs::read(&db).unwrap(), before);
            fs::write(&db, &original).unwrap();
        };

        for schema in [if cli == Codex { 5 } else { 4 }, 99] {
            Connection::open(&db)
                .unwrap()
                .pragma_update(None, "user_version", schema)
                .unwrap();
            assert_refused("unsupported recovery schema");
        }

        rewrite_journal(&f, |j| {
            j["plan"]["effective"]["assignment"]["runtime"] = json!("future-worker");
        });
        assert_refused("unknown variant");
        rewrite_journal(&f, |j| {
            let field = if cli == Codex { "provider" } else { "codex" };
            j["plan"]["effective"]["assignment"][field] = json!({});
        });
        assert_refused("unknown field");
        rewrite_journal(&f, |j| {
            j["worker_attempts"][0]["transcript"] = json!("private-marker");
        });
        assert_refused("unknown field");

        if cli == Claude {
            for (name, value) in [("input_tokens", 1151), ("cache_write_input_tokens", 1)] {
                rewrite_journal(&f, |j| {
                    j["worker_attempts"][0]["usage"][name] = json!(value)
                });
                assert_refused("worker");
            }
        }

        assert_eq!(
            f.json(&format!("tho status {id} --json"))["state"],
            "paused"
        );
        f.calls(&[]);
        assert_eq!(read_log(&f, "workers"), [cli.verb()]);
    }
}
