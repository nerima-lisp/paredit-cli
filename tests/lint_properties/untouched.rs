use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_syntax::dialect::Dialect;
use paredit_dev_test_support::lint::run_catalog;

const KNOWN_OUTSIDE_EDITS: &[(&str, &str)] = &[(
    "leftover-break-call",
    "removes whitespace after the finding together with the break form",
)];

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
