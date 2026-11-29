use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_syntax::{dialect::Dialect, sexpr::SyntaxTree};
use paredit_dev_test_support::{lint::run_catalog, lossless};

const FILE_LEVEL_RULES: &[&str] = &["elisp-missing-lexical-binding"];
fn allowed_file_span(rule: &str, source: &str, start: usize, end: usize) -> bool {
    let first_line_end = source.find('\n').unwrap_or(source.len());
    start == 0 && (end == 0 || end == first_line_end) && FILE_LEVEL_RULES.contains(&rule)
}

fn check_finding_spans(dialect: Dialect, source: &str) -> Result<Vec<&'static str>, String> {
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
    let mut checked = Vec::new();
    for outcome in &outcomes {
        let (finding, _) = outcome.clone().into_parts();
        let start = finding.span.start().get();
        let end = finding.span.end().get();
        let is_comment = tree
            .comments()
            .any(|comment| comment.span() == finding.span);
        let is_file_level = allowed_file_span(finding.rule, source, start, end);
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
        checked.push(finding.rule);
    }
    Ok(checked)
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
fn finding_spans() {
    super::support::run_property(
        "proptest-regressions/lint_finding_properties.txt",
        check_finding_spans,
    );
}

#[test]
fn elisp_file_level_findings_cover_regression_inputs() {
    for source in ["a\n; TODO: (fix\n\n", "\na\n", "a ; note\n\n"] {
        let findings = run_catalog(CATALOG, head_index(), Dialect::EmacsLisp, source);
        assert!(
            findings.iter().any(|outcome| {
                let (finding, _) = outcome.clone().into_parts();
                finding.rule == "elisp-missing-lexical-binding"
                    && allowed_file_span(
                        finding.rule,
                        source,
                        finding.span.start().get(),
                        finding.span.end().get(),
                    )
            }),
            "missing file-level finding for {source:?}"
        );
        assert!(
            !check_finding_spans(Dialect::EmacsLisp, source)
                .unwrap()
                .is_empty()
        );
    }
}
