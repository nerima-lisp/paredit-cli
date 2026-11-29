//! Helpers for testing lint rules through the real engine.

use paredit_core_syntax::sexpr::SyntaxTree;

/// Runs one rule end to end through the real lint engine and returns, per
/// finding, its message and the source that applying its fix produces.
///
/// A domain test cannot see either of the two things that actually broke these
/// rules on real code. It cannot catch a wrong [`HeadFilter::Heads`] list: a
/// rule that declares the wrong head compiles, passes every domain test, and is
/// never invoked. And it cannot catch a fix whose *span* is wrong, because the
/// domain never applies one: a replacement region that starts one byte early
/// deletes the form's reader prefix, and every assertion about spans and counts
/// still passes. Only the spliced source shows it. So this returns the
/// rewritten text, not just the finding.
///
/// [`HeadFilter::Heads`]: paredit_core_lint_engine::model::HeadFilter::Heads
///
/// # Panics
///
/// Panics if `source` does not parse or the lint pass fails; either is a defect
/// in the test's input, not a result to assert on.
#[must_use]
pub fn run_rule_fixed(
    entries: &'static [paredit_core_lint_engine::rule::RuleEntry],
    source: &str,
) -> Vec<(String, String)> {
    use paredit_core_lint_engine::engine::{build_head_index, collect_lint_outcomes};
    use paredit_core_lint_engine::policy::RuleSelection;
    use paredit_core_lint_engine::rule::RuleCatalog;
    use paredit_core_syntax::dialect::Dialect;

    let catalog = RuleCatalog::new(entries);
    let index = build_head_index(catalog);
    let tree = SyntaxTree::parse_with_dialect(source, Dialect::CommonLisp).expect("parse");
    collect_lint_outcomes(
        catalog,
        &index,
        std::path::Path::new("app.lisp"),
        Dialect::CommonLisp,
        &tree,
        source,
        RuleSelection::All,
    )
    .expect("lint pass")
    .into_iter()
    .map(|outcome| {
        let (finding, fix) = outcome.into_parts();
        let mut fixed = source.to_owned();
        if let Some(fix) = fix {
            // Highest offset first, so an earlier edit's span stays valid.
            let mut edits: Vec<_> = fix.replacements().collect();
            edits.sort_by_key(|edit| std::cmp::Reverse(edit.span().start().get()));
            for edit in edits {
                fixed.replace_range(
                    edit.span().start().get()..edit.span().end().get(),
                    edit.text(),
                );
            }
        }
        (finding.message, fixed)
    })
    .collect()
}

/// Runs a catalogue through the engine in the chosen dialect, retaining the
/// original findings and fix spans for property tests. The index must be built
/// from the same catalogue and can be reused across generated inputs.
///
/// # Panics
///
/// Panics if the source cannot be parsed or the lint pass fails.
#[must_use]
pub fn run_catalog(
    catalog: paredit_core_lint_engine::rule::RuleCatalog,
    index: &paredit_core_lint_engine::engine::HeadIndex,
    dialect: paredit_core_syntax::dialect::Dialect,
    source: &str,
) -> Vec<paredit_core_lint_engine::model::LintOutcome> {
    use paredit_core_lint_engine::engine::collect_lint_outcomes;
    use paredit_core_lint_engine::policy::RuleSelection;

    let tree = SyntaxTree::parse_with_dialect(source, dialect).expect("parse");
    collect_lint_outcomes(
        catalog,
        index,
        std::path::Path::new("app.lisp"),
        dialect,
        &tree,
        source,
        RuleSelection::All,
    )
    .expect("lint pass")
}

/// Builds the shared lint corpus from named golden examples and rule fixtures.
#[must_use]
pub fn lint_corpus(
    catalog: paredit_core_lint_engine::rule::RuleCatalog,
    broad: &str,
    emacs: &str,
) -> crate::seeds::SeedCorpus {
    use paredit_core_syntax::dialect::Dialect;
    let mut corpus = crate::seeds::SeedCorpus::builtin()
        .with(Dialect::CommonLisp, "lint-golden-common-lisp", broad)
        .with(Dialect::EmacsLisp, "lint-golden-emacs-lisp", emacs);
    for line in broad.lines() {
        let Some((source, label)) = line.rsplit_once(';') else {
            continue;
        };
        let source = source.trim();
        let Some(rule) = label.split_whitespace().next() else {
            continue;
        };
        if source.is_empty() || !catalog.names().any(|name| name == rule) {
            continue;
        }
        corpus = corpus.with(Dialect::CommonLisp, rule, source);
    }
    for (dialect, rule, source) in [
        (
            Dialect::CommonLisp,
            "unnecessary-copy",
            "(length (copy-list xs))",
        ),
        (
            Dialect::CommonLisp,
            "copy-before-destructive",
            "(nreverse (copy-list xs))",
        ),
        (Dialect::CommonLisp, "ascii-code-char", "(code-char 65)"),
        (
            Dialect::CommonLisp,
            "leftover-break-call",
            "(defun f ()\n  (break)\n  (+ 1 2))",
        ),
        (Dialect::EmacsLisp, "elisp-quoted-lambda", "'(lambda (n) n)"),
        (
            Dialect::Scheme,
            "scheme-begin-single-form",
            "(begin (display x))",
        ),
        (
            Dialect::Scheme,
            "scheme-let-star-independent-bindings",
            "(let* ((x 1) (y 2)) (+ x y))",
        ),
        (
            Dialect::Scheme,
            "scheme-memq-assq-literal-key",
            "(memq 101 '(100 101 102))",
        ),
        (
            Dialect::Scheme,
            "scheme-named-let-never-recurs",
            "(let loop ((i 0)) (display i))",
        ),
        (
            Dialect::Racket,
            "racket-begin0-single-form",
            "(begin0 (compute))",
        ),
        (
            Dialect::Racket,
            "racket-case-lambda-single-clause",
            "(case-lambda [(x) (* x 2)])",
        ),
        (
            Dialect::Carp,
            "carp-deprecated-thread-macro",
            "(=> state (update-pos) (draw))",
        ),
    ] {
        corpus = corpus.with(dialect, rule, source);
    }
    corpus
}

#[cfg(test)]
mod tests {
    use super::*;
    use paredit_core_lint_engine::engine::{RuleContext, RuleSink};
    use paredit_core_lint_engine::error::LintResult;
    use paredit_core_lint_engine::model::{
        Fixability, HeadFilter, NormalizedHead, RuleCategory, RuleFix, RuleMeta, Severity,
    };
    use paredit_core_lint_engine::rule::{LintRule, RuleEntry};
    use paredit_core_syntax::sexpr::ExpressionView;

    /// Rewrites every `(old ...)` form to the symbol `new`.
    #[derive(Debug)]
    struct RenameOld;

    static HEADS: [NormalizedHead; 1] = [NormalizedHead::new("old")];

    impl LintRule for RenameOld {
        fn head_filter(&self) -> HeadFilter {
            HeadFilter::Heads(&HEADS)
        }

        fn check(
            &self,
            _: &RuleContext<'_>,
            view: &ExpressionView,
            sink: &mut RuleSink<'_, '_>,
        ) -> LintResult {
            sink.report_fixed(
                view.content_span,
                "old form",
                RuleFix::single(view.content_span, "new", "replace with new"),
            );
            Ok(())
        }
    }

    static RULE: RenameOld = RenameOld;
    static META: RuleMeta = RuleMeta::new(
        "rename-old",
        RuleCategory::Suspicious,
        Severity::Warning,
        "rewrites old forms to new",
        Fixability::Fixable,
    );
    static ENTRIES: [RuleEntry; 1] = [RuleEntry::new(&META, &RULE)];

    #[test]
    fn returns_message_and_spliced_source_per_finding() {
        let results = run_rule_fixed(&ENTRIES, "(keep) (old 1) (old 2)");
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|(message, _)| message == "old form"));
        let sources: Vec<&str> = results.iter().map(|(_, fixed)| fixed.as_str()).collect();
        assert!(sources.contains(&"(keep) new (old 2)"), "{sources:?}");
        assert!(sources.contains(&"(keep) (old 1) new"), "{sources:?}");
    }

    #[test]
    fn catalog_preserves_fixes_and_respects_dialect_scope() {
        use paredit_core_lint_engine::engine::build_head_index;
        use paredit_core_lint_engine::rule::RuleCatalog;
        use paredit_core_syntax::dialect::Dialect;

        let catalog = RuleCatalog::new(&ENTRIES);
        let index = build_head_index(catalog);
        let outcomes = run_catalog(catalog, &index, Dialect::CommonLisp, "(keep) (old 1)");
        assert_eq!(outcomes.len(), 1);
        let (finding, fix) = outcomes.into_iter().next().unwrap().into_parts();
        assert_eq!(finding.message, "old form");
        let fix = fix.expect("fix");
        let replacements: Vec<_> = fix.replacements().collect();
        assert_eq!(replacements.len(), 1);
        assert_eq!(replacements[0].span().start().get(), 7);
        assert_eq!(replacements[0].span().end().get(), 14);
        assert_eq!(replacements[0].text(), "new");
        assert!(run_catalog(catalog, &index, Dialect::Scheme, "(keep) (old 1)").is_empty());
    }

    #[test]
    fn empty_entries_yield_no_findings() {
        assert!(run_rule_fixed(&[], "(old 1)").is_empty());
    }
}
