//! Only this harness can see the other worlds. Each call to investigate
//! gets a fresh scripted proposal and a reader for its own requested caps.

use std::fs;
use std::path::Path;

use serde_json::Value;

use super::{
    Archive, Block, Cap, Error::Invalid, Finding, LAUNCHES, Plan, Policy, RULE, Record, Result,
    investigate, measure, record, screen,
};

pub(super) const ORDERS: [&str; 4] = ["A", "B", "cap-10", "cap-25"];

pub(super) struct Kit {
    pub plan: Plan,
    pub proposals: Value,
    pub blocks: String,
}

impl Kit {
    pub fn load() -> Result<Self> {
        let archive = Archive {
            sources: read("archive/sources.json")?,
            license: read("archive/Sweep-LICENSE.txt")?,
            metadata: read("archive/linux-arm64-vm.json")?,
            trials: read("archive/linux-arm64-vm.tsv")?,
        };
        let blocks = read("controls/blocks.csv")?;

        if blocks.lines().next() != Some(measure::HEADER) {
            return Err(Invalid("block columns"));
        }

        Ok(Self {
            plan: Plan {
                rule: RULE.into(),
                archive,
                columns: measure::HEADER.into(),
                schedule: read("controls/schedule.csv")?,
                policy: Policy::Select,
                launches: 2 * LAUNCHES,
            },
            proposals: serde_json::from_str(&read("controls/proposals.json")?)?,
            blocks,
        })
    }

    pub fn block(&self, id: &str) -> Block {
        let rows = self
            .blocks
            .lines()
            .skip(1)
            .filter(|line| line.split(',').nth(1) == Some(id))
            .map(str::to_owned)
            .collect();
        Block {
            id: id.into(),
            rows,
        }
    }

    pub fn reply(&self, set: &str) -> Result<String> {
        let mut response = self.proposals["sets"]
            .as_array()
            .and_then(|sets| sets.iter().find(|v| v["set"] == set))
            .and_then(Value::as_object)
            .ok_or(Invalid("unknown proposal"))?
            .clone();
        response.remove("set");
        Ok(serde_json::to_string(&response)?)
    }

    pub fn run(&self, order: &str, ten: &str, twenty_five: &str) -> Result<(Record, Finding)> {
        let mut plan = self.plan.clone();

        // Give the double only the replies for this run. In particular it
        // cannot inspect this case's two block IDs or the scenario table.
        let (policy, replies) = match order {
            "cap-10" | "cap-25" => (Policy::Fixed(Cap::parse(order)?), vec![]),
            "rival" => (
                Policy::Challenge,
                vec![
                    self.reply("A")?,
                    self.proposals["optional_challenge"]["new_row"].to_string(),
                ],
            ),
            _ => (Policy::Select, vec![self.reply(order)?]),
        };

        plan.policy = policy;
        let mut replies = replies.into_iter();
        investigate(
            plan,
            move |_| replies.next().ok_or(Invalid("unexpected worker request")),
            |cap| Ok(self.block(if cap == Cap::Ten { ten } else { twenty_five })),
        )
    }
}

#[derive(Default)]
pub(super) struct Totals {
    pub replies: usize,
    pub blocks: usize,
    pub confirmations: usize,
    pub keep: usize,
    pub w04_blocks: usize,
}

impl Totals {
    fn add(&mut self, name: &str, finding: &Finding) {
        self.replies += finding.scripted_replies;
        self.blocks += finding.observations.len();
        self.confirmations += usize::from(finding.decision.starts_with("CONFIRM"));
        self.keep += usize::from(finding.decision == "KEEP 50");

        if name == "w04" {
            self.w04_blocks = finding.observations.len();
        }
    }
}

pub(super) fn read(file: &str) -> Result<String> {
    Ok(fs::read_to_string(
        Path::new("examples/sweep-92").join(file),
    )?)
}

pub(super) fn cases() -> Result<Vec<[String; 3]>> {
    let mut cases = Vec::new();

    for (index, line) in read("controls/scenarios.csv")?.lines().skip(1).enumerate() {
        let fields: Vec<_> = line.split(',').collect();

        if fields.len() != 3 || fields[0] != format!("w{:02}", index + 1) {
            return Err(Invalid("scenario row"));
        }

        cases.push([fields[0].into(), fields[1].into(), fields[2].into()]);
    }

    if cases.len() != 9 {
        return Err(Invalid("scenario count"));
    }

    Ok(cases)
}

pub(super) fn rehearse(out: &Path) -> Result<String> {
    let kit = Kit::load()?;
    let mut totals: [Totals; 4] = Default::default();
    let mut table =
        String::from("case\torder\tfirst\tsecond\tdecision\tblocks\tlaunch_equivalents\n");
    let mut anchors = String::new();
    let mut digests = std::collections::BTreeMap::new();
    fs::create_dir(out)?;

    for [name, ten, twenty_five] in cases()? {
        fs::create_dir(out.join(&name))?;

        for (order, total) in ORDERS.into_iter().zip(&mut totals) {
            let (raw, result) = kit.run(order, &ten, &twenty_five)?;
            let path = out.join(&name).join(order);
            let trusted = record::save(&path, &raw, &result)?;
            let (_, finding) = record::verify(&path, &trusted)?;
            digests.insert(format!("{name}/{order}"), trusted);
            table.push_str(&screen::line(&name, order, &finding));
            total.add(&name, &finding);
        }
    }

    for (order, ten, twenty_five) in [("surprise", "t01", "t04"), ("rival", "t05", "t04")] {
        let (raw, result) = kit.run(order, ten, twenty_five)?;
        let path = out.join(order);
        let trusted = record::save(&path, &raw, &result)?;
        record::verify(&path, &trusted)?;
        digests.insert(order.to_owned(), trusted);
    }

    for (path, sha) in &digests {
        anchors.push_str(&format!("{sha}  {path}/record.json\n"));
    }

    fs::write(out.join("comparison.tsv"), table)?;
    fs::write(out.join("SHA256SUMS"), anchors)?;
    let primary = &digests["w04/A"];
    // Show what the engineer can recover with just a copy and a trusted
    // digest. Leave the decision and the other worlds behind.
    let copy = tempfile::tempdir()?;
    fs::copy(
        out.join("w04/A/record.json"),
        copy.path().join("record.json"),
    )?;
    let (raw, result) = record::verify(copy.path(), primary)?;
    let mut screen = screen::report(&raw, &result)?;
    screen.push_str(&format!("w04/A SHA256  {primary}\n"));
    screen.push_str(&screen::comparison(&totals));
    Ok(screen)
}
