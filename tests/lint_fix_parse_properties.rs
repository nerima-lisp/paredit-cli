use std::cell::Cell;

use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_syntax::{dialect::Dialect, sexpr::SyntaxTree};
use paredit_dev_test_support::{
    enumerate::{Lexicon, enumerate_sexprs},
    generate::document_strategy,
    lint::lint_corpus,
    lint::run_catalog,
};
use proptest::test_runner::{Config, FileFailurePersistence, TestCaseError, TestRunner};

fn check_fixes(dialect: Dialect, source: &str) -> Result<usize, String> {
    let mut count = 0;
    for outcome in run_catalog(CATALOG, head_index(), dialect, source) {
        let (finding, fix) = outcome.into_parts();
        let Some(fix) = fix else { continue };
        let mut edits: Vec<_> = fix.replacements().collect();
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.span().start().get()));
        let mut fixed = source.to_owned();
        let mut previous = source.len();
        for edit in edits {
            let start = edit.span().start().get();
            let end = edit.span().end().get();
            if start > end
                || end > previous
                || !source.is_char_boundary(start)
                || !source.is_char_boundary(end)
            {
                return Err(format!(
                    "{} invalid fix span {start}..{end} for {source:?}",
                    finding.rule
                ));
            }
            fixed.replace_range(start..end, edit.text());
            previous = start;
        }
        SyntaxTree::parse_with_dialect(&fixed, dialect).map_err(|error| {
            format!(
                "{} made {dialect:?} input {source:?} unparseable: {fixed:?}: {error}",
                finding.rule
            )
        })?;
        count += 1;
    }
    Ok(count)
}

#[test]
fn fixed_seeds_and_enumerated_inputs_parse() {
    let mut cases = 0;
    let mut fixes = 0;
    lint_corpus(
        CATALOG,
        include_str!("fixtures/lint_golden/broad.lisp"),
        include_str!("fixtures/lint_golden/emacs-lisp.el"),
    )
    .replay_all(|seed| {
        fixes += check_fixes(seed.dialect, &seed.text)?;
        cases += 1;
        Ok::<_, String>(())
    })
    .unwrap();
    let seeds = cases;
    for dialect in Dialect::ALL {
        let lexicon = Lexicon::small(dialect);
        for source in enumerate_sexprs(&lexicon, 1) {
            fixes += check_fixes(dialect, &source).unwrap();
            cases += 1;
        }
    }
    println!(
        "fix parse: {seeds} seeds, {} enumerated, {fixes} fixes",
        cases - seeds
    );
}

#[test]
fn fixed_generated_inputs_parse() {
    let cases = Cell::new(0);
    let fixes = Cell::new(0);
    for dialect in Dialect::ALL {
        let mut runner = TestRunner::new(Config {
            failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
                "proptest-regressions/lint_fix_parse_properties.txt",
            ))),
            ..Config::default()
        });
        runner
            .run(&document_strategy(dialect), |source| {
                fixes
                    .set(fixes.get() + check_fixes(dialect, &source).map_err(TestCaseError::fail)?);
                cases.set(cases.get() + 1);
                Ok(())
            })
            .unwrap();
    }
    println!(
        "fix parse: {} generated, {} fixes",
        cases.get(),
        fixes.get()
    );
}
