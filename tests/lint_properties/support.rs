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
        (
            Dialect::Clojure,
            "apply-with-literal-collection",
            "(apply #(+ %1 %2) [1 2])",
        ),
        (
            Dialect::Clojure,
            "clojure-pre-post-vacuous",
            "(defn f [x] {:pre [true]} x)",
        ),
        (
            Dialect::Clojure,
            "contains-on-non-associative",
            "(contains? (keys m) :id)",
        ),
        (
            Dialect::Clojure,
            "def-inside-function-body",
            "(defn load! [p] (def config (read-edn p)) config)",
        ),
        (
            Dialect::Clojure,
            "go-block-blocking-channel-op",
            "(go (alts!! [c d]))",
        ),
        (
            Dialect::Clojure,
            "parking-op-outside-go-machinery",
            "(go (run! #(>! % v) chs))",
        ),
        (
            Dialect::Clojure,
            "reference-type-operator-mismatch",
            "(let [v (volatile! 0)] (swap! v inc))",
        ),
        (
            Dialect::Clojure,
            "single-key-nested-path",
            "(get-in m [:k])",
        ),
        (
            Dialect::Clojure,
            "with-open-returns-lazy-seq",
            "(with-open [r (io/reader p)] (line-seq r))",
        ),
        (
            Dialect::EmacsLisp,
            "elisp-hook-lambda",
            "(add-hook 'text-mode-hook #'(lambda () (setq fill-column 72)))",
        ),
        (
            Dialect::EmacsLisp,
            "elisp-interactive-arity-mismatch",
            "(defun my-go (n) (interactive \"*^\") (forward-line n))",
        ),
        (
            Dialect::EmacsLisp,
            "elisp-process-filter-assumes-whole-output",
            "(set-process-filter p (lambda (proc string) (my-handle (json-parse-string string))))",
        ),
        (
            Dialect::EmacsLisp,
            "elisp-repeating-timer-handle-discarded",
            "`(a ,(run-with-timer 0 60 #'my-refresh) b)",
        ),
        (
            Dialect::EmacsLisp,
            "elisp-require-obsolete-cl",
            "(eval-when-compile (require 'cl))",
        ),
        (
            Dialect::EmacsLisp,
            "elisp-save-excursion-set-buffer",
            "(defun f (b) (save-excursion (set-buffer b) (point)))",
        ),
        (
            Dialect::Fennel,
            "fennel-bad-unpack",
            "(+ 1 (table.unpack [2 3 4]))",
        ),
        (
            Dialect::Fennel,
            "fennel-deprecated-form",
            "(require-macros :my.macros)",
        ),
        (
            Dialect::Fennel,
            "fennel-each-over-non-iterator",
            "(each [k v {:a 1}] (print k v))",
        ),
        (
            Dialect::Fennel,
            "fennel-nested-associative-operator",
            "(and a (and b c))",
        ),
        (
            Dialect::Fennel,
            "fennel-redundant-do",
            "(fn [] (do (f) (g)))",
        ),
        (
            Dialect::Fennel,
            "var-never-set",
            "(var total 0)\n(print total)",
        ),
        (
            Dialect::Hy,
            "hy-bare-except",
            "(try (risky) (except [] (log \"x\")))",
        ),
        (
            Dialect::Hy,
            "hy-identity-comparison-with-literal",
            "(print (is x #(1 2)))",
        ),
        (
            Dialect::Hy,
            "hy-mutable-default-argument",
            "(defn f [[acc []]] (.append acc 1) acc)",
        ),
        (
            Dialect::Hy,
            "hy-unreachable-except-clause",
            "(try (f) (except [e Exception] 1) (except [e ValueError] 2))",
        ),
        (
            Dialect::Janet,
            "janet-dead-branch-on-constant-condition",
            "(if true :a :b)",
        ),
        (Dialect::Janet, "janet-empty-loop-body", "(loop [x :in xs])"),
        (
            Dialect::Janet,
            "janet-mutating-immutable-literal",
            "(put {:a 1} :b 2)",
        ),
        (
            Dialect::Janet,
            "janet-unreachable-match-clause",
            "(match v x :first 99 :second)",
        ),
        (
            Dialect::Janet,
            "var-never-set",
            "(var- total :private 0)\n(print total)",
        ),
        (
            Dialect::Lfe,
            "lfe-catch-swallows-exit",
            "(defmacro m () `(a ,(catch (risky))))",
        ),
        (
            Dialect::Lfe,
            "lfe-clause-after-catch-all",
            "(defun a (x) (case x ('one 1) (_ 'fallback) ('two 2)))",
        ),
        (
            Dialect::Lfe,
            "lfe-illegal-guard-call",
            "(defun f ((x) (when (lists:member x '(1 2))) 'yes) ((_) 'no))",
        ),
        (
            Dialect::Racket,
            "racket-for-comprehension-value-discarded",
            "(define (f l) (for/list ([x l]) (displayln x)) 'done)",
        ),
        (
            Dialect::Racket,
            "racket-match-unreachable-clause",
            "(match x [_ 'other] [(? string?) 'str])",
        ),
        (
            Dialect::Racket,
            "racket-parameterize-empty-bindings",
            "(parameterize () (run))",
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
        let dialect_heads: Vec<_> = heads
            .iter()
            .filter(|head| {
                paredit_core_syntax::sexpr::SyntaxTree::parse_with_dialect(
                    &format!("({head} x)"),
                    dialect,
                )
                .is_ok()
            })
            .cloned()
            .collect();
        let templates = (proptest::sample::select(dialect_heads), symbol_strategy())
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
