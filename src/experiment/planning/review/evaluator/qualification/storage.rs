//! The original qualification journal also holds isolated grants. Retain
//! the original SQLite names and serialized fields for spent simulations.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{Error, Result, controls, digest, go, hash, require, terms::Consent};
use crate::experiment::execution::{Cleanup, Record};

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in super::super) enum End {
    Lost,
    Uncertain,
    // An invalid reply cannot settle an intent or attest to cleanup.
    Rejected { at_ms: u64, raw: Vec<u8> },
    Cancelled,
    Expired,
    Retired,
    Published { bundle_sha256: String },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Receipt {
    pub at_ms: u64,
    pub raw: String,
    pub late: bool,
}

impl Receipt {
    pub(super) fn verify(&self, started_ms: u64) -> Result<Cleanup> {
        let record = Record::decode(self.raw.as_bytes()).map_err(controls::Error::from)?;
        require(
            self.at_ms
                .checked_sub(started_ms)
                .is_some_and(|elapsed| elapsed >= record.elapsed_ms),
            "inconsistent phase time",
        )?;

        // These receipts have no runner diagnostics. A clean exit cannot
        // contradict a measured limit. Unreported counters remain unknown.
        if record.clean() {
            let limits = record.limits;
            require(
                record.elapsed_ms <= limits.wall_ms.get()
                    && record.cpu_ms.is_none_or(|ms| ms <= limits.cpu_ms.get())
                    && record
                        .peak_bytes
                        .is_none_or(|n| n <= limits.memory_bytes.get()),
                "inconsistent phase usage",
            )?;
        }

        Ok(record.cleanup)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Intent {
    pub attempt: String,
    pub at_ms: u64,
    pub receipt: Option<Receipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Box<go::Row>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct State {
    pub consent: Consent,
    pub owner: String,
    pub admitted_ms: u64,
    pub manifest: String,
    pub intents: Vec<Intent>,
    pub end: Option<End>,
    // All phase receipts may be clean while the guard still holds the
    // sealed artifact. Only its separate exit witness settles disposal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<go::Closed>,
}

impl State {
    pub(super) fn insert(&self, tx: &rusqlite::Transaction<'_>) -> Result<()> {
        if !installed(tx)? {
            create(tx)?;
        }

        let terms = &self.consent.terms;
        let bytes = serde_json::to_vec(self)?;
        let sha = digest(&bytes);
        tx.execute(
            "INSERT INTO simulations(id,preparation,held,body,sha256) VALUES(?,?,1,?,?)",
            (&terms.id, &terms.preparation, bytes, &sha),
        )?;
        tx.execute(
            "INSERT INTO simulation_slot VALUES(1,?,?)",
            (&terms.id, sha),
        )?;
        let claim = self.claim()?;

        for (position, id) in terms.assignment.attempts().enumerate() {
            tx.execute(
                "INSERT INTO reservations VALUES(?,?,?,?,?)",
                (id, &terms.id, position as i64, &terms.preparation, &claim),
            )?;
        }

        Ok(())
    }

    pub fn load(db: &Connection, preparation: &str, id: &str) -> Result<Self> {
        let (body, sha, held, has_bundle): (Vec<u8>, String, bool, bool) = db.query_row(
            "SELECT CASE WHEN length(body)<=4194304 THEN body END,sha256,held,bundle IS NOT NULL FROM simulations
             WHERE id=? AND preparation=?",
            (id, preparation),
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        // Publication and slot release are one transition. A bundle on
        // a held grant is evidence of damage, never scratch to overwrite.
        require(!held || !has_bundle, "unexpected bundle on held grant")?;
        require(digest(&body) == sha, "journal checksum")?;
        let state: Self = serde_json::from_slice(&body)?;
        let terms = &state.consent.terms;
        require(
            terms.id == id
                && terms.preparation == preparation
                && state.held() == held
                && hash(terms)? == state.consent.sha256
                && digest(state.manifest.as_bytes()) == terms.manifest_sha256,
            "claim identity",
        )?;
        state.check_attempts(db)?;

        if held {
            let matches: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM simulation_slot WHERE id=? AND sha256=?)",
                (id, sha),
                |r| r.get(0),
            )?;
            require(matches, "lost reservation")?;
        }

        Ok(state)
    }

    pub fn held(&self) -> bool {
        matches!(self.end, None | Some(End::Uncertain))
            || self.pending()
            || (self.consent.terms.boundary.is_some()
                && !self.intents.is_empty()
                && self.closed.is_none())
    }

    pub fn pending(&self) -> bool {
        self.intents.last().is_some_and(|i| i.receipt.is_none())
    }

    pub(super) fn save(&self, tx: &rusqlite::Transaction<'_>, bundle: Option<&[u8]>) -> Result<()> {
        self.check_attempts(tx)?;
        let id = &self.consent.terms.id;
        let bytes = serde_json::to_vec(self)?;
        let sha = digest(&bytes);
        let changed = tx.execute(
            "UPDATE simulations SET body=?,sha256=?,held=?,bundle=? WHERE id=? AND held=1
             AND bundle IS NULL
             AND sha256=(SELECT sha256 FROM simulation_slot WHERE id=?)",
            (bytes, &sha, self.held(), bundle, id, id),
        )?;
        require(changed == 1, "lost slot")?;

        let changed = if self.held() {
            tx.execute("UPDATE simulation_slot SET sha256=? WHERE id=?", (sha, id))?
        } else {
            tx.execute("DELETE FROM simulation_slot WHERE id=?", [id])?
        };

        require(changed == 1, "lost slot")
    }

    fn claim(&self) -> Result<String> {
        Ok(hash(&(
            &self.owner,
            self.admitted_ms,
            &self.consent.sha256,
        ))?)
    }

    fn check_attempts(&self, db: &Connection) -> Result<()> {
        let terms = &self.consent.terms;
        let mut query = db.prepare(
            "SELECT position,attempt FROM reservations
             WHERE grant_id=? AND preparation=? AND claim_sha256=? ORDER BY position LIMIT 20",
        )?;
        let reserved = query
            .query_map((&terms.id, &terms.preparation, self.claim()?), |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let expected = terms.assignment.attempts().enumerate();
        require(
            expected.eq(reserved.iter().map(|(n, id)| (*n as usize, id.as_str())))
                && terms.budget.builds.checked_add(terms.budget.trials) == Some(reserved.len())
                && self.intents.len() <= reserved.len(),
            "changed reservations",
        )?;

        let isolated = terms.boundary.as_ref();

        if let Some(boundary) = isolated {
            require(
                self.admitted_ms >= boundary.issued_ms,
                "admission predates preview",
            )?;

            if let Some(closed) = &self.closed {
                require(closed.confirmed(&terms.id), "unconfirmed artifact disposal")?;
            }

            require(
                !matches!(self.end, Some(End::Published { .. })) || self.closed.is_some(),
                "guard still active",
            )?;
        } else {
            require(
                self.closed.is_none() && self.intents.iter().all(|i| i.progress.is_none()),
                "unexpected guard",
            )?;
        }

        self.check_times(&reserved)
    }

    fn check_times(&self, reserved: &[(i64, String)]) -> Result<()> {
        let deadline = self.consent.terms.budget.deadline_ms;
        let mut last = self.admitted_ms;
        let mut uncertain = false;
        require(last < deadline, "late admission")?;

        for (i, intent) in self.intents.iter().enumerate() {
            require(
                !uncertain
                    && intent.attempt == reserved[i].1
                    && intent.at_ms >= last
                    && intent.at_ms < deadline,
                "invalid intent",
            )?;

            if let Some(receipt) = &intent.receipt {
                if receipt.late {
                    require(
                        i + 1 == self.intents.len()
                            && matches!(
                                self.end,
                                Some(End::Uncertain | End::Cancelled | End::Expired | End::Retired)
                            ),
                        "continued after retirement",
                    )?;
                } else {
                    require(receipt.at_ms < deadline, "late settlement")?;
                }

                last = receipt.at_ms;
                uncertain = receipt.verify(intent.at_ms)? == Cleanup::Unknown;
            } else {
                require(i + 1 == self.intents.len(), "gap in observations")?;
                last = intent.at_ms;
            }
        }

        if let Some(End::Rejected { at_ms, .. }) = self.end {
            require(self.pending() && at_ms >= last, "no unresolved intent")?;
        }

        require(
            uncertain == (self.end == Some(End::Uncertain)),
            "cleanup status changed",
        )
    }
}

#[cfg(test)]
pub(in super::super) fn install(db: &Connection) {
    create(db).unwrap();
}

fn create(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE simulations(
            id TEXT PRIMARY KEY, preparation TEXT NOT NULL, held INTEGER NOT NULL,
            body BLOB NOT NULL, sha256 TEXT NOT NULL, bundle BLOB
         ) STRICT;
         CREATE UNIQUE INDEX one_simulation ON simulations(held) WHERE held=1;
         CREATE TABLE reservations(
            attempt TEXT PRIMARY KEY, grant_id TEXT NOT NULL, position INTEGER NOT NULL,
            preparation TEXT NOT NULL, claim_sha256 TEXT NOT NULL,
            UNIQUE(grant_id,position)
         ) STRICT;
         CREATE TABLE simulation_slot(
            one INTEGER PRIMARY KEY CHECK(one=1), id TEXT NOT NULL, sha256 TEXT NOT NULL
         ) STRICT;",
    )
}

pub(super) fn installed(db: &Connection) -> std::result::Result<bool, Error> {
    let tables: i64 = db.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE type='table'
         AND name IN ('simulations','simulation_slot','reservations')",
        [],
        |r| r.get(0),
    )?;

    match tables {
        0 => Ok(false),
        3 => Ok(true),
        _ => Err(super::super::invalid("incomplete qualification journal")),
    }
}

/// Also block other work if only the reservation for a missing claim survives.
pub(in super::super) fn held(db: &Connection) -> std::result::Result<bool, Error> {
    Ok(installed(db)? && db.query_row(
        "SELECT EXISTS(SELECT 1 FROM simulation_slot) OR EXISTS(SELECT 1 FROM simulations WHERE held<>0)
            OR EXISTS(SELECT 1 FROM reservations r LEFT JOIN simulations q
                      ON q.id=r.grant_id AND r.preparation=q.preparation WHERE q.id IS NULL)",
        [],
        |r| r.get(0),
    )?)
}

pub(super) fn latest(db: &Connection, preparation: &str) -> Result<Option<String>> {
    if !installed(db)? {
        return Ok(None);
    }

    // The reservations never change. Losing a settlement must not make a
    // competing preview of the earlier state admissible again.
    let (latest, reserved): (Option<String>, Option<String>) = db.query_row(
        "SELECT (SELECT id FROM simulations WHERE preparation=?1 ORDER BY rowid DESC LIMIT 1),
                (SELECT grant_id FROM reservations WHERE preparation=?1 ORDER BY rowid DESC LIMIT 1)",
        [preparation],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    require(latest == reserved, "lost qualification history")?;
    Ok(latest)
}

/// An existing grant committed to exactly the prefix that preceded it.
pub(super) fn predecessor(db: &Connection, preparation: &str, id: &str) -> Result<Option<String>> {
    verified_prefix(db, preparation, Some(id))
}

pub(super) fn previous(db: &Connection, preparation: &str) -> Result<Option<String>> {
    if latest(db, preparation)?.is_none() {
        return Ok(None);
    }

    verified_prefix(db, preparation, None)
}

/// A readable head cannot vouch for an earlier bundle. Walk the chain
/// once, stopping before the requested grant on historical reads.
fn verified_prefix(
    db: &Connection,
    preparation: &str,
    before: Option<&str>,
) -> Result<Option<String>> {
    let mut history =
        db.prepare("SELECT id FROM simulations WHERE preparation=? ORDER BY rowid")?;
    let mut previous = None;

    for row in history.query_map([preparation], |r| r.get::<_, String>(0))? {
        let id = row?;

        if Some(id.as_str()) == before {
            return Ok(previous);
        }

        let prior = State::load(db, preparation, &id)?;
        require(!prior.held(), "previous qualification unsettled")?;
        require(
            prior.consent.terms.previous == previous,
            "broken qualification history",
        )?;
        prior.verified(db)?;
        previous = Some(hash(&prior)?);
    }

    require(before.is_none(), "missing qualification")?;
    Ok(previous)
}
