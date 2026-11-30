use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_syntax::{dialect::Dialect, sexpr::SyntaxTree};
use paredit_dev_test_support::lint::run_catalog_fixed;

fn check_fixes(dialect: Dialect, source: &str) -> Result<Vec<&'static str>, String> {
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
