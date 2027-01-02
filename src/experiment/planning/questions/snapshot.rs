//! Local evidence. Only the planning projection enters provider contracts.

use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::super::{
    Error, Settings, digest, hash, invalid,
    inventory::{self, Frozen, Inventory, Root},
};
use crate::experiment::{escape::printable, service};

const MAX_FILES: usize = 8;
const MAX_TOTAL: usize = 16 * 1024;
const MAX_DESCRIPTION: usize = 256;
// Reserve the other half for framing and headroom in the 1 MiB journal,
// which additionally retains two requests, selected text and bounded replies.
pub(in crate::experiment::planning) const MAX_SUBMISSION: usize = service::MAX_FRAME / 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Planning,
    Experiment,
    Evaluation,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    pub path: String,
    pub purpose: Purpose,
    pub description: Option<String>,
}

impl Attachment {
    fn validate(&self) -> Result<(), Error> {
        // A single portable spelling, including on case-insensitive volumes.
        let path = &self.path;

        if !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
            || path.split('/').any(|part| part.ends_with('.'))
            || !inventory::admissible_path(path)
        {
            return Err(invalid("invalid or protected attachment path"));
        }

        if self.description.as_ref().is_some_and(|d| {
            d.len() > MAX_DESCRIPTION || d.trim().is_empty() || !d.chars().all(printable)
        }) {
            return Err(invalid(
                "use a printable attachment description of 1–256 bytes",
            ));
        }

        Ok(())
    }
}

/// These are consequences of purpose and the assigned profiles. A question
/// cannot specify independent permissions or name an additional recipient.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Recipients {
    Planning {
        selector: String,
        planner_if_selected: String,
        reviewer_if_selected_and_proposed: String,
    },
    RetainedOnly,
    LocalEvaluationOnly,
}

impl Recipients {
    fn derive(purpose: Purpose, settings: &Settings) -> Result<Self, Error> {
        Ok(match purpose {
            Purpose::Planning => Self::Planning {
                selector: settings.profile.clone(),
                planner_if_selected: settings.profile.clone(),
                reviewer_if_selected_and_proposed: settings
                    .reviewer
                    .as_ref()
                    .ok_or_else(super::super::settings::unbound)?
                    .profile
                    .clone(),
            },
            Purpose::Experiment => Self::RetainedOnly,
            Purpose::Evaluation => Self::LocalEvaluationOnly,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub file: Attachment,
    pub bytes: usize,
    pub sha256: String,
    pub recipients: Recipients,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    manifest: Vec<Entry>,
    manifest_sha256: String,
    contents: Vec<String>,
}

impl fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Snapshot").finish_non_exhaustive()
    }
}

impl Snapshot {
    pub fn manifest(&self) -> &[Entry] {
        &self.manifest
    }

    pub fn manifest_sha256(&self) -> &str {
        &self.manifest_sha256
    }

    /// Complete original bytes for trusted local inspection, including files
    /// omitted by the selector. Never use this accessor to construct a prompt.
    pub fn text(&self, path: &str) -> Option<&str> {
        let i = self.manifest.iter().position(|e| e.file.path == path)?;
        self.contents.get(i).map(String::as_str)
    }

    pub(super) fn capture(
        root: &Root,
        document: Option<&str>,
        mut files: Vec<Attachment>,
        settings: &Settings,
    ) -> Result<Self, Error> {
        validate(files.iter())?;
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let mut manifest = Vec::new();
        let mut contents = Vec::new();
        let mut remaining = MAX_TOTAL;

        for file in files {
            let (id, bytes) = root
                .read(Path::new(&file.path), remaining.min(inventory::MAX_EXCERPT))
                .map_err(|_| {
                    invalid("cannot read a complete regular attachment within size limits")
                })?;

            if Some(id.as_str()) == document {
                return Err(invalid("cannot attach the question document"));
            }

            remaining -= bytes.len();
            let text =
                String::from_utf8(bytes).map_err(|_| invalid("attachments require UTF-8 text"))?;
            check_text(&text, file.purpose)?;
            manifest.push(Entry {
                bytes: text.len(),
                sha256: digest(text.as_bytes()),
                recipients: Recipients::derive(file.purpose, settings)?,
                file,
            });
            contents.push(text);
        }

        Ok(Self {
            manifest_sha256: hash(&manifest)?,
            manifest,
            contents,
        })
    }

    /// Structural replay is independent of the current reader's filesystem,
    /// sensitive-name policy and byte limits.
    pub(in crate::experiment::planning) fn consistent(
        &self,
        settings: &Settings,
        inventory: &Inventory,
    ) -> bool {
        !self.manifest.is_empty()
            && self.manifest.len() == self.contents.len()
            && hash(&self.manifest).is_ok_and(|h| h == self.manifest_sha256)
            && self
                .manifest
                .windows(2)
                .all(|pair| pair[0].file.path < pair[1].file.path)
            && self.manifest.iter().zip(&self.contents).all(|(e, text)| {
                e.bytes == text.len()
                    && e.sha256 == digest(text.as_bytes())
                    && Recipients::derive(e.file.purpose, settings).is_ok_and(|r| r == e.recipients)
            })
            && self.project().inventory == *inventory
    }

    pub(in crate::experiment::planning) fn admissible(&self) -> bool {
        validate(self.manifest.iter().map(|e| &e.file)).is_ok()
            && self.contents.iter().map(String::len).sum::<usize>() <= MAX_TOTAL
            && self
                .manifest
                .iter()
                .zip(&self.contents)
                .all(|(e, text)| check_text(text, e.file.purpose).is_ok())
    }

    /// Assign contiguous IDs *after* filtering so even gaps in the labels
    /// reveal nothing about private or experimental files.
    pub(super) fn project(&self) -> Frozen {
        let mut frozen = Frozen::default();
        frozen.inventory.inspected = true;

        for (entry, text) in self.manifest.iter().zip(&self.contents) {
            if entry.file.purpose == Purpose::Planning {
                frozen.push(entry.file.path.clone(), text);
            }
        }

        frozen
    }
}

pub(super) fn validate<'a>(files: impl Iterator<Item = &'a Attachment>) -> Result<(), Error> {
    let mut seen = std::collections::BTreeSet::new();

    for file in files {
        file.validate()?;

        if !seen.insert(file.path.to_ascii_lowercase()) || seen.len() > MAX_FILES {
            return Err(invalid("select at most eight distinct attachment paths"));
        }
    }

    Ok(())
}

fn check_text(text: &str, purpose: Purpose) -> Result<(), Error> {
    if !inventory::plain(text)
        || text.len() > inventory::MAX_EXCERPT
        || (purpose == Purpose::Planning && text.lines().count() > inventory::MAX_LINES)
    {
        return Err(invalid("unsupported or oversized attachment text"));
    }

    Ok(())
}
