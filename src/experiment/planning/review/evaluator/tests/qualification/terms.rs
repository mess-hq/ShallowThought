//! The terminal is a scripted participant, separate from the owner.

use super::super::super::render::grouped;
use super::*;

impl Terms {
    pub(super) fn confirm(
        self,
        home: &Home,
        lines: &[&str],
        waiting: impl FnOnce(),
    ) -> (Option<Confirmation>, String) {
        let sha256 = hash(&self).unwrap();
        let summary = self.summary(&sha256);
        let details = format!(
            "Exact simulation terms\n{}\n",
            serde_json::to_string_pretty(&self).unwrap()
        );
        let (confirmed, screen) = session::scripted_consent(
            &home.lab.home,
            &summary,
            &details,
            lines,
            &home.signals.cancelled,
            waiting,
        );
        let confirmation = confirmed.then(|| Confirmation::confirmed(self, sha256));
        (confirmation, screen)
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
            format!("Preview SHA-256 {sha256} · I to inspect the exact terms and ordered attempts"),
            "No saved source will run. Only simulated records can be produced.".into(),
        ];
        lines.join("\n")
    }
}
