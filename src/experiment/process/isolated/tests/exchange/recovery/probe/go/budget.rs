use super::*;

impl Budget {
    pub(super) fn new(policy: &Policy, index: usize, since_us: u64) -> Self {
        let limits = policy.limits(index);
        Self {
            limits,
            wall_us: (limits.wall_ms.get() * 1000).min(policy.outer_us.saturating_sub(since_us)),
            tasks: policy.tasks,
        }
    }
}
