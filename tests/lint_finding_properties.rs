use std::cell::Cell;

use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_syntax::{dialect::Dialect, sexpr::SyntaxTree};
use paredit_dev_test_support::{
    enumerate::{Lexicon, enumerate_sexprs},
    generate::document_strategy,
    lint::lint_corpus,
    lint::run_catalog,
    lossless,
};
use proptest::test_runner::{Config, FileFailurePersistence, TestCaseError, TestRunner};

const FILE_LEVEL_RULES: &[(&str, &str)] = &[(
    "elisp-missing-lexical-binding",
    "the rule reports the first line of the file",
)];

static DOCUMENT_START_RULES: std::sync::Mutex<Vec<&'static str>> =
    std::sync::Mutex::new(Vec::new());

fn allowed_file_span(rule: &str, source: &str, start: usize, end: usize) -> bool {
    let first_line_end = source.find('\n').unwrap_or(source.len());
    start == 0
        && (end == 0 || end == first_line_end)
        && FILE_LEVEL_RULES.iter().any(|(name, _)| *name == rule)
}

fn check_finding_spans(dialect: Dialect, source: &str) -> Result<usize, String> {
    let tree = SyntaxTree::parse_with_dialect(source, dialect).map_err(|e| e.to_string())?;
    if lossless::emit(&tree, dialect)? != source {
        return Err(format!("lossless emission differs for {source:?}"));
    }
    let root = tree.root_view();
    let mut nodes = vec![&root];
    let mut spans = Vec::new();
    while let Some(node) = nodes.pop() {
        for span in [node.span, node.content_span] {
            spans.push(span);
        }
        nodes.extend(node.children.iter());
    }
    let outcomes = run_catalog(CATALOG, head_index(), dialect, source);
    for outcome in &outcomes {
        let (finding, _) = outcome.clone().into_parts();
        let start = finding.span.start().get();
        let end = finding.span.end().get();
        let is_comment = tree
            .comments()
            .any(|comment| comment.span() == finding.span);
        let is_file_level = allowed_file_span(finding.rule, source, start, end);
        if is_file_level {
            let mut rules = DOCUMENT_START_RULES.lock().unwrap();
            if !rules.contains(&finding.rule) {
                rules.push(finding.rule);
            }
        }
        if start > end
            || (start == end && !is_file_level)
            || end > source.len()
            || !source.is_char_boundary(start)
            || !source.is_char_boundary(end)
            || (!is_comment && !is_file_level && !spans.contains(&finding.span))
        {
            return Err(format!(
                "{} has non-node finding {start}..{end} in {dialect:?}: {source:?}",
                finding.rule
            ));
        }
    }
    Ok(outcomes.len())
}

#[test]
fn only_listed_file_rules_can_use_document_start() {
    assert!(allowed_file_span(
        "elisp-missing-lexical-binding",
        "\na\n",
        0,
        0
    ));
    assert!(allowed_file_span(
        "elisp-missing-lexical-binding",
        "a ; note\n",
        0,
        8
    ));
    assert!(!allowed_file_span(
        "single-operand-arithmetic",
        "\na\n",
        0,
        0
    ));
    assert!(!allowed_file_span(
        "elisp-missing-lexical-binding",
        "\na\n",
        1,
        1
    ));
}

#[test]
fn finding_spans_on_seeds_and_enumerated_inputs() {
    let mut cases = 0;
    let mut findings = 0;
    lint_corpus(
        CATALOG,
        include_str!("fixtures/lint_golden/broad.lisp"),
        include_str!("fixtures/lint_golden/emacs-lisp.el"),
    )
    .replay_all(|seed| {
        findings += check_finding_spans(seed.dialect, &seed.text)?;
        cases += 1;
        Ok::<_, String>(())
    })
    .unwrap();
    let seeds = cases;
    for dialect in Dialect::ALL {
        let lexicon = Lexicon::small(dialect);
        for source in enumerate_sexprs(&lexicon, 1) {
            findings += check_finding_spans(dialect, &source).unwrap();
            cases += 1;
        }
    }
    println!(
        "finding spans: {seeds} seeds, {} enumerated, {findings} findings",
        cases - seeds
    );
    println!(
        "document-start rules: {:?}",
        DOCUMENT_START_RULES.lock().unwrap()
    );
}

#[test]
fn finding_spans_on_generated_inputs() {
    let cases = Cell::new(0);
    let findings = Cell::new(0);
    for dialect in Dialect::ALL {
        let mut runner = TestRunner::new(Config {
            failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
                "proptest-regressions/lint_finding_properties.txt",
            ))),
            ..Config::default()
        });
        runner
            .run(&document_strategy(dialect), |source| {
                findings.set(
                    findings.get()
                        + check_finding_spans(dialect, &source).map_err(TestCaseError::fail)?,
                );
                cases.set(cases.get() + 1);
                Ok(())
            })
            .unwrap();
    }
    println!(
        "finding spans: {} generated, {} findings",
        cases.get(),
        findings.get()
    );
    println!(
        "document-start rules: {:?}",
        DOCUMENT_START_RULES.lock().unwrap()
    );
}
