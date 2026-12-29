//! The journal may be ahead of the last guard save. Preserve its exact
//! verified prefix even if the owner cannot acknowledge its final commit.

use super::*;
use recovery::history::{Check, History};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Audit {
    attempts: Vec<String>,
    groups: Vec<Vec<i32>>,
    pub receipts: Vec<Receipt>,
    unresolved: Option<String>,
    bundle: Option<String>,
    disposal: Option<Disposal>,
    cleanup: Option<bool>,
    pub(super) damaged: bool,
}

impl Audit {
    pub fn cold(dir: &Path, guard: &Guard) -> Result<Self> {
        let snapshot = Snapshot::inspect(dir)?;
        ensure(snapshot.history.checks.len() == 1)?;
        Self::from(
            snapshot.current().ok_or(Error::Damaged)?,
            guard,
            snapshot.damaged,
        )
    }

    /// Apply the normal receipt and bundle rules to the journal copy. No
    /// guard file or final exit can supply a missing journal fact.
    pub fn replay(&self, guard: &Guard) -> Result<Option<Replay>> {
        let mut history = History::default();
        history.apply(
            1,
            Fact::Claim {
                manifest: guard.manifest.clone(),
                home: hash(&guard.plan)?.into_bytes(),
                deadline_ms: guard.plan.deadline_ms,
            },
        )?;

        for (index, groups) in self.groups.iter().enumerate() {
            let id = self.attempts.get(index).ok_or(Error::Damaged)?;
            history.apply(2, Fact::Dispatch(id.clone()))?;

            for group in groups {
                history.apply(2, Fact::Started(*group))?;
            }

            if let Some(receipt) = self.receipts.get(index) {
                history.apply(2, Fact::Received(Box::new(receipt.clone())))?;
            }
        }

        if let Some(raw) = &self.bundle {
            history.apply(2, Fact::Bundle(raw.clone()))?;
        }

        if let Some(disposal) = self.disposal {
            history.apply(2, Fact::Disposal(disposal))?;
        }

        if let Some(cleaned) = self.cleanup {
            history.apply(2, Fact::Cleaned(cleaned))?;
        }

        let check = history.checks.pop().ok_or(Error::Damaged)?;
        ensure(Self::from(&check, guard, self.damaged)? == *self)?;
        Ok(check.bundle.map(|(_, checked)| checked))
    }

    pub fn confirms(&self, guard: &Guard) -> bool {
        !self.damaged
            && self.unresolved.is_none()
            && guard.cleaned
            && self.cleanup == Some(true)
            && self.disposal == guard.disposal
            && matches!(
                self.disposal,
                Some(Disposal::Released | Disposal::NoArtifact)
            )
            && self.bundle.is_some()
            && self.bundle == guard.bundle
            && guard.rows.len() == self.groups.len()
            && guard.rows.len() == self.receipts.len()
            && guard.rows.iter().enumerate().all(|(index, row)| {
                row.disposed()
                    && row.captured(guard.plan.fixture())
                    && self.attempts.get(index) == Some(&row.attempt)
                    && row.groups() == self.groups[index]
                    && row.receipt.as_ref() == Some(&self.receipts[index])
            })
    }

    pub fn trace(&self, fixture: Fixture) -> String {
        let mut out = String::new();

        if self.damaged {
            out.push_str("Damaged journal · only the verified prefix is available\n");
        }

        let [first, second] = fixture.controls().map(|c| c.0);

        for (index, name) in ["build", first, second].into_iter().enumerate() {
            let status = match (self.receipts.get(index), self.groups.get(index)) {
                (Some(_), _) => "receipt verified",
                (None, Some(_)) => "no receipt · charge possible",
                _ if self.damaged => {
                    writeln!(out, "{name} · unknown · damaged journal").unwrap();
                    continue;
                }
                _ => "unstarted",
            };

            let groups = self.groups.get(index).map_or(0, Vec::len);
            writeln!(out, "{name} · {groups} Started · {status}").unwrap();
        }

        out
    }

    fn from(check: &Check, guard: &Guard, damaged: bool) -> Result<Self> {
        ensure(
            check.frozen() == guard.manifest
                && check.owner == 1
                && check.home == hash(&guard.plan)?.as_bytes()
                && check.deadline_ms == guard.plan.deadline_ms
                && check.probe.is_none()
                && !check.cleared,
        )?;
        Ok(Self {
            attempts: check.ids.clone(),
            groups: check.groups.clone(),
            receipts: check.records.clone(),
            unresolved: check.unresolved().map(str::to_owned),
            bundle: check.bundle.as_ref().map(|(s, _)| s.clone()),
            disposal: check.disposal,
            cleanup: check.cleanup,
            damaged,
        })
    }
}
