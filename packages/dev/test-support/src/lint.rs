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
    use paredit_core_lint_engine::engine::build_head_index;
    use paredit_core_lint_engine::rule::RuleCatalog;
    use paredit_core_syntax::dialect::Dialect;

    let catalog = RuleCatalog::new(entries);
    let index = build_head_index(catalog);
    run_catalog_fixed(catalog, &index, Dialect::CommonLisp, source)
        .into_iter()
        .map(|(finding, fix)| {
            (
                finding.message,
                fix.map_or_else(|| source.to_owned(), |(_, fixed)| fixed),
            )
        })
        .collect()
}

/// A replacement span and its new text.
pub type LintFixEdit = (paredit_core_syntax::sexpr::ByteSpan, String);

/// A fix's replacements and the source produced by applying them.
pub type AppliedLintFix = (Vec<LintFixEdit>, String);

/// Runs a catalogue in a dialect and applies each finding's fix independently.
///
/// # Panics
///
/// Panics if parsing or linting fails, or a fix has invalid or overlapping byte spans.
#[must_use]
pub fn run_catalog_fixed(
    catalog: paredit_core_lint_engine::rule::RuleCatalog,
    index: &paredit_core_lint_engine::engine::HeadIndex,
    dialect: paredit_core_syntax::dialect::Dialect,
    source: &str,
) -> Vec<(
    paredit_core_lint_engine::model::LintFinding,
    Option<AppliedLintFix>,
)> {
    run_catalog(catalog, index, dialect, source)
        .into_iter()
        .map(|outcome| {
            let (finding, fix) = outcome.into_parts();
            let fixed = fix.map(|fix| {
                let edits: Vec<_> = fix
                    .replacements()
                    .map(|edit| (edit.span(), edit.text().to_owned()))
                    .collect();
                let fixed = splice_fix(source, &edits);
                (edits, fixed)
            });
            (finding, fixed)
        })
        .collect()
}

fn splice_fix(source: &str, edits: &[LintFixEdit]) -> String {
    let mut ordered: Vec<_> = edits.iter().collect();
    for (span, _) in &ordered {
        span.validate_against(source).expect("invalid fix span");
    }
    ordered.sort_by_key(|(span, _)| span.start());
    for pair in ordered.windows(2) {
        assert!(
            pair[0].0.end().get() <= pair[1].0.start().get(),
            "overlapping fix spans"
        );
    }
    let mut fixed = source.to_owned();
    for (span, text) in ordered.into_iter().rev() {
        fixed.replace_range(span.as_range(), text);
    }
    fixed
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
    #[should_panic(expected = "overlapping fix spans")]
    fn catalog_fixed_rejects_overlapping_edits() {
        use paredit_core_lint_engine::engine::build_head_index;
        use paredit_core_lint_engine::model::Replacement;
        use paredit_core_lint_engine::rule::RuleCatalog;
        use paredit_core_syntax::dialect::Dialect;
        use paredit_core_syntax::sexpr::{ByteOffset, ByteSpan};

        #[derive(Debug)]
        struct Overlap;
        impl LintRule for Overlap {
            fn head_filter(&self) -> HeadFilter {
                HeadFilter::Heads(&HEADS)
            }

            fn check(
                &self,
                _: &RuleContext<'_>,
                view: &ExpressionView,
                sink: &mut RuleSink<'_, '_>,
            ) -> LintResult {
                let span = |start, end| ByteSpan::new(ByteOffset::new(start), ByteOffset::new(end));
                sink.report_fixed(
                    view.span,
                    "overlap",
                    RuleFix::multi(
                        "overlap",
                        Replacement::new(span(1, 4), "a"),
                        [Replacement::new(span(3, 5), "b")],
                    ),
                );
                Ok(())
            }
        }
        static OVERLAP: Overlap = Overlap;
        static OVERLAP_ENTRIES: [RuleEntry; 1] = [RuleEntry::new(&META, &OVERLAP)];
        let catalog = RuleCatalog::new(&OVERLAP_ENTRIES);
        let index = build_head_index(catalog);
        let _ = run_catalog_fixed(catalog, &index, Dialect::CommonLisp, "(old 1)");
    }

    #[test]
    #[should_panic(expected = "invalid fix span")]
    fn splice_rejects_non_character_boundary() {
        use paredit_core_syntax::sexpr::{ByteOffset, ByteSpan};
        let span = ByteSpan::new(ByteOffset::new(1), ByteOffset::new(2));
        let _ = splice_fix("é", &[(span, "x".to_owned())]);
    }

    #[test]
    fn splice_applies_adjacent_edits_in_source_order() {
        use paredit_core_syntax::sexpr::{ByteOffset, ByteSpan};
        let span = |start, end| ByteSpan::new(ByteOffset::new(start), ByteOffset::new(end));
        let edits = [(span(2, 4), "Y".to_owned()), (span(0, 2), "X".to_owned())];
        assert_eq!(splice_fix("abcd", &edits), "XY");
    }

    #[test]
    fn empty_entries_yield_no_findings() {
        assert!(run_rule_fixed(&[], "(old 1)").is_empty());
    }
}
