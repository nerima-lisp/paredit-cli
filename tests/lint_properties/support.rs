use paredit_cli::lint::CATALOG;
use paredit_core_syntax::dialect::Dialect;
use paredit_dev_test_support::seeds::SeedCorpus;

pub(super) fn lint_seeds() -> SeedCorpus {
    let broad = include_str!("../fixtures/lint_golden/broad.lisp");
    let emacs = include_str!("../fixtures/lint_golden/emacs-lisp.el");
    let mut corpus = SeedCorpus::builtin()
        .with(
            Dialect::CommonLisp,
            "fixpoint-regression",
            "(,.\" \")\n(* a)\n",
        )
        .with(Dialect::CommonLisp, "lint-golden-common-lisp", broad)
        .with(Dialect::EmacsLisp, "lint-golden-emacs-lisp", emacs);
    for line in broad
        .lines()
        .filter(|line| !line.trim_start().starts_with(';'))
    {
        let Some((source, label)) = line.rsplit_once(';') else {
            continue;
        };
        let source = source.trim();
        if source.is_empty() {
            continue;
        }
        let rule = label.split_whitespace().next().expect("golden rule label");
        assert!(
            CATALOG.names().any(|name| name == rule),
            "unknown golden rule: {rule}"
        );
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
        (
            Dialect::CommonLisp,
            "leftover-break-call",
            "(defun f ()\n  (break 'x)\n  (+ 1 2))",
        ),
        (Dialect::EmacsLisp, "elisp-quoted-lambda", "'(lambda (n) n)"),
        (
            Dialect::Scheme,
            "scheme-begin-single-form",
            "(begin (display x))",
        ),
        (Dialect::Scheme, "scheme-begin-single-form", "(begin 'x)"),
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
        (Dialect::Racket, "racket-begin0-single-form", "(begin0 'x)"),
        (
            Dialect::Racket,
            "racket-case-lambda-single-clause",
            "(case-lambda [(x) (* x 2)])",
        ),
        (
            Dialect::Racket,
            "racket-case-lambda-single-clause",
            "(case-lambda [(x) 'value])",
        ),
        (
            Dialect::Carp,
            "carp-deprecated-thread-macro",
            "(=> state (update-pos) (draw))",
        ),
    ] {
        assert!(
            CATALOG.names().any(|name| name == rule),
            "unknown seed rule: {rule}"
        );
        corpus = corpus.with(dialect, rule, source);
    }
    corpus
}

fn rule_heads() -> Vec<String> {
    use paredit_core_lint_engine::model::HeadFilter;
    let mut heads = std::collections::BTreeSet::new();
    for entry in CATALOG.entries() {
        if let HeadFilter::Heads(values) = entry.rule().head_filter() {
            heads.extend(values.iter().map(|head| head.as_str().to_owned()));
        }
    }
    assert!(!heads.is_empty(), "no catalogue heads");
    heads.into_iter().collect()
}

pub(super) fn run_property(
    regression: &'static str,
    check: impl FnMut(Dialect, &str) -> Result<Vec<&'static str>, String>,
) {
    run(regression, check, true, None);
}

pub(super) fn run_property_without_enumeration(
    regression: &'static str,
    check: impl FnMut(Dialect, &str) -> Result<Vec<&'static str>, String>,
) {
    run(regression, check, false, None);
}

pub(super) fn run_property_prefix(
    regression: &'static str,
    check: impl FnMut(Dialect, &str) -> Result<Vec<&'static str>, String>,
) {
    // Raise this minimum when seed and generated inputs check more rules.
    const MIN_PREFIX_RULES: usize = 14;
    run(regression, check, true, Some(MIN_PREFIX_RULES));
}

fn run(
    regression: &'static str,
    check: impl FnMut(Dialect, &str) -> Result<Vec<&'static str>, String>,
    enumerate: bool,
    minimum_rules: Option<usize>,
) {
    use paredit_dev_test_support::{
        coverage::Coverage,
        enumerate::{Lexicon, enumerate_sexprs},
        generate::document_strategy,
        strategies::symbol_strategy,
    };
    use proptest::{
        prelude::*,
        test_runner::{Config, FileFailurePersistence, TestCaseError, TestRunner},
    };
    use std::cell::{Cell, RefCell};

    let check = RefCell::new(check);
    let coverage = Coverage::new();
    let checked = Cell::new(0usize);
    let apply = |dialect, source: &str, record: bool| -> Result<Vec<&'static str>, String> {
        let rules = (check.borrow_mut())(dialect, source)?;
        checked.set(checked.get() + rules.len());
        if record {
            for rule in &rules {
                coverage.record("fix", rule);
            }
        }
        Ok(rules)
    };
    let seeds = lint_seeds();
    seeds
        .replay_all(|seed| apply(seed.dialect, &seed.text, true).map(|_| ()))
        .unwrap();
    assert!(checked.get() > 0, "no seed was checked");

    let heads = rule_heads();
    if enumerate {
        let mut fixes = 0;
        let mut cl_heads = std::collections::BTreeSet::new();
        for entry in CATALOG.entries() {
            if entry.rule().dialect_scope().includes(Dialect::CommonLisp) {
                if let paredit_core_lint_engine::model::HeadFilter::Heads(values) =
                    entry.rule().head_filter()
                {
                    cl_heads.extend(values.iter().map(|head| head.as_str().to_owned()));
                }
            }
        }
        for head in &cl_heads {
            let lexicon = Lexicon::new(
                vec![head.clone(), "x".to_owned()],
                vec!["'".to_owned()],
                vec![("(".to_owned(), ")".to_owned())],
            );
            for source in enumerate_sexprs(&lexicon, 3) {
                fixes += apply(Dialect::CommonLisp, &source, false).unwrap().len();
            }
        }
        assert!(fixes > 0, "enumeration found no fixes");
    }

    for dialect in Dialect::ALL {
        let templates = (proptest::sample::select(heads.clone()), symbol_strategy())
            .prop_map(|(head, arg)| format!("({head} {arg})"));
        let strategy = prop_oneof![4 => document_strategy(dialect), 1 => templates];
        let mut runner = TestRunner::new(Config {
            failure_persistence: Some(Box::new(FileFailurePersistence::Direct(regression))),
            ..Config::default()
        });
        runner
            .run(&strategy, |source| {
                apply(dialect, &source, true)
                    .map(|_| ())
                    .map_err(TestCaseError::fail)
            })
            .unwrap();
    }
    let expected: Vec<_> = CATALOG
        .entries()
        .iter()
        .filter(|entry| entry.meta().fixability().is_fixable())
        .map(|entry| entry.meta().name().as_str())
        .collect();
    let missing = coverage.missing("fix", &expected);
    if let Some(minimum) = minimum_rules {
        let reached = expected.len() - missing.len();
        assert!(
            reached >= minimum,
            "prefix coverage fell to {reached} rules; expected at least {minimum}"
        );
    } else {
        assert!(
            missing.is_empty(),
            "fixable rules not reached by seeds or generation: {missing:?}"
        );
    }
}
