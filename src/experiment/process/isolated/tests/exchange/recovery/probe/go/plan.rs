//! The independently selected bytes. Preparation can emit Candidate only.
//! The reviewer supplies a separate selection and retains its digest.

use std::collections::BTreeMap;

use super::*;
use crate::experiment::process::isolated::tests::at_least_one;

pub(super) const PAGE: u64 = 4096;
pub(super) const RELEASE: &str = "go1.27.4-linux-arm64";
pub(super) const LIST: [&str; 7] = [
    "list",
    "-p=1",
    "-export",
    "-trimpath",
    "-f",
    "{{if .Export}}{{.ImportPath}}={{.Export}}{{end}}",
    "std",
];
pub(super) const ENV: [(&str, &str); 10] = [
    ("GOOS", "linux"),
    ("GOARCH", "arm64"),
    ("CGO_ENABLED", "0"),
    ("GOENV", "off"),
    ("GOFLAGS", ""),
    ("GOPROXY", "off"),
    ("GOTOOLCHAIN", "local"),
    ("GOMAXPROCS", "1"),
    ("GOTELEMETRY", "off"),
    ("TMPDIR", "."),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    pub runner: String,
    pub fixture_sha256: String,
    // The spent trial predates explicit inputs in the policy. Its frozen
    // manifest, policy digest and serialized report must remain unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<[String; 2]>,
    pub recipe: String,
    pub environment: Vec<(String, String)>,
    pub preparation: Vec<String>,
    pub preparation_environment: BTreeMap<String, String>,
    pub build: Limits,
    pub run: Limits,
    pub outer_us: u64,
    pub headroom: u64,
    pub tasks: u64,
    pub cpu_max: String,
    pub tick_us: u64,
    pub inodes: u64,
    pub page_bytes: u64,
    pub swap: u64,
}

impl Policy {
    pub fn fixed() -> Self {
        let limits = |wall, cpu, memory, scratch, stream| Limits {
            wall_ms: at_least_one(wall),
            cpu_ms: at_least_one(cpu),
            memory_bytes: at_least_one(memory),
            scratch_bytes: at_least_one(scratch),
            processes: at_least_one(1),
            stdout_bytes: at_least_one(stream),
            stderr_bytes: at_least_one(stream),
        };

        Self {
            runner: "tho-linux-arm64-trial-1".into(),
            fixture_sha256: SOURCE_SHA.into(),
            inputs: None,
            recipe: toolchain::recipe(),
            environment: ENV.map(|(k, v)| (k.into(), v.into())).into(),
            preparation: LIST.map(str::to_owned).into(),
            preparation_environment: setup_environment("<preparation>"),
            build: limits(60_000, 30_000, 1 << 30, 32 << 20, 4096),
            run: limits(30_000, 500, 64 << 20, PAGE, 256),
            outer_us: 180_000_000,
            headroom: 2 << 30,
            tasks: 32,
            cpu_max: "100000 100000".into(),
            tick_us: 5_000,
            inodes: 32,
            page_bytes: PAGE,
            swap: 0,
        }
    }

    pub fn fixture(&self) -> Fixture {
        if self.inputs.is_some() {
            Fixture::Output
        } else {
            Fixture::Trial
        }
    }

    pub fn limits(&self, index: usize) -> Limits {
        if index == 0 { self.build } else { self.run }
    }

    pub fn applied(&self, index: usize) -> Applied {
        let limits = self.limits(index);
        Applied {
            memory_max: limits.memory_bytes.get(),
            swap_max: self.swap,
            pids_max: self.tasks,
            cpu_max: self.cpu_max.clone(),
            tmpfs_bytes: limits.scratch_bytes.get(),
            tmpfs_inodes: self.inodes,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Candidate {
    pub build: Build,
    pub kernel: String,
    pub arch: String,
    pub instance_sha256: String,
    pub distribution_sha256: String,
    pub toolchain: String,
    pub importcfg: Product,
    pub files: BTreeMap<PathBuf, String>,
    pub policy: Policy,
}

impl Candidate {
    pub fn valid(&self) -> bool {
        self.files
            .iter()
            .all(|(path, hash)| valid_hash(hash) && valid_file(path))
            && self.arch == "aarch64"
            && (1..=128).contains(&self.kernel.len())
            && self
                .kernel
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
            && self.build.rustc == "rustc 1.100.1"
            && self.build.revision.len() == 40
            && self.build.revision.bytes().all(|b| b.is_ascii_hexdigit())
            && valid_hash(&self.build.executable_sha256)
            && valid_hash(&self.distribution_sha256)
            && valid_hash(&self.instance_sha256)
            && toolchain::fingerprint(RELEASE, &self.files).is_ok_and(|id| id == self.toolchain)
            && self.files.get(Path::new("VERSION"))
                == Some(&digest(format!("{RELEASE}\n").as_bytes()))
            && [
                "compile",
                "link",
                "std/encoding/json.a",
                "std/io.a",
                "std/os.a",
                "std/fmt.a",
                "std/runtime.a",
            ]
            .iter()
            .all(|name| self.files.contains_key(Path::new(name)))
            && self.policy == self.policy.fixture().policy()
            && self.policy.fixture().reviewed()
            && valid_hash(&self.importcfg.sha256)
            && (1..self.policy.build.scratch_bytes.get()).contains(&self.importcfg.bytes)
            && self.inputs().1 < self.policy.build.scratch_bytes.get()
    }

    /// The source and import map are separate, densely written files.
    /// Count their pages separately, including the last partial pages.
    pub fn inputs(&self) -> (u64, u64) {
        let source = self.policy.fixture().program().1.len() as u64;
        let imports = self.importcfg.bytes;
        (
            source + imports,
            (source.div_ceil(PAGE) + imports.div_ceil(PAGE)) * PAGE,
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    pub observation: String,
    pub revision: String,
    pub executable_sha256: String,
    pub candidate_sha256: String,
    pub policy_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    pub mode: Mode,
    pub candidate: Candidate,
    pub selection: Selection,
    pub approved_sha256: String,
    pub preflight: Readings,
    pub deadline_ms: u64,
}

impl Plan {
    pub fn validate(&self) -> Result<()> {
        let c = &self.candidate;
        let s = &self.selection;
        let simulated = c.kernel == "simulated";

        ensure(
            c.valid()
                && valid_hash(&s.observation)
                && s.revision == c.build.revision
                && s.executable_sha256 == c.build.executable_sha256
                && s.candidate_sha256 == hash(c)?
                && s.policy_sha256 == hash(&c.policy)?
                && self.approved_sha256 == hash(s)?
                && self.preflight.missing().is_empty()
                && self.deadline_ms > 0
                && matches!(
                    (self.mode, simulated),
                    (Mode::Simulated, true) | (Mode::ReviewedFixture, false)
                ),
        )
    }

    pub fn fixture(&self) -> Fixture {
        self.candidate.policy.fixture()
    }

    pub fn pins(&self) -> controls::Pins {
        let policy = &self.candidate.policy;
        controls::Pins {
            mode: self.mode,
            runner: policy.runner.clone(),
            toolchain: self.candidate.toolchain.clone(),
            policy: format!(
                "{}+sha256.{}",
                self.fixture().policy_name(),
                self.selection.policy_sha256
            ),
            build: policy.build,
            run: policy.run,
        }
    }

    pub fn manifest(&self) -> Result<String> {
        self.validate()?;
        let pins = self.pins();
        let fixture = self.fixture();
        let program = fixture.program();
        let assignment = freeze(&fixture.controls(), pins.clone(), program, &hash(self)?)?;
        Ok(assignment.frozen(&pins, program.1)?)
    }
}

pub(super) fn setup_environment(setup: &str) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = ENV.map(|(k, v)| (k.into(), v.into())).into();
    env.insert("GOROOT".into(), format!("{setup}/go"));
    env.insert("GOCACHE".into(), format!("{setup}/cache"));
    env.insert("GOPATH".into(), format!("{setup}/path"));
    env.insert("HOME".into(), setup.into());
    env.insert("TMPDIR".into(), setup.into());
    env
}

fn valid_file(path: &Path) -> bool {
    let Some(name) = path.to_str() else {
        return false;
    };

    matches!(name, "compile" | "link" | "VERSION")
        || name
            .strip_prefix("std/")
            .and_then(|s| s.strip_suffix(".a"))
            .is_some_and(package)
}

pub(super) fn package(path: &str) -> bool {
    path.split('/').all(|part| {
        !part.is_empty()
            && !matches!(part, "." | "..")
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    })
}
