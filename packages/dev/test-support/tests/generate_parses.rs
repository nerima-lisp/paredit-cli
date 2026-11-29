//! The generators in `generate.rs` must only produce text the real parser
//! accepts, and must actually produce the constructs they claim to cover.
//!
//! A generator that silently stops producing a construct, or starts producing
//! invalid text, makes every property built on it weaker or red for the wrong
//! reason, so both directions are checked here for each of the ten dialects:
//!
//! * `documents_parse` and `expressions_parse`: every generated value parses
//!   with `SyntaxTree::parse_with_dialect`, and an expression is exactly one
//!   top-level form with no surrounding whitespace.
//! * `covers_claimed_constructs`: over a fixed sample of documents, every
//!   construct in the dialect's probe list occurs at least once. The probes are
//!   plain substrings: the point is to notice a construct disappearing, not to
//!   re-parse it.
//!
//! The runner uses a fixed seed, like `tests/parser_robustness.rs`, so a
//! failure reproduces and a green run stays green. `PROPTEST_CASES` can only
//! widen the search, never narrow it.

use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::SyntaxTree;
use paredit_dev_test_support::generate::{DIALECTS, document_strategy, expression_strategy};
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::{
    Config as ProptestConfig, FileFailurePersistence, RngAlgorithm, TestCaseError, TestRng,
    TestRunner,
};

/// Cases per property when `PROPTEST_CASES` does not ask for more.
const BASELINE_CASES: u32 = 256;

/// Documents sampled to check that every claimed construct is produced.
const COVERAGE_SAMPLES: usize = 600;

fn cases() -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .map_or(BASELINE_CASES, |configured| BASELINE_CASES.max(configured))
}

fn config() -> ProptestConfig {
    let mut config = ProptestConfig::with_cases(cases());
    config.failure_persistence = Some(Box::new(FileFailurePersistence::Off));
    config.rng_algorithm = RngAlgorithm::ChaCha;
    config
}

/// The seed every run uses unless `PAREDIT_GENERATE_SEED` supplies one.
fn seed() -> [u8; 32] {
    let requested = std::env::var("PAREDIT_GENERATE_SEED")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(0x6E4E_5EED_0000_0001);
    let mut seed = [0_u8; 32];
    for (index, chunk) in seed.chunks_mut(8).enumerate() {
        chunk.copy_from_slice(&requested.wrapping_add(index as u64).to_le_bytes());
    }
    seed
}

fn runner() -> TestRunner {
    TestRunner::new_with_rng(config(), TestRng::from_seed(RngAlgorithm::ChaCha, &seed()))
}

fn check_property<S: Strategy>(
    strategy: &S,
    property: impl Fn(S::Value) -> Result<(), TestCaseError>,
) where
    S::Value: std::fmt::Debug,
{
    if let Err(failure) = runner().run(strategy, property) {
        panic!("{failure}");
    }
}

fn assert_documents_parse(dialect: Dialect) {
    check_property(&document_strategy(dialect), |document| {
        let tree = SyntaxTree::parse_with_dialect(&document, dialect).map_err(|error| {
            TestCaseError::fail(format!(
                "{dialect:?} cannot parse generated document {document:?}: {error}"
            ))
        })?;
        prop_assert!(
            !tree.root_children().is_empty(),
            "{dialect:?} document has no top-level form: {document:?}"
        );
        prop_assert!(
            document.ends_with('\n'),
            "{dialect:?} document must end in a newline: {document:?}"
        );
        Ok(())
    });
}

fn assert_expressions_parse(dialect: Dialect) {
    check_property(&expression_strategy(dialect), |expression| {
        prop_assert!(
            expression == expression.trim(),
            "{dialect:?} expression has surrounding whitespace: {expression:?}"
        );
        let tree = SyntaxTree::parse_with_dialect(&expression, dialect).map_err(|error| {
            TestCaseError::fail(format!(
                "{dialect:?} cannot parse generated expression {expression:?}: {error}"
            ))
        })?;
        prop_assert_eq!(
            tree.root_children().len(),
            1,
            "{:?} expression is not exactly one top-level form: {:?}",
            dialect,
            expression
        );
        Ok(())
    });
}

/// Substrings that must each occur somewhere in the sampled documents, as
/// `(construct, needle)`.
fn probes(dialect: Dialect) -> Vec<(&'static str, &'static str)> {
    let mut probes = vec![
        ("string literal", "\""),
        ("quote prefix", "'"),
        ("nested list", "(("),
        ("blank line", "\n\n"),
    ];
    let specific: &[(&str, &str)] = match dialect {
        Dialect::CommonLisp => &[
            ("line comment", "; "),
            ("block comment", "#|"),
            ("quasiquote", "`"),
            ("unquote splice", ",@"),
            ("destructive splice", ",."),
            ("character literal", "#\\"),
            ("character literal with delimiter", "#\\("),
            ("vector", "#("),
            ("function prefix", "#'"),
            ("feature conditional", "#+"),
            ("radix number", "#x"),
            ("bar symbol", "|a b|"),
            ("keyword", ":key"),
            ("shebang", "#!/usr/bin/env sbcl"),
        ],
        Dialect::EmacsLisp => &[
            ("line comment", "; "),
            ("quasiquote", "`"),
            ("unquote splice", ",@"),
            ("character literal", "?a"),
            ("character literal with delimiter", "?\\("),
            ("bare delimiter character", "?;"),
            ("bracket vector", "["),
            ("function prefix", "#'"),
            ("radix number", "#x"),
            ("keyword", ":key"),
            ("shebang", "#!/usr/bin/emacs"),
        ],
        Dialect::Lfe => &[
            ("line comment", "; "),
            ("block comment", "#|"),
            ("quasiquote", "`"),
            ("unquote splice", ",@"),
            ("character literal", "#\\a"),
            ("tuple", "#("),
            ("binary", "#b("),
            ("map", "#m("),
            ("binary string", "#\"bin\""),
            ("bracket list", "["),
        ],
        Dialect::Scheme => &[
            ("line comment", "; "),
            ("block comment", "#|"),
            ("datum comment", "#;"),
            ("quasiquote", "`"),
            ("unquote splice", ",@"),
            ("character literal", "#\\"),
            ("character literal with delimiter", "#\\("),
            ("vector", "#("),
            ("bytevector", "#u8("),
            ("syntax prefix", "#'"),
            ("keyword", "#:kw"),
            ("bracket list", "["),
        ],
        Dialect::Racket => &[
            ("line comment", "; "),
            ("block comment", "#|"),
            ("datum comment", "#;"),
            ("quasiquote", "`"),
            ("unquote splice", ",@"),
            ("character literal", "#\\"),
            ("hash literal", "#hash("),
            ("prefab struct", "#s("),
            ("here string", "#<<END"),
            ("regexp", "#rx\""),
            ("keyword", "#:kw"),
            ("brace list", "{"),
            ("language header", "#lang"),
        ],
        Dialect::Clojure => &[
            ("line comment", "; "),
            ("datum comment", "#_"),
            ("syntax quote", "`"),
            ("unquote splice", "~@"),
            ("deref", "@"),
            ("metadata", "^"),
            ("set literal", "#{"),
            ("anonymous function", "#("),
            ("reader conditional", "#?("),
            ("namespaced map", "#:foo{"),
            ("tagged literal", "#inst "),
            ("regex literal", "#\""),
            ("character literal", "\\space"),
            ("keyword", ":kw"),
            ("comma whitespace", ", "),
            ("map literal", "{"),
        ],
        Dialect::Hy => &[
            ("line comment", "; "),
            ("datum comment", "#_"),
            ("quasiquote", "`"),
            ("unquote atom", "~name"),
            ("f-string", "f\"v={x}\""),
            ("bracket string", "#[["),
            ("tuple", "#("),
            ("keyword", ":kw"),
            ("shebang", "#!/usr/bin/env hy"),
        ],
        Dialect::Carp => &[
            ("line comment", "; "),
            ("quasiquote", "`"),
            ("reference", "&"),
            ("copy", "@"),
            ("deref", "~"),
            ("static array", "$["),
            ("pattern literal", "#\""),
            ("character literal", "\\space"),
            ("comma whitespace", ", "),
            ("map literal", "{"),
        ],
        Dialect::Janet => &[
            ("line comment", "# "),
            ("quasiquote", "~"),
            ("unquote", ","),
            ("splice", ";"),
            ("short function", "|"),
            ("long string", "`abc def`"),
            ("array literal", "@["),
            ("table literal", "@{"),
            ("keyword", ":kw"),
        ],
        Dialect::Fennel => &[
            ("line comment", "; "),
            ("quasiquote", "`"),
            ("unquote splice", ",@"),
            ("hash function", "#("),
            ("keyword", ":kw"),
            ("table literal", "{"),
            ("sequence literal", "["),
        ],
        Dialect::Unknown => &[],
    };
    probes.extend_from_slice(specific);
    probes
}

fn assert_covers_claimed_constructs(dialect: Dialect) {
    let strategy = document_strategy(dialect);
    let mut runner = runner();
    let documents: Vec<String> = (0..COVERAGE_SAMPLES)
        .map(|_| {
            strategy
                .new_tree(&mut runner)
                .expect("the document strategy always yields a value")
                .current()
        })
        .collect();

    // The sample is only evidence if it is itself valid.
    for document in &documents {
        if let Err(error) = SyntaxTree::parse_with_dialect(document, dialect) {
            panic!("{dialect:?} cannot parse sampled document {document:?}: {error}");
        }
    }

    let missing: Vec<&str> = probes(dialect)
        .into_iter()
        .filter(|(_, needle)| !documents.iter().any(|document| document.contains(needle)))
        .map(|(construct, _)| construct)
        .collect();
    assert!(
        missing.is_empty(),
        "{dialect:?}: no generated document contained: {missing:?}"
    );
}

macro_rules! per_dialect {
    ($($module:ident => $dialect:expr),+ $(,)?) => {
        $(
            mod $module {
                use super::*;

                #[test]
                fn documents_parse() {
                    assert_documents_parse($dialect);
                }

                #[test]
                fn expressions_parse() {
                    assert_expressions_parse($dialect);
                }

                #[test]
                fn covers_claimed_constructs() {
                    assert_covers_claimed_constructs($dialect);
                }
            }
        )+
    };
}

per_dialect! {
    common_lisp => Dialect::CommonLisp,
    emacs_lisp => Dialect::EmacsLisp,
    lfe => Dialect::Lfe,
    scheme => Dialect::Scheme,
    racket => Dialect::Racket,
    clojure => Dialect::Clojure,
    hy => Dialect::Hy,
    carp => Dialect::Carp,
    janet => Dialect::Janet,
    fennel => Dialect::Fennel,
}

/// `Dialect::Unknown` is the reader every extensionless file gets. It is not
/// one of the ten owned dialects, but the generators accept it and it must
/// not be the one dialect they get wrong.
#[test]
fn unknown_dialect_documents_and_expressions_parse() {
    assert_documents_parse(Dialect::Unknown);
    assert_expressions_parse(Dialect::Unknown);
}

#[test]
fn dialects_are_every_dialect_except_unknown_in_order() {
    let expected: Vec<Dialect> = Dialect::ALL
        .iter()
        .copied()
        .filter(|dialect| *dialect != Dialect::Unknown)
        .collect();
    assert_eq!(DIALECTS.to_vec(), expected);
}
