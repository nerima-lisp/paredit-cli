use std::path::Path;

use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{
    ExpressionView, Formatter, ReaderPrefix, ReaderPrefixStyle, SyntaxTree,
};
use paredit_dev_test_support::coverage::Coverage;
use paredit_dev_test_support::enumerate::{enumerate_sexprs, Lexicon};
use paredit_dev_test_support::generate::{document_strategy, expression_strategy};
use paredit_dev_test_support::seeds::SeedCorpus;
use proptest::test_runner::{Config, FileFailurePersistence, TestCaseError, TestRunner};

fn parsed(source: &str, dialect: Dialect) -> Result<SyntaxTree, String> {
    SyntaxTree::parse_with_dialect(source, dialect)
        .map_err(|error| format!("{dialect:?}: {error}; input: {source:?}"))
}

fn round_trip(source: &str, tree: &SyntaxTree, dialect: Dialect) -> Result<(), String> {
    let output = paredit_dev_test_support::lossless::emit(tree, dialect)?;
    if output.as_bytes() != source.as_bytes() {
        return Err(format!("source bytes changed: {source:?} -> {output:?}"));
    }
    Ok(())
}

fn check_ranges(node: &ExpressionView, source: &str) -> Result<(), String> {
    node.span
        .validate_against(source)
        .map_err(|error| error.to_string())?;
    node.content_span
        .validate_against(source)
        .map_err(|error| error.to_string())?;
    if !node.span.contains_span(node.content_span) {
        return Err(format!("content outside node: {:?}", node.span));
    }
    let mut previous_end = node.span.start().get();
    for child in &node.children {
        if !node.span.contains_span(child.span) || child.span.start().get() < previous_end {
            return Err(format!(
                "overlapping or uncontained child: {:?} in {:?}",
                child.span, node.span
            ));
        }
        check_ranges(child, source)?;
        previous_end = child.span.end().get();
    }
    Ok(())
}

fn ranges(source: &str, view: &ExpressionView) -> Result<(), String> {
    check_ranges(view, source)
}

fn prefixes(source: &str, view: &ExpressionView, dialect: Dialect) -> Result<(), String> {
    if view.children.is_empty() {
        return Err(format!("no datum in {source:?}"));
    }
    let lexicon = Lexicon::small(dialect);
    let choices = lexicon.prefixes();
    for datum in &view.children {
        // Wrapping the original datum keeps prefixes in it intact while ensuring
        // that the chosen chain cannot merge with its first token. The small
        // lexicon deliberately excludes ambiguous prefix pairs (e.g. , and @).
        // Hy ~(...) and Carp %/%@ are not reader prefixes in the current reader.
        let content = datum.span.slice(source);
        for first in 0..=choices.len() {
            for second in 0..=choices.len() {
                if first == choices.len() && second != choices.len() {
                    continue;
                }
                let mut spelling = String::new();
                let mut expected = Vec::new();
                for index in [first, second] {
                    if let Some(prefix) = choices.get(index) {
                        spelling.push_str(prefix);
                        expected.push(match (dialect, prefix.as_str()) {
                            (_, "'") => ReaderPrefix::Quote,
                            (_, "`") => ReaderPrefix::Quasiquote,
                            (_, "#'") => ReaderPrefix::Function,
                            (_, ",@") => ReaderPrefix::UnquoteSplicing,
                            (Dialect::Clojure, "@") | (Dialect::Fennel, "#") => {
                                ReaderPrefix::Function
                            }
                            (Dialect::Carp, "&") => ReaderPrefix::Ref,
                            (Dialect::Janet, ";") => ReaderPrefix::UnquoteSplicing,
                            _ => return Err(format!("unmapped {dialect:?} prefix {prefix:?}")),
                        });
                    }
                }
                let mut direct_expected = expected.clone();
                direct_expected.extend_from_slice(&datum.reader_prefixes);
                // Whitespace prevents the new chain from merging with an
                // existing prefix such as , followed by @.
                for (input, wanted) in [
                    (format!("{spelling}({content}\n)"), expected),
                    (format!("{spelling} {content}"), direct_expected),
                ] {
                    let result = parsed(&input, dialect)?;
                    let actual = result
                        .root_child_reader_prefixes(0)
                        .ok_or_else(|| format!("no prefixed datum in {input:?}"))?;
                    if actual != wanted {
                        return Err(format!(
                            "{dialect:?}: {input:?}: expected {wanted:?}, got {actual:?}"
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn dialect_detection(source: &str, _dialect: Dialect) -> Result<(), String> {
    for path in [
        None,
        Some("file"),
        Some("file.scm"),
        Some("file.rkt"),
        Some("file.el"),
        Some("file.clj"),
        Some("file.lisp"),
        Some("file.hy"),
        Some("file.carp"),
        Some("file.janet"),
        Some("file.fnl"),
        Some("file.lfe"),
    ] {
        let path = path.map(Path::new);
        let first = Dialect::detect_in_source(path, None, source);
        if first != Dialect::detect_in_source(path, None, source) {
            return Err(format!(
                "dialect detection changed for {path:?}: {source:?}"
            ));
        }
    }
    Ok(())
}

fn exercise(dialect: Dialect) {
    let coverage = Coverage::new();
    let check = |source: &str, kind: &str| -> Result<(), String> {
        let tree = parsed(source, dialect)?;
        let view = tree.root_view();
        round_trip(source, &tree, dialect).map_err(|error| format!("round-trip: {error}"))?;
        coverage.record("round-trip", kind);
        ranges(source, &view).map_err(|error| format!("ranges: {error}"))?;
        coverage.record("ranges", kind);
        prefixes(source, &view, dialect).map_err(|error| format!("prefixes: {error}"))?;
        coverage.record("prefixes", kind);
        dialect_detection(source, dialect).map_err(|error| format!("dialect: {error}"))?;
        coverage.record("dialect", kind);
        Ok(())
    };
    for (kind, strategy) in [
        ("document", document_strategy(dialect)),
        ("expression", expression_strategy(dialect)),
    ] {
        let config = Config {
            failure_persistence: Some(Box::new(FileFailurePersistence::Direct(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/parser_robustness.proptest-regressions"
            )))),
            ..Config::default()
        };
        let mut runner = TestRunner::new(config);
        runner
            .run(&strategy, |source| {
                check(&source, kind).map_err(TestCaseError::fail)
            })
            .unwrap_or_else(|error| panic!("{kind}, {dialect:?}: {error}"));
    }
    let lexicon = Lexicon::small(dialect).with_max_prefix_chain(2);
    for source in enumerate_sexprs(&lexicon, 2) {
        check(&source, "enumerated").unwrap_or_else(|error| panic!("enumeration: {error}"));
    }
    let seeds = SeedCorpus::builtin();
    let count = seeds
        .replay(dialect, |seed| check(&seed.text, "seed"))
        .unwrap_or_else(|error| panic!("seed: {error}"));
    assert_eq!(count, seeds.for_dialect(dialect).len());
    for name in ["round-trip", "ranges", "prefixes", "dialect"] {
        for kind in ["document", "expression", "enumerated", "seed"] {
            let count = coverage.count(name, kind);
            assert!(count > 0, "{name} received no {kind} inputs");
            println!("{dialect:?} {name} {kind}: {count}");
        }
    }
    coverage.print_if_requested(&format!("{dialect:?}"));
}

macro_rules! dialect_test {
    ($name:ident, $dialect:ident) => {
        #[test]
        fn $name() {
            exercise(Dialect::$dialect);
        }
    };
}

dialect_test!(common_lisp, CommonLisp);
dialect_test!(emacs_lisp, EmacsLisp);
dialect_test!(lfe, Lfe);
dialect_test!(scheme, Scheme);
dialect_test!(racket, Racket);
dialect_test!(clojure, Clojure);
dialect_test!(hy, Hy);
dialect_test!(carp, Carp);
dialect_test!(janet, Janet);
dialect_test!(fennel, Fennel);

#[test]
fn opaque_reader_forms_keep_prefixes() {
    let tree = parsed("\x27\x27 #s()", Dialect::CommonLisp).unwrap();
    assert_eq!(
        tree.root_child_reader_prefixes(0),
        Some(&[ReaderPrefix::Quote, ReaderPrefix::Quote][..])
    );
}

#[test]
fn opaque_reader_forms_keep_source_in_canonical_style() {
    let input = "\x27#+sbcl selected";
    let tree = parsed(input, Dialect::CommonLisp).unwrap();
    let formatter = Formatter::with_dialect(2, Dialect::CommonLisp)
        .with_reader_prefix_style(ReaderPrefixStyle::Canonical);
    assert_eq!(formatter.format(&tree), format!("{input}\n"));
}
