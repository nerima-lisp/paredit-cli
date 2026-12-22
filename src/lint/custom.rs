//! Loading a project's own rules, and making them indistinguishable from the
//! shipped ones everywhere downstream.
//!
//! Two problems stand between a rule read from a file and the report.
//!
//! **Its name is not `'static`.** [`LintFinding::rule`] is a `&'static str`, so
//! that a consumer outside the domain needs no domain types to read a report,
//! and that is worth keeping. A custom rule's name is a `String` read at
//! startup. Interning it — leaking one boxed string per custom rule, once per
//! process — is what lets a custom finding travel through the summary, the
//! gate, the baseline, the suppression scan, the fix map, SARIF, and the
//! GitHub annotations with no second code path anywhere. The alternative is a
//! parallel finding type threaded through nine output modes.
//!
//! The leak is bounded by the rule *file*, not by the input: a run over ten
//! thousand source files with six custom rules leaks six strings.
//!
//! **Its metadata is not in the registry.** `rule_severity`, `rule_category`,
//! and `rule_is_fixable` read the shipped catalogue and answer "error, no
//! category, not fixable" for a name they do not know — which would report
//! every custom finding at the wrong severity. [`RuleMetaResolver`] is the one
//! place that falls back, and the renderers take it instead of calling the
//! catalogue directly.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use paredit_core_cli::CliResult;

use crate::lint::report::{
    RULES, Severity, SeverityOverrides, overridden_rule_severity, rule_category, rule_is_fixable,
};
use paredit_feature_lint_custom::{
    CustomFinding, CustomRule, Ruleset, TestFailure, parse_ruleset, run, run_tests,
};

/// Where a project keeps its own rules when it does not say otherwise.
pub(crate) const DEFAULT_RULE_DIRECTORY: &str = ".paredit/rules";

/// A loaded rule set, with each rule's name interned.
#[derive(Debug, Default)]
pub(crate) struct CustomRules {
    ruleset: Ruleset,
    /// `name -> (interned name, category, severity, fixable)`.
    meta: BTreeMap<String, CustomMeta>,
}

#[derive(Debug, Clone, Copy)]
struct CustomMeta {
    name: &'static str,
    category: &'static str,
    severity: Severity,
    fixable: bool,
}

impl CustomRules {
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.ruleset.is_empty()
    }

    /// The rules, for `--test-rules` and for listing.
    #[must_use]
    pub(crate) const fn ruleset(&self) -> &Ruleset {
        &self.ruleset
    }

    /// Every rule's interned name, for widening the active list.
    pub(crate) fn names(&self) -> impl Iterator<Item = &'static str> + use<'_> {
        self.meta.values().map(|meta| meta.name)
    }

    /// `(name, category, description, severity, fixable)` for each rule, so
    /// `--list-rules` and `--docs` can present them beside the shipped ones.
    pub(crate) fn catalog(
        &self,
    ) -> impl Iterator<Item = (&'static str, &'static str, &str, Severity, bool)> {
        self.ruleset.rules.iter().filter_map(|rule| {
            let meta = self.meta.get(&rule.name)?;
            Some((
                meta.name,
                meta.category,
                rule.description.as_str(),
                meta.severity,
                meta.fixable,
            ))
        })
    }

    /// Every custom finding in one parsed file, as `(rule, span, message,
    /// fix)`, with the rule name interned so it can join a `LintFinding`.
    ///
    /// `dialect` is the file being linted's own dialect — see
    /// [`paredit_feature_lint_custom::pass::run`] for why matching uses it
    /// rather than always reading Common Lisp.
    pub(crate) fn findings(
        &self,
        tree: &paredit_core_syntax::sexpr::SyntaxTree,
        dialect: paredit_core_syntax::dialect::Dialect,
    ) -> Vec<(&'static str, CustomFinding)> {
        run(&self.ruleset, tree, dialect)
            .into_iter()
            .filter_map(|finding| {
                let name = self.meta.get(&finding.rule)?.name;
                Some((name, finding))
            })
            .collect()
    }

    /// How many loaded custom rules a `:dialects` clause puts out of scope
    /// for `dialect` (FR-E12) — the guard's skip count, so a caller can
    /// report "N rule(s) skipped by dialect scope" rather than silently
    /// running fewer rules than the ruleset defines.
    #[must_use]
    pub(crate) fn dialect_skip_count(
        &self,
        dialect: paredit_core_syntax::dialect::Dialect,
    ) -> usize {
        paredit_feature_lint_custom::skipped_by_dialect(&self.ruleset, dialect)
    }

    /// Every custom rule's per-rule wall-clock cost over one file (FR-E5),
    /// kept serial for the same reason the built-in suite's own timing is —
    /// see [`paredit_feature_lint_custom::timed_run`].
    #[must_use]
    pub(crate) fn timed_findings(
        &self,
        tree: &paredit_core_syntax::sexpr::SyntaxTree,
        dialect: paredit_core_syntax::dialect::Dialect,
    ) -> Vec<(String, std::time::Duration)> {
        paredit_feature_lint_custom::timed_run(&self.ruleset, tree, dialect)
    }

    /// Runs the `deftest` clauses, returning the raw failures.
    ///
    /// `--test-rules --output json` renders one JSON object per failure from
    /// this; [`Self::test`] formats the same failures as the text mode's
    /// tab-separated line, so the two can never drift apart.
    #[must_use]
    pub(crate) fn test_failures(&self) -> Vec<TestFailure> {
        run_tests(&self.ruleset)
    }

    /// Runs the `deftest` clauses, returning one line per failure.
    #[must_use]
    pub(crate) fn test(&self) -> Vec<String> {
        self.test_failures()
            .into_iter()
            .map(|failure| {
                format!(
                    "{}\t{}\t{}\texpected {}\tgot {}",
                    failure.rule, failure.clause, failure.input, failure.expected, failure.actual
                )
            })
            .collect()
    }

    /// The full custom rule named `name`, for `--explain` and `--docs`, where
    /// the shipped catalogue's metadata (message, description, note) is
    /// needed and not just what [`Self::catalog`] projects.
    #[must_use]
    pub(crate) fn rule(&self, name: &str) -> Option<&CustomRule> {
        self.ruleset.rules.iter().find(|rule| rule.name == name)
    }
}

/// Loads every `*.lisp` under `directory`, in sorted order.
///
/// Sorted so that two machines reading the same directory produce the same
/// rule order, and therefore the same report order. Directory iteration order
/// is not specified, and a report whose order depends on a filesystem is not
/// reproducible.
fn read_directory(directory: &Path) -> CliResult<Ruleset> {
    let mut paths: Vec<PathBuf> =
        if let Some(root) = &paredit_core_safety::authority::current().root_guard {
            paredit_core_cli::runtime::check_read_path(directory)?;
            let anchored =
                root.open_directory(directory)
                    .map_err(paredit_core_cli::CliError::io(format!(
                        "reading custom rule directory {}",
                        directory.display()
                    )))?;
            anchored
                .entries()
                .map_err(paredit_core_cli::CliError::io(format!(
                    "reading custom rule directory {}",
                    directory.display()
                )))?
                .filter_map(std::result::Result::ok)
                .map(|entry| directory.join(entry.file_name()))
                .collect()
        } else {
            std::fs::read_dir(directory)
                .map_err(paredit_core_cli::CliError::io(format!(
                    "reading custom rule directory {}",
                    directory.display()
                )))?
                .filter_map(std::result::Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension()
                        .is_some_and(|extension| extension == "lisp")
                })
                .collect()
        };
    paths.retain(|path| {
        path.extension()
            .is_some_and(|extension| extension == "lisp")
    });
    paths.sort();

    let mut ruleset = Ruleset::default();
    for path in paths {
        let text = paredit_core_cli::shared::read_text_file_with_limit(&path, u64::MAX - 1)?;
        let parsed = parse_ruleset(&path.display().to_string(), &text).map_err(|error| {
            paredit_core_cli::error::FeatureRefusal::new(
                paredit_core_cli::diagnosis::ErrorCode::InputUnparsable,
                &error,
            )
        })?;
        ruleset.extend(parsed);
    }
    Ok(ruleset)
}

/// Loads the project's rules.
///
/// With no `--custom-rules`, the default directory is used *if it exists* and
/// the run is otherwise unchanged. A rule file that fails to load fails the
/// run: a project that has written a rule and sees a green build has been told
/// the rule passed.
pub(crate) fn load(explicit: Option<&Path>) -> CliResult<CustomRules> {
    let directory = match explicit {
        Some(path) => path.to_path_buf(),
        None => {
            let default = PathBuf::from(DEFAULT_RULE_DIRECTORY);
            if !default.is_dir() {
                return Ok(CustomRules::default());
            }
            default
        }
    };

    let mut ruleset = read_directory(&directory)?;
    // Fragment resolution (FR-E14) must run before `validate`: a `:fix`
    // naming a variable only a `defpattern` fragment binds cannot be checked
    // until the fragment it references is substituted in, and a rule in one
    // file may reference a fragment defined in another.
    ruleset.resolve_fragments().map_err(|error| {
        paredit_core_cli::error::FeatureRefusal::new(
            paredit_core_cli::diagnosis::ErrorCode::InputUnparsable,
            &error,
        )
    })?;
    ruleset.validate(&RULES).map_err(|error| {
        paredit_core_cli::error::FeatureRefusal::new(
            paredit_core_cli::diagnosis::ErrorCode::InputUnparsable,
            &error,
        )
    })?;

    let meta = ruleset
        .rules
        .iter()
        .map(|rule| {
            let interned = intern_name(&rule.name);
            let category: &'static str = rule.category.as_str();
            (
                rule.name.clone(),
                CustomMeta {
                    name: interned,
                    category,
                    severity: rule.severity,
                    fixable: rule.fix.is_some(),
                },
            )
        })
        .collect();

    Ok(CustomRules { ruleset, meta })
}

fn intern_name(name: &str) -> &'static str {
    static NAMES: OnceLock<Mutex<std::collections::HashSet<&'static str>>> = OnceLock::new();
    let mut names = NAMES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(existing) = names.get(name) {
        return existing;
    }
    let name = Box::leak(name.to_owned().into_boxed_str());
    names.insert(name);
    name
}

/// Answers a rule's category, severity, and fixability for *any* rule name,
/// shipped or custom, under the run's `--deny`/`--warn` re-ranking.
///
/// The renderers take this rather than calling the catalogue, which is the one
/// change that makes a custom finding render identically to a shipped one in
/// every output mode.
#[derive(Debug)]
pub(crate) struct RuleMetaResolver<'a> {
    overrides: &'a SeverityOverrides,
    custom: &'a CustomRules,
}

impl<'a> RuleMetaResolver<'a> {
    #[must_use]
    pub(crate) const fn new(overrides: &'a SeverityOverrides, custom: &'a CustomRules) -> Self {
        Self { overrides, custom }
    }

    #[must_use]
    pub(crate) fn severity(&self, rule: &str) -> Severity {
        // A `--deny`/`--warn` (or `lint.deny`/`lint.warn`) naming a custom rule
        // is resolved against the run's overrides the same way a shipped rule
        // is: the override wins when the run recorded one, and the rule's own
        // declared severity is the answer only when it did not.
        self.custom.meta.get(rule).map_or_else(
            || overridden_rule_severity(self.overrides, rule),
            |meta| self.overrides.override_of(rule).unwrap_or(meta.severity),
        )
    }

    #[must_use]
    pub(crate) fn category(&self, rule: &str) -> Option<&'static str> {
        rule_category(rule).or_else(|| self.custom.meta.get(rule).map(|meta| meta.category))
    }

    #[must_use]
    pub(crate) fn is_fixable(&self, rule: &str) -> bool {
        self.custom
            .meta
            .get(rule)
            .map_or_else(|| rule_is_fixable(rule), |meta| meta.fixable)
    }

    #[must_use]
    pub(crate) const fn overrides(&self) -> &'a SeverityOverrides {
        self.overrides
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a loaded set from source text, without touching the filesystem.
    fn loaded(text: &str) -> CustomRules {
        let ruleset = parse_ruleset("rules.lisp", text).expect("readable");
        let meta = ruleset
            .rules
            .iter()
            .map(|rule| {
                (
                    rule.name.clone(),
                    CustomMeta {
                        name: Box::leak(rule.name.clone().into_boxed_str()),
                        category: rule.category.as_str(),
                        severity: rule.severity,
                        fixable: rule.fix.is_some(),
                    },
                )
            })
            .collect();
        CustomRules { ruleset, meta }
    }

    #[test]
    fn a_custom_rule_resolves_to_its_own_metadata() {
        let custom = loaded(
            r#"(defrule house-style :category naming :severity error
                 :pattern (print ?x) :message "no print" :fix (princ ?x))"#,
        );
        let overrides = SeverityOverrides::new();
        let resolver = RuleMetaResolver::new(&overrides, &custom);

        assert_eq!(resolver.severity("house-style"), Severity::Error);
        assert_eq!(resolver.category("house-style"), Some("naming"));
        assert!(resolver.is_fixable("house-style"));
    }

    #[test]
    fn a_shipped_rule_still_resolves_through_the_catalogue() {
        let custom = CustomRules::default();
        let overrides = SeverityOverrides::new();
        let resolver = RuleMetaResolver::new(&overrides, &custom);

        assert_eq!(resolver.severity("redundant-quote"), Severity::Warning);
        assert_eq!(resolver.category("redundant-quote"), Some("suspicious"));
        assert!(resolver.is_fixable("redundant-quote"));
        assert!(!resolver.is_fixable("if-arity"));
    }

    #[test]
    fn a_deny_still_re_ranks_a_shipped_rule_through_the_resolver() {
        let custom = CustomRules::default();
        let mut overrides = SeverityOverrides::new();
        crate::lint::report::apply_severity_override(
            &mut overrides,
            "redundant-quote",
            Severity::Error,
            &[],
        )
        .expect("known rule");
        let resolver = RuleMetaResolver::new(&overrides, &custom);
        assert_eq!(resolver.severity("redundant-quote"), Severity::Error);
    }

    /// FR-E16: `lint.deny`/`--deny` naming a *custom* rule re-ranks it through
    /// the resolver exactly the way it re-ranks a shipped one — the whole
    /// point of extending the four `lint.*` selection keys to recognise a
    /// loaded ruleset's own names.
    #[test]
    fn a_deny_re_ranks_a_custom_rule_through_the_resolver_too() {
        let custom = loaded(
            r#"(defrule my-custom-rule :severity warning
                 :pattern (print ?x) :message "no print")"#,
        );
        assert_eq!(
            RuleMetaResolver::new(&SeverityOverrides::new(), &custom).severity("my-custom-rule"),
            Severity::Warning
        );

        let mut overrides = SeverityOverrides::new();
        crate::lint::report::apply_severity_override(
            &mut overrides,
            "my-custom-rule",
            Severity::Error,
            &["my-custom-rule"],
        )
        .expect("known custom rule");
        let resolver = RuleMetaResolver::new(&overrides, &custom);
        assert_eq!(resolver.severity("my-custom-rule"), Severity::Error);
    }

    #[test]
    fn findings_carry_the_interned_name() {
        let custom = loaded(r#"(defrule no-print :pattern (print ?x) :message "m")"#);
        let source = "(print 1)";
        let tree = paredit_core_syntax::sexpr::SyntaxTree::parse(source).expect("parse");
        let found = custom.findings(&tree, paredit_core_syntax::dialect::Dialect::CommonLisp);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "no-print");
        assert_eq!(found[0].1.message, "m");
    }

    #[test]
    fn the_catalog_lists_each_rule_once() {
        let custom = loaded(
            r#"(defrule a :pattern (f) :message "m")
               (defrule b :pattern (g) :message "m" :fix (h))"#,
        );
        let listed: Vec<(&str, bool)> = custom
            .catalog()
            .map(|(name, _, _, _, fixable)| (name, fixable))
            .collect();
        assert_eq!(listed, vec![("a", false), ("b", true)]);
    }

    #[test]
    fn the_harness_reports_one_line_per_failure() {
        let custom = loaded(
            r#"(defrule r :pattern (print ?x) :message "m")
               (deftest r (:matches "(princ 1)"))"#,
        );
        let failures = custom.test();
        assert_eq!(
            failures,
            vec!["r\t:matches\t(princ 1)\texpected a finding\tgot none"]
        );
    }

    #[test]
    fn an_empty_set_is_empty() {
        assert!(CustomRules::default().is_empty());
        assert!(CustomRules::default().test().is_empty());
    }
}
