use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_syntax::{dialect::Dialect, sexpr::SyntaxTree};
use paredit_dev_test_support::lint::{run_catalog, run_catalog_fixed};

fn check_fixes(dialect: Dialect, source: &str) -> Result<Vec<&'static str>, String> {
    for outcome in run_catalog(CATALOG, head_index(), dialect, source) {
        let (finding, fix) = outcome.into_parts();
        let Some(fix) = fix else { continue };
        let mut edits: Vec<_> = fix.replacements().collect();
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.span().start().get()));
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
            previous = start;
        }
    }

    let mut checked = Vec::new();
    for (finding, fix) in run_catalog_fixed(CATALOG, head_index(), dialect, source) {
        let Some((_, fixed)) = fix else { continue };
        SyntaxTree::parse_with_dialect(&fixed, dialect).map_err(|error| {
            format!(
                "{} made {dialect:?} input {source:?} unparseable: {fixed:?}: {error}",
                finding.rule
            )
        })?;
        checked.push(finding.rule);
    }
    Ok(checked)
}

#[test]
fn fixed_inputs_parse() {
    super::support::run_property(
        "proptest-regressions/lint_fix_parse_properties.txt",
        check_fixes,
    );
}
