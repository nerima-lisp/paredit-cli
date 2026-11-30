//! Which nodes the head dispatch treats as calls, around vector literals.
//!
//! `#(car x)` is a vector in Common Lisp, Scheme, Racket and Emacs Lisp: its
//! first element is not an operator and none of its elements is evaluated. The
//! dispatch reads a node's head with `list_head`, which sees only a paren list,
//! so without a dialect-aware answer it hands the vector to every rule
//! registered for `car`, and a rule rewrites data as if it were code.
//!
//! Two layers of evidence. The table pins the shapes that decide the design,
//! each with the reason it comes out the way it does. The exhaustive check
//! compares the real dispatch with a reference model over every small
//! S-expression built from the same pieces, so a shape nobody listed still
//! gets an answer.

use paredit_core_lint_engine::engine::{
    RuleContext, RuleSink, build_head_index, collect_lint_outcomes,
};
use paredit_core_lint_engine::error::LintResult;
use paredit_core_lint_engine::model::{
    Fixability, HeadFilter, NormalizedHead, RuleCategory, RuleMeta, Severity,
};
use paredit_core_lint_engine::policy::{RuleDialectScope, RuleSelection};
use paredit_core_lint_engine::rule::{LintRule, RuleCatalog, RuleEntry};
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{ExpressionView, ReaderPrefix, SyntaxTree};
use paredit_core_syntax::view_query::{is_paren_list, list_head};
use paredit_dev_test_support::enumerate::{Lexicon, count_sexprs, enumerate_sexprs};

/// Reports every node the dispatch hands it for the head `car`.
#[derive(Debug)]
struct CarProbe;

static HEADS: [NormalizedHead; 1] = [NormalizedHead::new("car")];

impl LintRule for CarProbe {
    fn head_filter(&self) -> HeadFilter {
        HeadFilter::Heads(&HEADS)
    }

    fn dialect_scope(&self) -> RuleDialectScope {
        RuleDialectScope::new(&[
            Dialect::CommonLisp,
            Dialect::EmacsLisp,
            Dialect::Scheme,
            Dialect::Racket,
            Dialect::Clojure,
        ])
    }

    fn check(
        &self,
        _: &RuleContext<'_>,
        view: &ExpressionView,
        sink: &mut RuleSink<'_, '_>,
    ) -> LintResult {
        sink.report(view.span, "dispatched as a call");
        Ok(())
    }
}

static PROBE: CarProbe = CarProbe;
static META: RuleMeta = RuleMeta::new(
    "car-probe",
    RuleCategory::Suspicious,
    Severity::Warning,
    "records which nodes the dispatch treats as calls to car",
    Fixability::ReportOnly,
);
static ENTRIES: [RuleEntry; 1] = [RuleEntry::new(&META, &PROBE)];

type Span = (usize, usize);

/// The span of every node the real dispatch handed the probe, in source order.
fn dispatched(dialect: Dialect, source: &str) -> Vec<Span> {
    let catalog = RuleCatalog::new(&ENTRIES);
    let index = build_head_index(catalog);
    let tree = SyntaxTree::parse_with_dialect(source, dialect).expect("parse");
    let mut spans: Vec<Span> = collect_lint_outcomes(
        catalog,
        &index,
        std::path::Path::new("probe"),
        dialect,
        &tree,
        source,
        RuleSelection::All,
    )
    .expect("lint pass")
    .into_iter()
    .map(|outcome| {
        let (finding, _) = outcome.into_parts();
        (finding.span.start().get(), finding.span.end().get())
    })
    .collect();
    spans.sort_unstable();
    spans
}

fn texts(source: &str, spans: &[Span]) -> Vec<String> {
    spans
        .iter()
        .map(|&(start, end)| source[start..end].to_owned())
        .collect()
}

#[test]
fn table_of_decisive_shapes() {
    use Dialect::{Clojure, CommonLisp, EmacsLisp, Racket, Scheme};
    let cases: &[(Dialect, &str, &[&str])] = &[
        // A call is still a call.
        (CommonLisp, "(car x)", &["(car x)"]),
        // The vector is data, so its first element is not an operator.
        (CommonLisp, "#(car x)", &[]),
        // A list inside a vector is an element, not a call.
        (CommonLisp, "#((car x))", &[]),
        (CommonLisp, "#(1 (car x))", &[]),
        (CommonLisp, "#(#((car x)))", &[]),
        // Only the outer list is a call; the vector it holds is not.
        (CommonLisp, "(car #(car x))", &["(car #(car x))"]),
        // A quote does not change what a vector is.
        (CommonLisp, "'#(car x)", &[]),
        // Under a backquote a comma returns to code, even inside a vector.
        (CommonLisp, "`#(a ,(car x))", &[",(car x)"]),
        (CommonLisp, "`(a #(,(car x)))", &[",(car x)"]),
        // A backquote written inside a vector is part of the datum, so the
        // comma under it returns to the vector's data, not to code.
        (CommonLisp, "#(`(a ,(car x)))", &[]),
        // `#.` evaluates at read time wherever it stands.
        (CommonLisp, "#(#.(car x))", &["#.(car x)"]),
        // The same data/code split in the other vector dialects.
        (Scheme, "#(car x)", &[]),
        (Scheme, "#((car x))", &[]),
        (Racket, "#(car x)", &[]),
        (EmacsLisp, "#(car x)", &[]),
        // Clojure reads `#(` as a function literal, whose list is a call.
        (Clojure, "#(car x)", &["#(car x)"]),
    ];
    for (dialect, source, expected) in cases {
        assert_eq!(
            texts(source, &dispatched(*dialect, source)),
            *expected,
            "{dialect:?}: {source}"
        );
    }
}

/// What the reader says is code, restated as a recursion over the parsed tree.
///
/// The engine walks iteratively and carries a small state per node; this walks
/// recursively and passes the state as arguments, so the two share a rule
/// but not a mechanism.
#[derive(Clone, Copy)]
struct Reading {
    /// Unclosed backquotes above the node.
    backquotes: usize,
    /// Inside a vector literal that no backquote above it reaches into.
    in_vector_datum: bool,
}

const fn vectors_are_data(dialect: Dialect) -> bool {
    matches!(
        dialect,
        Dialect::CommonLisp | Dialect::EmacsLisp | Dialect::Scheme | Dialect::Racket
    )
}

fn model(dialect: Dialect, view: &ExpressionView, mut reading: Reading, out: &mut Vec<Span>) {
    for prefix in &view.reader_prefixes {
        match prefix {
            ReaderPrefix::Quasiquote => reading.backquotes += 1,
            ReaderPrefix::Unquote | ReaderPrefix::UnquoteSplicing => {
                reading.backquotes = reading.backquotes.saturating_sub(1);
            }
            ReaderPrefix::ReadEval => reading.in_vector_datum = false,
            _ => {}
        }
    }
    let is_vector = vectors_are_data(dialect)
        && is_paren_list(view)
        && view.reader_prefixes.contains(&ReaderPrefix::HashLiteral);
    if list_head(view) == Some("car") && !is_vector && !reading.in_vector_datum {
        out.push((view.span.start().get(), view.span.end().get()));
    }
    if is_vector && reading.backquotes == 0 {
        reading.in_vector_datum = true;
    }
    for child in &view.children {
        model(dialect, child, reading, out);
    }
}

fn expected(dialect: Dialect, source: &str) -> Vec<Span> {
    let tree = SyntaxTree::parse_with_dialect(source, dialect).expect("parse");
    let start = Reading {
        backquotes: 0,
        in_vector_datum: false,
    };
    let mut spans = Vec::new();
    for form in &tree.root_view().children {
        model(dialect, form, start, &mut spans);
    }
    spans.sort_unstable();
    spans
}

/// Every text up to `max_nodes` nodes over `lexicon` must dispatch exactly the
/// calls the model names. The count of texts checked is compared with the
/// enumerator's own count, so an enumeration that yields nothing cannot pass.
fn check_every_text(dialect: Dialect, lexicon: &Lexicon, max_nodes: usize) {
    let mut checked = 0;
    for source in enumerate_sexprs(lexicon, max_nodes) {
        assert_eq!(
            dispatched(dialect, &source),
            expected(dialect, &source),
            "{dialect:?}: {source}"
        );
        checked += 1;
    }
    assert_eq!(checked, count_sexprs(lexicon, max_nodes), "{dialect:?}");
    assert!(checked > 1_000, "{dialect:?}: only {checked} texts");
}

fn lexicon(prefixes: &[&str], delimiters: &[(&str, &str)]) -> Lexicon {
    Lexicon::new(
        vec!["car".to_owned(), "x".to_owned()],
        prefixes.iter().map(ToString::to_string).collect(),
        delimiters
            .iter()
            .map(|(open, close)| ((*open).to_owned(), (*close).to_owned()))
            .collect(),
    )
    .with_max_prefix_chain(1)
}

/// Enough nodes for `#(,(car x))`; the table covers the deeper shapes.
const MAX_NODES: usize = 4;

const PLAIN_AND_VECTOR: &[(&str, &str)] = &[("(", ")"), ("#(", ")")];

#[test]
fn common_lisp_matches_the_model_on_every_small_text() {
    let lexicon = lexicon(&["'", "`", ",", "#."], PLAIN_AND_VECTOR);
    check_every_text(Dialect::CommonLisp, &lexicon, MAX_NODES);
}

#[test]
fn scheme_family_and_emacs_lisp_match_the_model_on_every_small_text() {
    let lexicon = lexicon(&["'", "`", ","], PLAIN_AND_VECTOR);
    for dialect in [Dialect::Scheme, Dialect::Racket, Dialect::EmacsLisp] {
        check_every_text(dialect, &lexicon, MAX_NODES);
    }
}

#[test]
fn clojure_function_literal_is_still_a_call_on_every_small_text() {
    let lexicon = lexicon(&["'", "`", "~"], PLAIN_AND_VECTOR);
    check_every_text(Dialect::Clojure, &lexicon, MAX_NODES);
}
