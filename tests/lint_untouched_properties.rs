use std::cell::Cell;

use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_cli::shared::apply_byte_span_edits;
use paredit_core_syntax::dialect::Dialect;
use paredit_dev_test_support::{
    enumerate::{Lexicon, enumerate_sexprs},
    generate::document_strategy,
    lint::lint_corpus,
    lint::run_catalog,
};
use proptest::test_runner::{Config, FileFailurePersistence, TestCaseError, TestRunner};

fn check_untouched(dialect: Dialect, source: &str) -> Result<usize, String> {
    let mut count = 0;
    for outcome in run_catalog(CATALOG, head_index(), dialect, source) {
        let (finding, fix) = outcome.into_parts();
        let Some(fix) = fix else { continue };
        let mut edits: Vec<_> = fix
            .replacements()
            .map(|edit| (edit.span(), edit.text().to_owned()))
            .collect();
        edits.sort_by_key(|(span, _)| span.start().get());
        let fixed = apply_byte_span_edits(source, edits.clone())
            .map_err(|error| format!("{}: {error}", finding.rule))?;
        let mut old = 0;
        let mut new = 0;
        for (span, text) in &edits {
            let start = span.start().get();
            let end = span.end().get();
            if start < old
                || end > source.len()
                || start > end
                || !source.is_char_boundary(start)
                || !source.is_char_boundary(end)
            {
                return Err(format!("{} invalid edit on {source:?}", finding.rule));
            }
            let unchanged = &source[old..start];
            let output_end = new + unchanged.len();
            if fixed.get(new..output_end) != Some(unchanged) {
                return Err(format!(
                    "{} changed bytes outside an edit: {source:?} -> {fixed:?}",
                    finding.rule
                ));
            }
            new = output_end + text.len();
            old = end;
        }
        if fixed.get(new..) != source.get(old..) {
            return Err(format!(
                "{} changed trailing bytes: {source:?} -> {fixed:?}",
                finding.rule
            ));
        }
        count += 1;
    }
    Ok(count)
}

#[test]
fn untouched_bytes_on_seeds_and_enumerated_inputs() {
    let mut cases = 0;
    let mut fixes = 0;
    lint_corpus(
        CATALOG,
        include_str!("fixtures/lint_golden/broad.lisp"),
        include_str!("fixtures/lint_golden/emacs-lisp.el"),
    )
    .replay_all(|seed| {
        fixes += check_untouched(seed.dialect, &seed.text)?;
        cases += 1;
        Ok::<_, String>(())
    })
    .unwrap();
    let seeds = cases;
    for dialect in Dialect::ALL {
        let lexicon = Lexicon::small(dialect);
        for source in enumerate_sexprs(&lexicon, 1) {
            fixes += check_untouched(dialect, &source).unwrap();
            cases += 1;
        }
    }
    println!(
        "untouched: {seeds} seeds, {} enumerated, {fixes} fixes",
        cases - seeds
    );
}

#[test]
fn untouched_bytes_on_generated_inputs() {
    let cases = Cell::new(0);
    let fixes = Cell::new(0);
    for dialect in Dialect::ALL {
        let mut runner = TestRunner::new(Config {
            failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
                "proptest-regressions/lint_untouched_properties.txt",
            ))),
            ..Config::default()
        });
        runner
            .run(&document_strategy(dialect), |source| {
                fixes.set(
                    fixes.get() + check_untouched(dialect, &source).map_err(TestCaseError::fail)?,
                );
                cases.set(cases.get() + 1);
                Ok(())
            })
            .unwrap();
    }
    println!(
        "untouched: {} generated, {} fixes",
        cases.get(),
        fixes.get()
    );
}
