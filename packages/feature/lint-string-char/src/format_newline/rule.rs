//! `format-newline`: a (format t "~%"), which is just (terpri) (write a newline to standard output).
//!

use paredit_core_lint_engine::LintResult;

use crate::format_newline::domain::examine;
use paredit_core_lint_engine::engine::{RuleContext, RuleSink};
use paredit_core_lint_engine::model::{
    Fixability, HeadFilter, NormalizedHead, RuleCategory, RuleFix, RuleMeta, Severity,
};
use paredit_core_lint_engine::rule::LintRule;
use paredit_core_syntax::sexpr::ExpressionView;

pub const META: RuleMeta = RuleMeta::new(
    "format-newline",
    RuleCategory::Suspicious,
    Severity::Warning,
    "a (format t \"~%\"), which is just (terpri) (write a newline to standard output)",
    Fixability::Fixable,
);

const HEADS: [NormalizedHead; 1] = [NormalizedHead::new("format")];

#[derive(Debug)]
pub struct Rule;

pub const RULE: Rule = Rule;

impl LintRule for Rule {
    fn head_filter(&self) -> HeadFilter {
        HeadFilter::Heads(&HEADS)
    }

    fn check(
        &self,
        _context: &RuleContext<'_>,
        view: &ExpressionView,
        sink: &mut RuleSink<'_, '_>,
    ) -> LintResult<()> {
        let mut format_form_count = 0;
        let mut items = Vec::new();
        examine(view, &mut format_form_count, &mut items);
        for item in items {
            let span = item.span;
            let fix = {
                // (format t "~%") is (terpri). The region is `content_span`, not
                // `span`: `span` includes this form's own reader prefixes, so
                // replacing it would delete a backquote the form still needs.
                // The two spans coincide on unprefixed forms.

                RuleFix::single(
                    view.content_span,
                    "(terpri)".to_owned(),
                    "Rewrite (format t \"~%\") as (terpri)".to_owned(),
                )
            };

            sink.report_fixed(
                span,
                "(format t \"~%\") just writes a newline; use (terpri)".to_owned(),
                fix,
            );
        }
        Ok(())
    }
}
