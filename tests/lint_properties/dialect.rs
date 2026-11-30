use std::collections::BTreeMap;

use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_syntax::{dialect::Dialect, sexpr::SyntaxTree};
use paredit_dev_test_support::lint::run_catalog;

fn allowed_dialects(rule: &str) -> &'static [Dialect] {
    use Dialect::{Carp, Clojure, CommonLisp, EmacsLisp, Fennel, Hy, Janet, Lfe, Racket, Scheme};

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
    } else if rule.starts_with("fennel-") {
        &[Fennel]
    } else if rule.starts_with("janet-") {
        &[Janet]
    } else if rule.starts_with("hy-") {
        &[Hy]
    } else if rule.starts_with("lfe-") {
        &[Lfe]
    } else if rule.starts_with("clojure-") {
        &[Clojure]
    } else {
        &[CommonLisp]
    }
}

// Raise this floor when the corpus reaches more rules.
const MIN_RULES_WITH_SEEDS: usize = 146;

#[test]
fn rule_seeds_fire_only_in_allowed_dialects() {
    let mut seeds = 0;
    let mut findings = 0;
    let mut foreign_replays = BTreeMap::<String, usize>::new();
    let mut home_findings = BTreeMap::<String, usize>::new();
    let mut allowed_replays = BTreeMap::<String, [usize; 11]>::new();
    let mut allowed_findings = BTreeMap::<String, [usize; 11]>::new();
    super::support::lint_seeds()
        .replay_all(|seed| {
            if !CATALOG.names().any(|name| name == seed.name) {
                return Ok::<_, String>(());
            }
            seeds += 1;
            foreign_replays.entry(seed.name.clone()).or_default();
            home_findings.entry(seed.name.clone()).or_default();
            allowed_replays.entry(seed.name.clone()).or_default();
            allowed_findings.entry(seed.name.clone()).or_default();
            for (index, dialect) in Dialect::ALL.into_iter().enumerate() {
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
                if allowed_dialects(&seed.name).contains(&dialect) {
                    allowed_replays.get_mut(&seed.name).unwrap()[index] += 1;
                }
                for outcome in run_catalog(CATALOG, head_index(), dialect, &seed.text) {
                    let (finding, _) = outcome.into_parts();
                    if finding.rule != seed.name {
                        continue;
                    }
                    findings += 1;
                    if allowed_dialects(&seed.name).contains(&dialect) {
                        allowed_findings.get_mut(&seed.name).unwrap()[index] += 1;
                    }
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
        assert!(
            *count > 0,
            "{rule} has no parseable seed outside its home dialect"
        );
    }
    for (rule, replays) in &allowed_replays {
        let findings = &allowed_findings[rule];
        for (index, dialect) in Dialect::ALL.into_iter().enumerate() {
            assert!(
                replays[index] == 0 || findings[index] > 0,
                "{rule} did not fire in allowed dialect {dialect:?} despite a parseable seed"
            );
        }
    }
    assert!(
        home_findings.len() >= MIN_RULES_WITH_SEEDS,
        "only {} rules had a seed and were checked; expected at least {MIN_RULES_WITH_SEEDS}",
        home_findings.len()
    );
}
