//! Public descriptions keyed by the exact compact plan. Only the test
//! fixtures contain programs, control inputs and expected answers.

pub(super) const SWEEP: Reviewed = Reviewed {
    plan_sha256: "01843b8801a111b09e11a05f9acc1301bafa96b18dc8a1c8ca4594e7e57a4eef",
    count: 17,
    challenge: "Duplicate scans can invalidate a pair even when the last scan succeeded.",
    collector: "The collector must establish matched sampling conditions. Keep tuning on hold.",
    #[cfg(test)]
    contract_sha256: "95eaab5b68b256b59ba42a7b986fe395895f174f2c523ff49468ddc76ce791ef",
    #[cfg(test)]
    guide_sha256: "2e2fbc7f6cc69d71c5653ba4496c2290918e0664062d42fb458539ca7977afb5",
    #[cfg(test)]
    suite_sha256: "0838e899f27f57f4cbb07d16b8999e85a63f63a928ab588a014add1bb17a3e86",
};

pub(super) const REVERSAL: Reviewed = Reviewed {
    plan_sha256: "078e70f1854bef7577d12d18a36c1083077ebe2cfa8fd3194e19f780544ce903",
    count: 5,
    challenge: "Matching endpoints can hide a mistake in the middle of a reversal.",
    collector: "The collector must record both lists from the same reversal.",
    #[cfg(test)]
    contract_sha256: "ccea1ba1343d295978e309093e6f4e238b468c0838d04afef3f3a22c54bbf1b0",
    #[cfg(test)]
    guide_sha256: "5d21676f0594ce9c27911b2dcbc88df86ed4e75970791b90a52b12d024fc2d65",
    #[cfg(test)]
    suite_sha256: "88ac65dfa2e2f9737fbd27eb4fb4a91e84e61cfdc1ae8682c0f9a9b99853db29",
};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Reviewed {
    pub plan_sha256: &'static str,
    pub count: usize,
    pub challenge: &'static str,
    pub collector: &'static str,
    #[cfg(test)]
    pub contract_sha256: &'static str,
    #[cfg(test)]
    pub guide_sha256: &'static str,
    #[cfg(test)]
    pub suite_sha256: &'static str,
}

pub(super) fn matching(plan_sha256: &str) -> Option<&'static Reviewed> {
    [&SWEEP, &REVERSAL]
        .into_iter()
        .find(|controls| controls.plan_sha256 == plan_sha256)
}
