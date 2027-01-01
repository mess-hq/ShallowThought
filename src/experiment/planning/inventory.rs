//! Project files enter planning through discovery or explicit selection.
//! A model can name an ID, never a path or a new byte range.

mod root;
mod walk;

pub(super) use root::Root;

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Error, digest, invalid};

const MAX_DEPTH: usize = 6;
const MAX_VISITS: usize = 1200;
const MAX_FILES: usize = 48;
const MAX_FILE: usize = 64 * 1024;
const MAX_READ: usize = 2 * 1024 * 1024;
const MAX_TOTAL: usize = 96 * 1024;
const MAX_PATH: usize = 240;
pub(super) const MAX_LINES: usize = 160;
pub(super) const MAX_EXCERPT: usize = 6 * 1024;
pub(super) const MAX_SELECTED: usize = 8;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Source {
    pub id: String,
    pub path: String,
    pub first: usize,
    pub last: usize,
}

impl Source {
    // What a saved label must satisfy to be read back and cited.
    fn consistent(&self, index: usize) -> bool {
        self.id == identifier(index)
            && self.first == 1
            && self.last >= 1
            && self
                .path
                .split('/')
                .all(|part| !matches!(part, "" | "." | ".."))
    }

    // What may be disclosed today. Checked when a request is admitted.
    fn admissible(&self) -> bool {
        self.last <= MAX_LINES && admissible_path(&self.path)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Excerpt {
    pub source: Source,
    pub text: String,
}

impl Excerpt {
    /// Re-disclosure checks only the frozen selection, without walking
    /// the original directory or asking the provider to select again.
    pub fn admissible(&self) -> bool {
        self.source.admissible() && self.text.len() <= MAX_EXCERPT && plain(&self.text)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Eligible {
    pub source: Source,
    pub bytes: usize,
    pub sha256: String,
}

impl Eligible {
    pub fn matches(&self, excerpt: &Excerpt) -> bool {
        self.source == excerpt.source
            && self.bytes == excerpt.text.len()
            && self.source.last == excerpt.text.lines().count()
            && self.sha256 == digest(excerpt.text.as_bytes())
    }
}

/// The private manifest survives selection. The first call sees only the
/// source labels. Neither call receives a hash of unselected content.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inventory {
    pub inspected: bool,
    pub entries: Vec<Eligible>,
    pub skipped: usize,
    pub shortened: usize,
    pub limit_reached: bool,
}

impl Inventory {
    /// The structure a reader relies on. It holds no limit or filter, so a
    /// later change of policy leaves every saved manifest readable.
    pub fn consistent(&self) -> bool {
        self.shortened <= self.entries.len()
            && (self.inspected
                || (self.entries.is_empty() && self.skipped == 0 && !self.limit_reached))
            && self.entries.iter().enumerate().all(|(i, e)| {
                e.source.consistent(i)
                    && e.bytes >= 1
                    && super::sha256(&e.sha256)
                    && !self.entries[..i]
                        .iter()
                        .any(|p| p.source.path == e.source.path)
            })
    }

    /// Today's limits and name filters, for a request being admitted.
    pub fn admissible(&self) -> bool {
        self.entries.len() <= MAX_FILES
            && self.skipped <= MAX_VISITS
            && self
                .entries
                .iter()
                .all(|e| e.source.admissible() && e.bytes <= MAX_EXCERPT)
            && self.entries.iter().map(|e| e.bytes).sum::<usize>() <= MAX_TOTAL
    }

    /// Admission compares the manifest with the text actually supplied.
    pub fn check(&self, excerpts: &[Excerpt]) -> bool {
        self.consistent()
            && self.admissible()
            && excerpts.len() == self.entries.len()
            && self
                .entries
                .iter()
                .zip(excerpts)
                .all(|(e, x)| e.matches(x) && plain(&x.text))
    }

    pub fn get(&self, id: &str) -> Option<&Eligible> {
        self.entries.iter().find(|e| e.source.id == id)
    }
}

#[derive(Default)]
pub(super) struct Frozen {
    pub inventory: Inventory,
    pub excerpts: Vec<Excerpt>,
    bytes: usize,
}

impl Frozen {
    pub fn read(
        directory: &Path,
        expected: Option<&str>,
        private: &[&Path],
    ) -> Result<Self, Error> {
        let mut frozen = Self::default();
        frozen.inventory.inspected = true;
        walk::scan(directory, expected, private, &mut frozen).map_err(|_| {
            invalid(
                "cannot inspect the original directory safely. Restore it or use the brief alone",
            )
        })?;
        Ok(frozen)
    }

    fn add(&mut self, path: String, raw: &[u8]) -> bool {
        let Ok(text) = std::str::from_utf8(raw) else {
            return false;
        };

        if !plain(text) {
            return false;
        }

        // End at a whole line so every cited line has unambiguous bytes.
        let mut end = 0;

        for line in text.split_inclusive('\n').take(MAX_LINES) {
            if end + line.len() > MAX_EXCERPT {
                break;
            }

            end += line.len();
        }

        if end == 0 || end + self.bytes > MAX_TOTAL {
            self.inventory.limit_reached = true;
            return false;
        }

        self.inventory.shortened += usize::from(end != raw.len());
        self.push(path, &text[..end]);
        true
    }

    /// Assign labels only after the caller has selected the entire range.
    pub(super) fn push(&mut self, path: String, text: &str) {
        let source = Source {
            id: identifier(self.excerpts.len()),
            path,
            first: 1,
            last: text.lines().count(),
        };
        self.inventory.entries.push(Eligible {
            source: source.clone(),
            bytes: text.len(),
            sha256: digest(text.as_bytes()),
        });
        self.excerpts.push(Excerpt {
            source,
            text: text.to_owned(),
        });
        self.bytes += text.len();
    }
}

fn identifier(index: usize) -> String {
    format!("s{:03}", index + 1)
}

pub(super) fn plain(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
        && !text
            .lines()
            .any(|line| line.contains("-----BEGIN ") && line.contains("PRIVATE KEY"))
}

// A user can open a session inside a directory that a walk from the
// project root would have skipped. Check those ancestors as well.
fn sensitive_directory(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return true;
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        ".ssh"
            | ".aws"
            | ".config"
            | ".gnupg"
            | ".kube"
            | ".docker"
            | ".git"
            | ".tho"
            | ".azure"
            | ".vault"
            | ".secrets"
            | ".password-store"
            | "node_modules"
            | "__pycache__"
    )
}

pub(super) fn admissible_path(path: &str) -> bool {
    path.len() <= MAX_PATH
        && path.split('/').count() <= MAX_DEPTH + 1
        && path.split('/').all(allowed_name)
        && text_file(path)
}

fn allowed_name(name: &str) -> bool {
    if name.is_empty()
        || name.starts_with('.')
        || name.contains(['\\', '/'])
        || !name.chars().all(crate::experiment::escape::printable)
    {
        return false;
    }

    let lower = name.to_ascii_lowercase();
    !matches!(
        lower.as_str(),
        "target"
            | "build"
            | "dist"
            | "out"
            | "generated"
            | "coverage"
            | "vendor"
            | "node_modules"
            | "venv"
            | "__pycache__"
            | "cache"
            | "tmp"
            | "private"
            | "ssh"
            | "aws"
            | "gcloud"
            | "kube"
            | "gnupg"
            | "auth"
            | "auth.json"
            | "environment.toml"
            | "operator.toml"
            | "config.json"
            | "keystore"
            | "keychain"
            | "keys"
            | "netrc"
            | "env"
            | "logs"
            | "id_rsa"
            | "id_ed25519"
    ) && ![
        "credential",
        "secret",
        "password",
        "passwd",
        "token",
        "private_key",
        "private-key",
        "api_key",
        "apikey",
        "service-account",
        "service_account",
        ".key.",
        "auth.",
        "keyfile",
        "id_rsa.",
        "id_ed25519.",
        ".generated.",
        ".min.",
        ".lock",
        ".env",
        ".pb.",
    ]
    .iter()
    .any(|s| lower.contains(s))
}

fn text_file(path: &str) -> bool {
    let path = Path::new(path);
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    matches!(
        name.to_ascii_lowercase().as_str(),
        "readme" | "makefile" | "dockerfile"
    ) || path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "md" | "rst"
                    | "txt"
                    | "adoc"
                    | "csv"
                    | "tsv"
                    | "json"
                    | "toml"
                    | "yaml"
                    | "yml"
                    | "rs"
                    | "go"
                    | "py"
                    | "js"
                    | "ts"
                    | "tsx"
                    | "jsx"
                    | "c"
                    | "h"
                    | "cc"
                    | "cpp"
                    | "hpp"
                    | "java"
                    | "kt"
                    | "rb"
                    | "swift"
                    | "cs"
                    | "sh"
                    | "sql"
                    | "scala"
                    | "php"
                    | "zig"
                    | "lua"
            )
        })
}

#[cfg(test)]
mod tests;
