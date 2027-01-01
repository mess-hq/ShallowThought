//! A simulation can inspect terms without authorizing them. Only an explicit
//! confirmation moves the exact terms into the owner request.

use super::super::super::render::grouped;
use super::*;

impl Terms {
    pub(super) fn inspect(&self) -> String {
        let summary = self.summary(&hash(self).unwrap());
        format!(
            "{summary}\nExact simulation terms\n{}",
            serde_json::to_string_pretty(self).unwrap()
        )
    }

    pub(super) fn confirm(self) -> Confirmation {
        let sha256 = hash(&self).unwrap();
        Confirmation::confirmed(self, sha256)
    }

    fn summary(&self, sha256: &str) -> String {
        let pins = &self.assignment.pins;
        let max = &self.budget;
        let stdout = max.stdout.as_ref().unwrap();
        let basis = &self.basis;
        let catalog =
            crate::experiment::reviewed_controls::matching(&self.plan_content_sha256).unwrap();
        let lines = [
            format!("SIMULATION ONLY · {} · single use", self.id),
            format!(
                "Plan v{} · {} · Draft {} · {}",
                basis.revision, basis.decision, self.number, self.preparation
            ),
            format!(
                "Author request v{} · {} · submission SHA-256 {}",
                self.draft.version,
                self.assignment_id.as_ref().unwrap(),
                self.draft.submission_sha256
            ),
            format!(
                "Source SHA-256 {} · {}",
                self.draft.source_sha256, self.assignment.programs[0].name
            ),
            format!("Challenge    {} {}", catalog.challenge, catalog.collector),
            format!(
                "Maximum      {} build · up to {} synthetic trials · {} model calls · {} project operations",
                max.builds, max.trials, max.model_calls, max.project_operations
            ),
            format!(
                "Runner       {} · {} · {} · {}",
                pins.runner, pins.policy, pins.toolchain, self.target
            ),
            format!(
                "Build limits {}",
                serde_json::to_string(&pins.build).unwrap()
            ),
            format!("Trial limits {}", serde_json::to_string(&pins.run).unwrap()),
            format!(
                "Stdout       {} · {} B required · {} B effective cap per trial · {} B maximum across trials · no transfers",
                stdout.rule,
                grouped(stdout.required),
                grouped(stdout.effective),
                grouped(stdout.maximum)
            ),
            format!(
                "Deadline     {} ms on the simulation clock · {} retries",
                max.deadline_ms, max.retries
            ),
            format!(
                "Constraints  {}\nPermissions  {}",
                self.constraints, self.permissions
            ),
            format!(
                "Separate design and author grants · evaluator review required = {}",
                basis.evaluator_review_required
            ),
            format!("Preview SHA-256 {sha256}"),
            "No saved source will run. Only simulated records can be produced.".into(),
        ];
        lines.join("\n")
    }
}
