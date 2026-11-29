use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_syntax::dialect::Dialect;
use paredit_dev_test_support::{
    coverage::{CATEGORY_RULE, Coverage},
    enumerate::{Lexicon, enumerate_sexprs},
    generate::document_strategy,
    lint::run_catalog,
    seeds::SeedCorpus,
};
use proptest::test_runner::{Config, FileFailurePersistence, TestRunner};

fn lint_seeds() -> SeedCorpus {
    paredit_dev_test_support::lint::lint_corpus(
        CATALOG,
        include_str!("fixtures/lint_golden/broad.lisp"),
        include_str!("fixtures/lint_golden/emacs-lisp.el"),
    )
}

#[test]
fn golden_manual_incf_and_self_assignment_fire() {
    let corpus = lint_seeds();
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
    let coverage = Coverage::new();
    let enumerated_coverage = Coverage::new();
    let cases = std::cell::Cell::new(0);
    let run = |dialect, source: &str, coverage: &Coverage| {
        let outcomes = run_catalog(CATALOG, head_index(), dialect, source);
        for outcome in outcomes {
            let (finding, fix) = outcome.into_parts();
            coverage.record_rule_hit(finding.rule);
            if fix.is_some() {
                coverage.record("fix-rule", finding.rule);
            }
        }
        cases.set(cases.get() + 1);
    };

    lint_seeds()
        .replay_all(|seed| {
            run(seed.dialect, &seed.text, &coverage);
            Ok::<_, String>(())
        })
        .unwrap();
    let seeds = cases.get();
    for dialect in Dialect::ALL {
        let lexicon = Lexicon::small(dialect);
        for source in enumerate_sexprs(&lexicon, 1) {
            run(dialect, &source, &enumerated_coverage);
        }
    }
    let enumerated = cases.get() - seeds;
    for dialect in Dialect::ALL {
        let mut runner = TestRunner::new(Config {
            failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
                "proptest-regressions/lint_coverage_properties.txt",
            ))),
            ..Config::default()
        });
        runner
            .run(&document_strategy(dialect), |source| {
                run(dialect, &source, &coverage);
                Ok(())
            })
            .unwrap();
    }

    println!(
        "fix coverage: {seeds} seeds, {enumerated} enumerated, {} generated",
        cases.get() - seeds - enumerated
    );
    let expected: Vec<_> = CATALOG
        .entries()
        .iter()
        .filter(|entry| entry.meta().fixability().is_fixable())
        .map(|entry| entry.meta().name().as_str())
        .collect();
    for entry in CATALOG.entries() {
        let name = entry.meta().name().as_str();
        println!(
            "{name}: seed/generated findings={} fixes={}; enumerated findings={} fixes={}",
            coverage.count(CATEGORY_RULE, name),
            coverage.count("fix-rule", name),
            enumerated_coverage.count(CATEGORY_RULE, name),
            enumerated_coverage.count("fix-rule", name)
        );
    }
    let missing = coverage.missing("fix-rule", &expected);
    assert!(missing.is_empty(), "fixable rules not reached: {missing:?}");
}
