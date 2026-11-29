use std::collections::BTreeMap;

use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_syntax::{dialect::Dialect, sexpr::SyntaxTree};
use paredit_dev_test_support::lint::run_catalog;

fn allowed_dialects(rule: &str) -> &'static [Dialect] {
    use Dialect::{Carp, CommonLisp, EmacsLisp, Racket, Scheme};

    if rule == "scheme-memq-assq-literal-key" {
        &[Scheme]
    } else if rule.starts_with("scheme-") {
        &[Scheme, Racket]
    } else if rule.starts_with("racket-") {
        &[Racket]
    } else if rule.starts_with("carp-") {
        &[Carp]
    } else if rule.starts_with("elisp-") {
        &[EmacsLisp]
    } else {
        &[CommonLisp]
    }
}

const NO_FOREIGN_DIALECT: &[(&str, &str)] = &[];

#[test]
fn rule_seeds_fire_only_in_allowed_dialects() {
    let mut seeds = 0;
    let mut findings = 0;
    let mut foreign_replays = BTreeMap::<String, usize>::new();
    let mut home_findings = BTreeMap::<String, usize>::new();
    super::support::lint_seeds()
        .replay_all(|seed| {
            if !CATALOG.names().any(|name| name == seed.name) {
                return Ok::<_, String>(());
            }
            seeds += 1;
            foreign_replays.entry(seed.name.clone()).or_default();
            home_findings.entry(seed.name.clone()).or_default();
            for dialect in Dialect::ALL {
                if let Err(error) = SyntaxTree::parse_with_dialect(&seed.text, dialect) {
                    if dialect == seed.dialect {
                        return Err(format!(
                            "home dialect {dialect:?} cannot parse {:?}: {error}",
                            seed.name
                        ));
                    }
                    continue;
                }
                if dialect != seed.dialect {
                    *foreign_replays.get_mut(&seed.name).unwrap() += 1;
                }
                for outcome in run_catalog(CATALOG, head_index(), dialect, &seed.text) {
                    let (finding, _) = outcome.into_parts();
                    if finding.rule != seed.name {
                        continue;
                    }
                    findings += 1;
                    if dialect == seed.dialect {
                        *home_findings.get_mut(&seed.name).unwrap() += 1;
                    }
                    if !allowed_dialects(&seed.name).contains(&dialect) {
                        return Err(format!(
                            "{} fired outside its expected dialects for {dialect:?}: {:?}",
                            seed.name, seed.text
                        ));
                    }
                }
            }
            Ok(())
        })
        .unwrap();
    assert!(seeds > 0, "no rule seeds were replayed");
    assert!(findings > 0, "no finding dialect was checked");
    assert!(
        foreign_replays.values().any(|count| *count > 0),
        "no seed was replayed outside its home dialect"
    );
    for (rule, count) in &home_findings {
        assert!(
            *count > 0,
            "{rule} did not fire on any seed in its home dialect"
        );
    }
    for (rule, count) in &foreign_replays {
        let exception = NO_FOREIGN_DIALECT
            .iter()
            .find(|(name, _)| *name == rule.as_str());
        assert!(
            *count > 0 || exception.is_some(),
            "{rule} has no parseable seed outside its home dialect"
        );
        assert!(
            *count == 0 || exception.is_none(),
            "{rule} no longer needs a foreign-dialect exception"
        );
    }
    for (rule, reason) in NO_FOREIGN_DIALECT {
        assert!(!reason.is_empty(), "{rule} needs a reason");
        assert!(
            foreign_replays.contains_key(*rule),
            "stale foreign-dialect exception: {rule}"
        );
    }
}
