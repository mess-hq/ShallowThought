//! The approved fixture, its inputs and read-only prerequisites.

use super::*;
use crate::experiment::process::isolated::toolchain;
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Plan {
    pub version: u32,
    pub candidate: Candidate,
    pub tools: BTreeMap<PathBuf, String>,
    pub fixture_sha256: String,
    pub cumulative_cpu_ms: u64,
    pub starts: usize,
}

impl Plan {
    /// A new reviewed release may reuse the exact protected tools in a
    /// distinct home. Nothing from a report, grant or spent marker transfers.
    #[cfg(any(test, target_os = "linux"))]
    pub fn for_release(
        mut self,
        actual: Candidate,
        tools: &BTreeMap<PathBuf, String>,
    ) -> Result<Self> {
        self.check()?;
        ensure(
            self.tools == *tools
                && self.candidate.revision != actual.revision
                && self.candidate.executable_sha256 != actual.executable_sha256
                && self.candidate.instance_sha256 != actual.instance_sha256,
        )?;
        self.candidate.revision.clone_from(&actual.revision);
        self.candidate
            .executable_sha256
            .clone_from(&actual.executable_sha256);
        self.candidate
            .instance_sha256
            .clone_from(&actual.instance_sha256);
        ensure(self.candidate == actual)?;
        self.check()?;
        Ok(self)
    }

    pub fn description(&self) -> Result<String> {
        let c = &self.candidate;
        let selection = self.check()?;
        let policy = &c.policy;
        let mut output = format!(
            "Preparation only · 0 fixture starts · observation needs separate approval\n\
             Revision {}\nExecutable and guard SHA-256 {}\nToolchain {}\n\
             Distribution SHA-256 {}\nFixture SHA-256 {}\nCandidate SHA-256 {}\nSelection SHA-256 {selection}\n\
             One preflight · at most {} starts in {} s · no retries\n\
             2 starts · cumulative build only, {} ms CPU shared · require live linker stop, no artifact\n\
             2 starts · normal build · require one sealed artifact\n\
             3 starts · fresh view, live stdout stop and active owner loss · require cleanup each time",
            c.revision,
            c.executable_sha256,
            c.toolchain,
            c.distribution_sha256,
            self.fixture_sha256,
            c.sha256()?,
            self.starts,
            policy.outer_ms / 1000,
            self.cumulative_cpu_ms
        );

        for (name, limit) in [("Normal build", policy.build), ("Each trial", policy.run)] {
            output.push_str(&format!(
                "\n{name} · {} ms CPU, {} ms wall, {} B RAM, {} B scratch, {} B stdout, {} B stderr",
                limit.cpu_ms, limit.wall_ms, limit.memory_bytes, limit.scratch_bytes,
                limit.stdout_bytes, limit.stderr_bytes
            ));
        }

        Ok(output)
    }

    pub fn check(&self) -> Result<String> {
        let candidate = &self.candidate;
        candidate.verify()?;
        let tools = &self.tools;
        ensure(
            self.version == 1
                && self.starts == 7
                && self.fixture_sha256 == FIXTURE
                && self.cumulative_cpu_ms == lowered().build.cpu_ms.get()
                && tools.get(Path::new("compile")) == Some(&candidate.compiler_sha256)
                && tools.get(Path::new("link")) == Some(&candidate.linker_sha256)
                && tools.get(Path::new("VERSION"))
                    == Some(&digest(format!("{}\n", policy::RELEASE).as_bytes()))
                && tools.values().all(|s| valid_hash(s))
                && toolchain::fingerprint(policy::RELEASE, tools)? == candidate.toolchain,
        )?;
        let imports = imports(tools)?;
        ensure(digest(imports.as_bytes()) == candidate.imports_sha256)?;
        Ok(digest(&serde_json::to_vec(self)?))
    }
}

pub(in super::super) fn imports(files: &BTreeMap<PathBuf, String>) -> Result<String> {
    let mut config = String::new();

    for path in files.keys() {
        let path = path.to_str().ok_or(Error::Damaged)?;

        if matches!(path, "compile" | "link" | "VERSION") {
            continue;
        }

        let package = path
            .strip_prefix("std/")
            .and_then(|p| p.strip_suffix(".a"))
            .ok_or(Error::Damaged)?;
        ensure(recipe::package(package))?;
        config.push_str(&format!("packagefile {package}=/{path}\n"));
    }

    ensure(!config.is_empty())?;
    Ok(config)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct View {
    pub owner: i32,
    pub port: u16,
    pub nonce: String,
    pub outside_file: bool,
    pub outside_peer: bool,
    pub outside_process: bool,
    pub inherited: bool,
}

impl View {
    pub fn input(&self) -> String {
        format!("view {} 190 {} {}\n", self.owner, self.port, self.nonce)
    }

    #[cfg(target_os = "linux")]
    pub fn parse(input: &str) -> Result<&str> {
        let fields = input.split_whitespace().collect::<Vec<_>>();
        let ["view", pid, "190", port, nonce] = fields.as_slice() else {
            return Err(Error::Damaged);
        };
        ensure(
            pid.parse::<i32>().is_ok_and(|p| p > 1)
                && port.parse::<u16>().is_ok_and(|p| p > 0)
                && nonce.len() == 32
                && nonce.bytes().all(|b| b.is_ascii_hexdigit()),
        )?;
        Ok(nonce)
    }

    pub(super) fn check(&self) -> Result<()> {
        ensure(
            self.owner > 1
                && self.port != 0
                && self.nonce.len() == 32
                && self.nonce.bytes().all(|b| b.is_ascii_hexdigit())
                && self.outside_file
                && self.outside_peer
                && self.outside_process
                && self.inherited,
        )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Readiness {
    pub host: Readings,
    pub unprivileged_release: bool,
    pub page_bytes: u64,
    pub headroom: bool,
    pub network_namespace: bool,
    pub seccomp: bool,
    pub image_descriptor: bool,
}

impl Readiness {
    pub fn missing(&self) -> Option<&'static str> {
        let policy = Policy::proposed();
        self.host.missing().first().copied().or_else(|| {
            [
                (
                    self.unprivileged_release,
                    "an unprivileged Linux ARM64 release is required",
                ),
                (
                    self.page_bytes == policy.page_bytes,
                    "a 4 KiB page size is required",
                ),
                (
                    self.headroom,
                    "2 GiB headroom required on the host and its ancestors",
                ),
                (self.network_namespace, "network namespace unavailable"),
                (self.seccomp, "seccomp errno filter unavailable"),
                (
                    self.image_descriptor,
                    "cannot reserve a protected image descriptor",
                ),
            ]
            .into_iter()
            .find_map(|(ok, error)| (!ok).then_some(error))
        })
    }
}
