use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_syntax::{dialect::Dialect, sexpr::ByteSpan};
use paredit_dev_test_support::lint::run_catalog;

const KNOWN_OUTSIDE_EDITS: &[(&str, &str)] = &[(
    "leftover-break-call",
    "removes whitespace after the finding together with the break form",
)];

fn outside_is_whitespace(source: &str, finding: ByteSpan, edit: ByteSpan) -> bool {
    if finding.validate_against(source).is_err() || edit.validate_against(source).is_err() {
        return false;
    }
    let before = edit.start().get()..edit.end().get().min(finding.start().get());
    let after = edit.start().get().max(finding.end().get())..edit.end().get();
    (before.start >= before.end || source[before].chars().all(char::is_whitespace))
        && (after.start >= after.end || source[after].chars().all(char::is_whitespace))
}

fn check_edit_spans(
    dialect: Dialect,
    source: &str,
    seen: &mut std::collections::BTreeSet<&'static str>,
) -> Result<Vec<&'static str>, String> {
    let mut checked = Vec::new();
    for outcome in run_catalog(CATALOG, head_index(), dialect, source) {
        let (finding, fix) = outcome.into_parts();
        let Some(fix) = fix else { continue };
        for edit in fix.replacements() {
            if !finding.span.contains_span(edit.span()) {
                if KNOWN_OUTSIDE_EDITS
                    .iter()
                    .any(|(rule, _)| *rule == finding.rule)
                    && outside_is_whitespace(source, finding.span, edit.span())
                {
                    seen.insert(finding.rule);
                } else {
                    return Err(format!(
                        "{} edit {:?} is outside finding {:?} in {dialect:?}: {source:?}",
                        finding.rule,
                        edit.span(),
                        finding.span
                    ));
                }
            }
        }
        checked.push(finding.rule);
    }
    Ok(checked)
}

#[test]
fn edit_spans_within_findings() {
    let mut seen = std::collections::BTreeSet::new();
    super::support::run_property(
        "proptest-regressions/lint_untouched_properties.txt",
        |dialect, source| check_edit_spans(dialect, source, &mut seen),
    );
    for (rule, reason) in KNOWN_OUTSIDE_EDITS {
        assert!(
            seen.contains(rule),
            "known violation not observed: {rule} ({reason})"
        );
    }
}

#[test]
fn known_violation_only_allows_whitespace_outside_the_finding() {
    use paredit_core_syntax::sexpr::ByteOffset;

    let source = "x (break) \n y";
    let span = |start, end| ByteSpan::new(ByteOffset::new(start), ByteOffset::new(end));
    let finding = span(2, 9);
    assert!(outside_is_whitespace(source, finding, span(1, 12)));
    assert!(!outside_is_whitespace(source, finding, span(0, 12)));
    assert!(!outside_is_whitespace(source, finding, span(2, 13)));
    assert!(!outside_is_whitespace(source, finding, span(2, 14)));
}
