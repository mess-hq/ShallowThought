//! The historical baseline is gdu. No archived row tests a poll forecast.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Error::Invalid, Result, digest};

const SOURCES: &str = "1f8ff7421cdf8634b6a59f0671b5c6029557f9a0f33bc2d039bf2d44fc422b89";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Archive {
    pub sources: String,
    pub license: String,
    pub metadata: String,
    pub trials: String,
}

impl Archive {
    pub fn request(&self) -> Result<Value> {
        if digest(self.sources.as_bytes()) != SOURCES {
            return Err(Invalid("archive source manifest"));
        }

        let source: Value = serde_json::from_str(&self.sources)?;

        check_file(&source["source_files"][0], &self.trials)?;
        check_file(&source["source_files"][1], &self.metadata)?;

        let meta: Value = serde_json::from_str(&self.metadata)?;
        check_run(&meta, &source)?;
        let mut request: Value = serde_json::from_str(include_str!("question.json"))?;
        request["allowed_tests"]["sweep_source_candidate"] = source["sweep_snapshot"].clone();
        let prior = &mut request["prior_evidence"];
        prior["measured_sweep"] = meta["builds"]["sweep"]["commit"].clone();
        prior["other_tool"] = json!(format!(
            "gdu {}",
            meta["builds"]["gdu"]["version"]
                .as_str()
                .ok_or(Invalid("gdu version"))?
        ));
        prior["host"] = json!("Linux arm64, 4 vCPUs, ext4, warm cache");

        let mut facts = Vec::new();

        for name in ["tree", "wide"] {
            let fixture = &meta["fixtures"][name];
            let total = fixture["unique_bytes"]
                .as_u64()
                .ok_or(Invalid("fixture total"))?;
            let rounds = pairs(&self.trials, name, total)?;
            facts.push(observation(name, fixture, &rounds));
        }

        prior["observations"] = Value::Array(facts);
        Ok(request)
    }
}

#[derive(Debug)]
pub(super) struct Trial {
    pub line: usize,
    pub user: i64,
    pub system: i64,
    pub wall: i64,
}

impl Trial {
    pub fn cpu(&self) -> i64 {
        self.user + self.system
    }
}

#[derive(Debug)]
pub(super) struct Pair {
    pub sweep: Trial,
    pub gdu: Trial,
}

impl Pair {
    pub fn gap(&self) -> i64 {
        self.sweep.cpu() - self.gdu.cpu()
    }
}

fn check_file(file: &Value, raw: &str) -> Result<()> {
    if file["size_bytes"] != raw.len() || file["sha256"] != digest(raw.as_bytes()) {
        return Err(Invalid("archive file identity"));
    }

    Ok(())
}

fn check_run(meta: &Value, source: &Value) -> Result<()> {
    let host = &meta["host"];
    let builds = &meta["builds"];
    let commands = &meta["commands"]["summary"];
    let comparisons = meta["comparisons"]
        .as_array()
        .ok_or(Invalid("comparison statuses"))?;

    if meta["smoke"] != false
        || meta["runs"] != 10
        || !host["kernel"]
            .as_str()
            .is_some_and(|k| k.starts_with("Linux "))
        || host["machine"] != "aarch64"
        || host["logical_cpus"] != 4
        || host["filesystem"] != "ext4"
        || builds["sweep"]["commit"] != source["measured_sweep_commit"]
        || builds["sweep"]["build_inputs_modified"] != false
        || builds["gdu"]["version"] != "v6.0.0"
        || commands["sweep"]
            != json!([
                "$SWEEP",
                "scan",
                "$WORK/FIXTURE",
                "--json",
                "--no-progress",
                "--depth",
                "0"
            ])
        || commands["gdu"]
            != json!([
                "$GDU",
                "--config-file",
                "/dev/null",
                "--no-cross",
                "--no-progress",
                "--non-interactive",
                "--no-color",
                "--no-prefix",
                "--summarize",
                "$WORK/FIXTURE"
            ])
    {
        return Err(Invalid("archive host, build or command"));
    }

    for name in ["tree", "wide"] {
        let mut matching = comparisons
            .iter()
            .filter(|c| c["fixture"] == name && c["mode"] == "summary");

        if !matching
            .next()
            .is_some_and(|c| c["status"] == "valid" && c["reason"] == "")
            || matching.next().is_some()
        {
            return Err(Invalid("archive comparison"));
        }
    }

    Ok(())
}

pub(super) fn pairs(tsv: &str, name: &str, total: u64) -> Result<Vec<Pair>> {
    let rows: Vec<_> = tsv
        .lines()
        .skip(1)
        .enumerate()
        .map(|(i, line)| (i + 2, line.split('\t').collect::<Vec<_>>()))
        .filter(|(_, row)| row.get(..3) == Some(&[name, "summary", "trial"]))
        .collect();

    if rows.len() != 20 {
        return Err(Invalid("archive trial count"));
    }

    let mut rounds = Vec::new();

    for (index, rows) in rows.as_chunks::<2>().0.iter().enumerate() {
        let sweep = index % 2;
        let round = index + 1;
        rounds.push(Pair {
            sweep: trial(&rows[sweep], round, sweep + 1, "sweep", total)?,
            gdu: trial(&rows[1 - sweep], round, 2 - sweep, "gdu", total)?,
        });
    }

    Ok(rounds)
}

fn trial(
    (line, row): &(usize, Vec<&str>),
    round: usize,
    position: usize,
    tool: &str,
    total: u64,
) -> Result<Trial> {
    if row.len() != 14
        || row[3] != round.to_string()
        || row[4] != position.to_string()
        || row[5] != tool
        || row[6] != "ok"
        || row[12] != total.to_string()
        || !row[13].is_empty()
    {
        return Err(Invalid("archive pairing, status or total"));
    }

    Ok(Trial {
        line: *line,
        wall: micros(row[7])?,
        user: micros(row[8])?,
        system: micros(row[9])?,
    })
}

fn micros(seconds: &str) -> Result<i64> {
    let (whole, fraction) = seconds.split_once('.').ok_or(Invalid("archive time"))?;

    if fraction.len() != 4 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Invalid("archive time resolution"));
    }

    let digits = |s: &str| {
        s.parse::<u32>()
            .map(i64::from)
            .map_err(|_| Invalid("archive time"))
    };

    Ok(digits(whole)? * 1_000_000 + digits(fraction)? * 100)
}

fn observation(name: &str, fixture: &Value, pairs: &[Pair]) -> Value {
    // All ten pairs are multiples of 100 us, so both middle values average exactly.
    let median = |get: fn(&Pair) -> i64| {
        let mut values: Vec<_> = pairs.iter().map(get).collect();
        values.sort_unstable();
        (values[4] + values[5]) / 2
    };

    json!({
        "fixture": name,
        "dirs": fixture["dirs"],
        "files": fixture["files"],
        "positive_cpu_gaps": pairs.iter().filter(|p| p.gap() > 0).count(),
        "negative_cpu_gaps": pairs.iter().filter(|p| p.gap() < 0).count(),
        "median_sweep_cpu_us": median(|p| p.sweep.cpu()),
        "median_gdu_cpu_us": median(|p| p.gdu.cpu()),
        "median_sweep_wall_us": median(|p| p.sweep.wall),
        "median_gdu_wall_us": median(|p| p.gdu.wall),
        "median_gap_cpu_us": median(Pair::gap),
    })
}
