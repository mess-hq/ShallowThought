//! A single chain orders human decisions and experiment reservations across
//! the private home. Only the active tail can advance, under its prior digest.
//! An independent head protects a missing tail even after the slot is free.

use super::*;
use crate::experiment::session::drafts::{EXPERIMENT_FORMAT, PAIRED_FORMAT};
use rusqlite::Transaction;

const LIMIT: usize = 4 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Link {
    previous: Option<String>,
    pub entry: Entry,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Entry {
    Reviewed { tested: Box<Tested>, at_ms: u64 },
    Experiment(Box<Run>),
}

impl Entry {
    fn paired_format(&self) -> bool {
        self.tested().poll_plan.is_some()
            || matches!(self,Self::Experiment(run) if run.grant.terms.purpose!="user-space-pairs-v1")
    }

    fn id(&self) -> &str {
        match self {
            Self::Reviewed { tested, .. } => &tested.qualification,
            Self::Experiment(run) => run.id(),
        }
    }

    pub fn tested(&self) -> &Tested {
        match self {
            Self::Reviewed { tested, .. } => tested,
            Self::Experiment(run) => run.tested(),
        }
    }

    fn active(&self) -> bool {
        matches!(self, Self::Experiment(run) if run.held())
    }
}

#[derive(Default)]
pub(super) struct History {
    pub links: Vec<(Link, String)>,
    verified: std::collections::BTreeMap<String, (Tested, bool)>,
}

impl History {
    pub fn current(&self, target: &Tested) -> bool {
        self.verified
            .get(&target.qualification)
            .is_some_and(|(tested, current)| *current && tested == target)
    }

    pub fn tip(&self) -> Option<String> {
        self.links.last().map(|(_, sha)| sha.clone())
    }

    pub fn approval(&self, target: &Tested) -> Option<String> {
        self.links.iter().find_map(|(link, sha)| match &link.entry {
            Entry::Reviewed { tested, .. } if **tested == *target => Some(sha.clone()),
            _ => None,
        })
    }

    pub fn active(&self) -> Option<&Run> {
        match &self.links.last()?.0.entry {
            Entry::Experiment(run) if run.held() => Some(run),
            _ => None,
        }
    }

    /// Only experiment entries can supply a comparison pin. Review
    /// digests share the chain but never identify measurements.
    pub fn runs<'a>(
        &'a self,
        proposal: &'a str,
    ) -> impl DoubleEndedIterator<Item = (&'a Run, &'a str)> {
        self.links
            .iter()
            .filter_map(move |(link, sha)| match &link.entry {
                Entry::Experiment(run) if run.tested().basis.source.proposal == proposal => {
                    Some((run.as_ref(), sha.as_str()))
                }
                _ => None,
            })
    }

    pub fn read(db: &Connection) -> Result<Self> {
        let mut history = Self::default();

        if !installed(db)? {
            return Ok(history);
        }

        let mut rows = db.prepare(
            "SELECT seq,id,sha256,CASE WHEN length(body)<=? THEN body END
             FROM experiment_events ORDER BY seq",
        )?;
        let mut rows = rows.query([LIMIT as i64])?;
        let format: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;

        while let Some(row) = rows.next()? {
            let body: Vec<u8> = row.get(3)?;
            let sha: String = row.get(2)?;
            let link: Link = serde_json::from_slice(&body)?;
            ensure(
                history.active().is_none()
                    && (!link.entry.paired_format() || format >= PAIRED_FORMAT)
                    && history.links.len() as i64 + 1 == row.get::<_, i64>(0)?
                    && digest(&body) == sha
                    && serde_json::to_vec(&link)? == body
                    && link.previous == history.tip()
                    && link.entry.id() == row.get::<_, String>(1)?,
                "damaged experiment chain",
            )?;
            let tested = link.entry.tested();

            if let Some((verified, _)) = history.verified.get(&tested.qualification) {
                ensure(
                    verified == tested,
                    "different evidence for the same qualification",
                )?;
            } else {
                let current = tested.verify(db)?;
                history
                    .verified
                    .insert(tested.qualification.clone(), (tested.clone(), current));
            }

            if let Entry::Experiment(run) = &link.entry {
                run.verify(&link.previous, &history.approval(run.tested()))?;
            }

            history.links.push((link, sha));
        }

        let (sequence, sha, active): (i64, String, Option<String>) = db.query_row(
            "SELECT seq,sha256,active FROM experiment_head WHERE singleton=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        ensure(
            sequence == history.links.len() as i64
                && Some(sha) == history.tip()
                && active.as_deref() == history.active().map(Run::id),
            "lost experiment reservation",
        )?;
        Ok(history)
    }

    pub fn append(&self, tx: &Transaction<'_>, entry: Entry) -> Result<()> {
        ensure(self.active().is_none(), "another experiment holds the slot")?;

        if !installed(tx)? {
            create(tx)?;
        }

        if entry.paired_format() {
            tx.pragma_update(None, "user_version", PAIRED_FORMAT)?;
        }

        let link = Link {
            previous: self.tip(),
            entry,
        };
        let bytes = encode(&link)?;
        let sha = digest(&bytes);
        let seq = self.links.len() as i64 + 1;
        let id = link.entry.id();
        let active = link.entry.active().then_some(id);
        tx.execute(
            "INSERT INTO experiment_events VALUES(?,?,?,?)",
            (seq, id, &sha, bytes),
        )?;
        tx.execute(
            "INSERT INTO experiment_head VALUES(1,?,?,?)
             ON CONFLICT(singleton) DO UPDATE SET seq=excluded.seq,sha256=excluded.sha256,active=excluded.active",
            (seq, sha, active),
        )?;
        Ok(())
    }

    pub fn update<T>(
        &mut self,
        tx: &Transaction<'_>,
        change: impl FnOnce(&mut Run) -> Result<T>,
    ) -> Result<T> {
        let active = self.active().ok_or(Failure::Missing)?;
        let approval = self.approval(active.tested());
        let (link, old) = self.links.last_mut().ok_or(Failure::Missing)?;
        let Entry::Experiment(run) = &mut link.entry else {
            return Err(Failure::Missing);
        };
        let value = change(run)?;
        run.verify(&link.previous, &approval)?;
        let bytes = encode(link)?;
        let sha = digest(&bytes);
        let id = link.entry.id();
        let active = link.entry.active().then_some(id);

        ensure(
            tx.execute("UPDATE experiment_events SET sha256=?,body=? WHERE id=? AND sha256=?",
                (&sha, bytes, id, &*old))? == 1
                && tx.execute("UPDATE experiment_head SET sha256=?,active=? WHERE singleton=1 AND active=? AND sha256=?",
                    (sha, active, id, &*old))? == 1,
            "reservation changed",
        )?;
        Ok(value)
    }
}

fn encode(link: &Link) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(link)?;
    ensure(bytes.len() <= LIMIT, "oversize experiment evidence")?;
    Ok(bytes)
}

pub(super) fn installed(db: &Connection) -> Result<bool> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let tables: i64 = db.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE type='table'
           AND name IN ('experiment_events','experiment_head')",
        [],
        |r| r.get(0),
    )?;
    match (version, tables) {
        (v, 0) if v < EXPERIMENT_FORMAT => Ok(false),
        (EXPERIMENT_FORMAT | PAIRED_FORMAT, 2) => Ok(true),
        _ => Err(Failure::Experiment("incomplete experiment journal")),
    }
}

fn create(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE experiment_events(
            seq INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, sha256 TEXT NOT NULL,
            body BLOB NOT NULL
         ) STRICT;
         CREATE TABLE experiment_head(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            seq INTEGER NOT NULL, sha256 TEXT NOT NULL, active TEXT
         ) STRICT;",
    )?;
    tx.pragma_update(None, "user_version", EXPERIMENT_FORMAT)?;
    Ok(())
}
