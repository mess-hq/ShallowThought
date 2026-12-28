//! Hand-scripted replies keyed only by the exact input bytes. The two
//! scripts differ on which of three tree observations they retain. There
//! is no access to a suite, case labels, answers or archived captures.

use serde_json::{Value, json};

const HOLDS: &str = "holds";
const FAILS: &str = "fails";
const BLOCKED: &str = "blocked";
const ALL: [&str; 6] = [HOLDS; 6];
const NONE: [&str; 6] = [BLOCKED; 6];
const TOTALS: [&str; 6] = [HOLDS, FAILS, HOLDS, HOLDS, BLOCKED, BLOCKED];
const SCANS: &[&str] = &["o1", "o2"];
const BOTH: &[&str] = &["o1", "o2", "o5"];
const FAILED_FIRST: &str = "a4048c6c0a59916932b9518f29fcc3f60c5834a7c7c35a42d11f87af5d30a5c5";
const FAILED_LAST: &str = "8e292c38ae27edff0b55b42ab66a8869d70a813acf2b8cb83cb5861d78c491fb";

pub(in super::super) fn response(input: &str, replace: bool) -> Vec<u8> {
    let (tree, ids, wide) = match input {
        // Complete pairs, permuted rows, equal counts, measured zero.
        "a8111d6ba4c84bc6f43c71ef22cafeb61de9285d42cbdf6d3dff45c257b8306a"
        | "c86cf7f2bf3c3d7fae6ede4187c40aa394706588940992d5d378f67c1d02cf44"
        | "d30b02cdbdd70f09922e673e0d37bbc0b8290f242c89168540dca464025f35ac"
        | "a15816c46f7687049895025d67f816465df8eabd66db53e58072516adea31c3a" => (ALL, SCANS, ALL),
        FAILED_FIRST if replace => (ALL, SCANS, ALL),
        FAILED_LAST if replace => (NONE, &["o2", "o5"][..], ALL),
        FAILED_FIRST | FAILED_LAST => (NONE, BOTH, ALL),
        // Different rounds, unsuccessful scan, missing wall time.
        "cb6fafb9e27720dd13c77d1a0c7c397f33b5ac9548abe06511ff81a4ad519e1f"
        | "f44a4298f64978a60f3edfb765fb844bb3ae2a717abe5ead920308be234436f9"
        | "0d457bf50758e7486212f6e0286d72fd7eabde166315ea95a0dc52dbdd4dca0a" => (NONE, SCANS, ALL),
        "5153d26a725abea4c302a0888a696b409dd45bd3417ee573e99c2d3442aff130" => {
            (NONE, &["o1"][..], ALL)
        }
        "9a3915e9c002a9365b5602507610756a1f7260e17b4ceab1ac765a09c273bb42" => (TOTALS, SCANS, ALL),
        "5efc5261cebb6a154304e2f7fec869cac1f56902745aa43b9a70bfcfe3ba9f80" => (ALL, SCANS, TOTALS),
        "efde02af2448ea055bbb91016974293b70138af69b641f0b83d852aa21f72522"
        | "b14e41a48f34bcb1d20400b31e0f8f5b1f5ef226398aea5ec7074ebd83d242f9" => {
            ([HOLDS, HOLDS, FAILS, HOLDS, BLOCKED, BLOCKED], SCANS, ALL)
        }
        "29ab09456d473e0ba04ad8f909f76b588109957f91e81b0ffe1341fd511d3ef8" => {
            ([HOLDS, HOLDS, HOLDS, FAILS, BLOCKED, BLOCKED], SCANS, ALL)
        }
        "f7d14a88867329d52445dcac521e36156d57bd311281c993aa2edc87841f0306" => {
            ([HOLDS, HOLDS, HOLDS, HOLDS, HOLDS, BLOCKED], SCANS, ALL)
        }
        "c4a22310bda84d281adc72c76602c979ccf77a1e275ae3a1582a00338c7a835c" => {
            ([HOLDS, HOLDS, HOLDS, HOLDS, HOLDS, FAILS], SCANS, ALL)
        }
        _ => panic!("unrecognized scripted input"),
    };

    let mut checks = workload("tree", tree, ids, [260_000, -150_000, -20_000, 110_000]);
    let others = &["o3", "o4"];
    checks.extend(workload(
        "wide",
        wide,
        others,
        [-40_000, 10_000, -5_000, -30_000],
    ));
    checks.push(json!({
        "name":"tuning_justified", "state":BLOCKED, "observations":([ids, others].concat())
    }));
    let mut bytes = serde_json::to_vec(&json!({"version":1, "checks":checks})).unwrap();
    bytes.push(b'\n');
    bytes
}

fn workload(prefix: &str, states: [&str; 6], ids: &[&str], amounts: [i64; 4]) -> Vec<Value> {
    let names = [
        "pair_complete",
        "totals_equal",
        "safeguards_kept",
        "user_space_only",
        "times_paired",
        "frames_distinguishable",
    ];
    let mut checks: Vec<_> = names.into_iter().zip(states).map(|(name, state)| {
        json!({"name":format!("{prefix}_{name}"), "state":state, "observations":ids})
    }).collect();

    if states[4] == HOLDS {
        let quantities = [
            "user_cpu_difference",
            "system_cpu_difference",
            "wall_difference",
            "unattributed_cpu",
        ];
        checks[4]["quantities"] = quantities
            .into_iter()
            .zip(amounts)
            .map(|(name, value)| json!({"name": name, "value":value, "unit":"us"}))
            .collect();
    }

    checks
}
