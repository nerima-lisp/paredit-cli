use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_syntax::dialect::Dialect;
use paredit_dev_test_support::lint::run_catalog;

#[test]
fn golden_manual_incf_and_self_assignment_fire() {
    let corpus = super::support::lint_seeds();
    for rule in ["manual-incf", "self-assignment"] {
        let seed = corpus
            .iter()
            .find(|seed| seed.name == rule)
            .expect("named seed");
        let fired = run_catalog(CATALOG, head_index(), seed.dialect, &seed.text)
            .into_iter()
            .any(|outcome| outcome.into_parts().0.rule == rule);
        assert!(fired, "{rule} did not fire on {:?}", seed.text);
    }
}

#[test]
fn fixable_rules_fire_on_seed_or_generated_inputs() {
    super::support::run_property(
        "proptest-regressions/lint_coverage_properties.txt",
        |dialect: Dialect, source| {
            Ok(run_catalog(CATALOG, head_index(), dialect, source)
                .into_iter()
                .filter_map(|outcome| {
                    let (finding, fix) = outcome.into_parts();
                    fix.map(|_| finding.rule)
                })
                .collect())
        },
    );
}
