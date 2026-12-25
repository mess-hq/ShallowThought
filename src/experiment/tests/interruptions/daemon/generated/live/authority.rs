use super::*;

#[test]
fn lost_dispatch_needs_fresh_generation_consent_for_the_same_selection() {
    for cli in PROVIDERS {
        let f = setup(cli, false);
        let mut owner = f.serve("dispatch");
        let submit = f
            .client(&cli.submit())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        owner.checkpoint("dispatch");
        owner.crash();
        let receipt = status_json(submit.wait_with_output().unwrap());
        let id = receipt["run_id"].as_str().unwrap();
        let mut restarted = f.serve("");
        let before = f.wait_state(id, "interrupted");
        assert_eq!(before["worker"]["attempts"], json!([]));
        assert_eq!(f.json(&cli.submit()), receipt);
        let mixed = cli.generate(id).replace(&cli.grant(), "--trust-local");
        assert_eq!(f.client(&mixed).output().unwrap().status.code(), Some(2));
        finish(
            &mut f.client(&format!("tho resume --trust-local {id}")),
            &cli.grant(),
        );
        let other_cli = if cli == Claude { Codex } else { Claude };
        // Even a matching grant and table for another provider cannot replace
        // the accepted selection, including on a newly started owner.
        finish(&mut f.client(&other_cli.generate(id)), "matching");
        let file = f.root.path().join(format!("{}.toml", cli.name()));
        let selection = fs::read_to_string(&file).unwrap();

        for other in [
            selection.replace(cli.model(), "claude-opus-4-6"),
            selection.replace("fixture-cli", "different"),
            format!("{selection}{}", cli.option("low")),
            format!("max_elapsed_seconds=10\n{selection}"),
            selection
                .replace("2.1.353", "2.1.354")
                .replace("0.179.0", "0.180.0"),
        ] {
            fs::write(&file, other).unwrap();
            finish(&mut f.client(&cli.generate(id)), "matching");
        }

        assert!(read_log(&f, "workers").is_empty());
        fs::write(file, selection).unwrap();
        // The client granting generation can have a different private login
        // directory than either the submitter or the restarted owner.
        let login = f.root.path().join("caller-login");
        fs::create_dir(&login).unwrap();
        let key = if cli == Claude {
            "CLAUDE_CONFIG_DIR"
        } else {
            "CODEX_HOME"
        };
        finish(f.client(&cli.generate(id)).env(key, "relative"), "absolute");
        assert!(read_log(&f, "workers").is_empty());
        assert!(read_log(&f, "preflights").is_empty());
        finish(f.client(&cli.generate(id)).env(key, login), "");
        let end = f.wait_state(id, "paused");
        no_leaks(&end["worker"].to_string(), f.root.path());
        assert_eq!(end["worker"]["attempts"].as_array().unwrap().len(), 1);
        assert_eq!(
            end["worker"]["candidate_sha256"],
            bundle::digest(ORDERED.as_bytes())
        );
        assert_eq!(end["deadline_unix_ms"], receipt["deadline_unix_ms"]);
        finish(&mut f.client(&cli.generate(id)), "unstarted");
        assert_eq!(read_log(&f, "workers"), [cli.verb()]);
        assert_eq!(read_log(&f, "preflights").len(), usize::from(cli == Claude));
        f.calls(&[]);
        restarted.stop(&f);
    }
}

#[test]
fn losing_a_live_child_blocks_even_after_a_late_reply() {
    for (cli, checking) in [(Codex, false), (Claude, false), (Claude, true)] {
        let f = setup(cli, false);
        mode(&f, if checking { "check-hold" } else { "hold" });
        let mut owner = f.serve("");
        let receipt = f.json(&cli.submit());
        let id = receipt["run_id"].as_str().unwrap();
        wait_for(
            &f,
            if checking {
                "status.ready"
            } else {
                "writer.ready"
            },
        );
        owner.crash();
        let offline = f.wait_state(id, "blocked");
        assert_eq!(offline["cleanup"], "unconfirmed");
        let attempt = offline["outstanding"]["id"].as_str().unwrap();
        assert_eq!(offline["outstanding"]["step"], "worker");
        assert!(offline["worker"]["candidate_sha256"].is_null());
        assert!(offline["worker"]["attempts"][0]["usage"].is_null());
        let mut next = f.serve("");
        assert_eq!(f.json(&cli.submit()), receipt);
        finish(&mut f.client(&cli.generate(id)), "cleanup unconfirmed");
        finish(
            &mut f.client(&format!("tho resume --trust-local {id}")),
            "cleanup unconfirmed",
        );
        finish(&mut f.client(&format!("tho cancel {id}")), "");
        fs::write(f.root.path().join("release"), "").unwrap();
        wait_for(&f, "released");
        finish(
            &mut f.client(&format!("tho retry --trust-local {id} {attempt}")),
            "cleanup unconfirmed",
        );
        finish(
            &mut f.client(&cli.submit().replace("--out result", "--out other")),
            "slot held",
        );
        let end = f.wait_state(id, "blocked");

        for key in ["outstanding", "worker", "deadline_unix_ms", "cleanup"] {
            assert_eq!(end[key], offline[key]);
        }

        assert_eq!(read_log(&f, "preflights").len(), usize::from(cli == Claude));

        if checking {
            assert!(read_log(&f, "workers").is_empty());
            assert!(!f.root.path().join("prompt").exists());
        } else {
            assert_eq!(read_log(&f, "workers"), [cli.verb()]);
        }

        assert!(read_log(&f, "publications").is_empty());
        f.calls(&[]);
        next.stop(&f);
    }
}

#[test]
fn cancel_and_deadline_close_generation_and_review_to_late_results() {
    for cli in PROVIDERS {
        for cancel in [true, false] {
            for point in ["writing", "worker-handoff", "worker-accepted"] {
                let hold = if point == "writing" {
                    Hold::Provider {
                        mode: "hold",
                        marker: "writer.ready",
                    }
                } else {
                    Hold::Owner(point)
                };

                let (f, mut owner, receipt) = if cancel {
                    hold.run(cli)
                } else {
                    hold.run_before_deadline(cli)
                };

                let id = receipt["run_id"].as_str().unwrap();

                if cancel {
                    finish(&mut f.client(&format!("tho cancel {id}")), "");
                } else {
                    failures::await_deadline(&receipt);
                }

                if point != "writing" {
                    owner.release();
                }

                let end = f.wait_state(id, if cancel { "cancelled" } else { "expired" });
                let accepted = point == "worker-accepted";
                assert_eq!(end["deadline_unix_ms"], receipt["deadline_unix_ms"]);
                assert_eq!(end["cleanup"], "confirmed");
                assert_eq!(end["result"], "unresolved");
                assert!(end["approved_candidate_sha256"].is_null());
                assert_eq!(end["publication"] == "published", accepted);
                assert_eq!(end["worker"]["candidate_sha256"].is_string(), accepted);
                assert_eq!(end["worker"]["attempts"].as_array().unwrap().len(), 1);
                let sha = bundle::digest(ORDERED.as_bytes());
                finish(&mut f.client(&trust(id, &sha)), "UNRESOLVED");
                assert_eq!(read_log(&f, "workers"), [cli.verb()]);
                f.calls(&[]);
                owner.stop(&f);

                // A complete, correctly addressed answer arrives after settlement.
                // Even its original owner can no longer accept another byte.
                let before = fs::read(f.database()).unwrap();
                let mut saved = Store::open(&f.out, false).unwrap();
                let attempt = saved.journal.worker_attempts[0].clone();
                let (capture, answer) = failures::late_success(&receipt, &attempt.id);
                let error = saved
                    .complete_worker(
                        &attempt.owner,
                        &attempt.id,
                        Duration::from_millis(1),
                        &capture,
                        &worker::Observation::default(),
                        Ok(answer),
                    )
                    .unwrap_err();
                assert!(error.to_string().contains("stale or duplicate"));
                drop(saved);
                assert_eq!(fs::read(f.database()).unwrap(), before);

                if accepted {
                    assert!(f.record()["worker"]["approved_candidate_sha256"].is_null());
                    let err = refuse_before_execution(&f.out);
                    assert!(err.contains("UNRESOLVED"), "{err}");
                    // A pre-launch closure cannot contain tool output, even
                    // if the stream and record checksums agree.
                    let mut forged = f.record();
                    fs::write(f.out.join("version.stdout"), "tool ran").unwrap();
                    forged["attempts"][0]["stdout_sha256"] = json!(bundle::digest(b"tool ran"));
                    f.replace_record(&forged);
                    let err = refuse_before_execution(&f.out);
                    assert!(err.contains("invalid evidence"), "{err}");
                }

                println!(
                    "{point} -> {}. One generation, cleanup confirmed, zero evaluator calls, late delivery refused.",
                    end["state"]
                );
            }
        }
    }
}

#[test]
fn identical_bytes_need_a_separate_grant_in_each_run_on_cold_and_warm_owners() {
    for order in [PROVIDERS, [Claude, Codex]] {
        let f = setup(order[0], false);
        let mut calls = Vec::new();
        let mut launches = Vec::new();
        let mut ids = Vec::<String>::new();
        let sha = bundle::digest(ORDERED.as_bytes());

        for cli in order {
            cli.respond(&f, ORDERED, true);
            let cmd = cli
                .submit()
                .replace("--out result", &format!("--out {}", cli.name()));
            finish(
                &mut f.client(&cmd.replace(
                    &cli.grant(),
                    if cli == Codex {
                        "--allow-provider claude"
                    } else {
                        "--allow-codex"
                    },
                )),
                "matching",
            );
            let receipt = f.json(&cmd);
            let id = receipt["run_id"].as_str().unwrap();
            let paused = f.wait_state(id, "paused");
            assert_eq!(paused["worker"]["candidate_sha256"], sha);
            assert!(paused["approved_candidate_sha256"].is_null());
            assert!(paused["completed"].as_array().unwrap().is_empty());
            assert_eq!(f.json(&cmd), receipt);

            if cli == Codex {
                assert_eq!(
                    f.json(&cmd.replace("--allow-provider codex", "--allow-codex")),
                    receipt
                );
            }

            if let Some(earlier) = ids.first() {
                finish(&mut f.client(&trust(earlier, &sha)), "");
                assert_eq!(
                    f.wait_state(id, "paused")["approved_candidate_sha256"],
                    Value::Null
                );
            }

            launches.push(cli.verb());
            assert_eq!(read_log(&f, "workers"), launches);
            f.calls(&calls);
            finish(&mut f.client(&trust(id, &sha)), "");
            let end = f.wait_state(id, "finished");
            assert_eq!(end["approved_candidate_sha256"], sha);
            assert_eq!(end["result"], "passed");
            calls.extend(ALL);
            f.calls(&calls);
            ids.push(id.to_owned());
        }

        assert_ne!(ids[0], ids[1]);
        assert_eq!(read_log(&f, "publications"), ["published", "published"]);
        finish(&mut f.client("tho daemon stop"), "");
    }
}
