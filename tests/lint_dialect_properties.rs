use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_syntax::dialect::Dialect;
use paredit_dev_test_support::{
    enumerate::{Lexicon, enumerate_sexprs},
    generate::document_strategy,
    lint::lint_corpus,
    lint::run_catalog,
};
use proptest::test_runner::{Config, FileFailurePersistence, TestCaseError, TestRunner};

fn check_scope(dialect: Dialect, source: &str) -> Result<usize, String> {
    let outcomes = run_catalog(CATALOG, head_index(), dialect, source);
    for outcome in &outcomes {
        let (finding, _) = outcome.clone().into_parts();
        let entry = CATALOG
            .entries()
            .iter()
            .find(|entry| entry.meta().name().as_str() == finding.rule)
            .ok_or_else(|| format!("unregistered finding: {}", finding.rule))?;
        if !entry.rule().dialect_scope().includes(dialect) {
            return Err(format!(
                "{} fired outside its scope for {dialect:?}: {source:?}",
                finding.rule
            ));
        }
    }
    Ok(outcomes.len())
}

#[test]
fn rule_scope_holds_for_seeds_and_small_enumeration() {
    let mut documents = 0;
    let mut findings = 0;
    lint_corpus(
        CATALOG,
        include_str!("fixtures/lint_golden/broad.lisp"),
        include_str!("fixtures/lint_golden/emacs-lisp.el"),
    )
    .replay_all(|seed| {
        findings += check_scope(seed.dialect, &seed.text)?;
        documents += 1;
        Ok::<_, String>(())
    })
    .unwrap();
    let seeds = documents;
    for dialect in Dialect::ALL {
        let lexicon = Lexicon::small(dialect);
        for source in enumerate_sexprs(&lexicon, 1) {
            findings += check_scope(dialect, &source).unwrap();
            documents += 1;
        }
    }
    println!(
        "scope: {seeds} seeds, {} enumerated, {findings} findings",
        documents - seeds
    );
}

#[test]
fn rule_scope_holds_for_generated_documents() {
    let documents = std::cell::Cell::new(0);
    let findings = std::cell::Cell::new(0);
    for dialect in Dialect::ALL {
        let mut runner = TestRunner::new(Config {
            failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
                "proptest-regressions/lint_dialect_properties.txt",
            ))),
            ..Config::default()
        });
        runner
            .run(&document_strategy(dialect), |source| {
                findings.set(
                    findings.get() + check_scope(dialect, &source).map_err(TestCaseError::fail)?,
                );
                documents.set(documents.get() + 1);
                Ok(())
            })
            .unwrap();
    }
    println!(
        "scope: {} generated documents, {} findings",
        documents.get(),
        findings.get()
    );
}
