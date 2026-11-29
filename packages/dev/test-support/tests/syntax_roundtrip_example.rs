//! The smallest property that uses every piece of the foundation together.
//!
//! For each of the ten dialects, three sources of documents are parsed and
//! must be reproduced byte for byte by their tree:
//!
//! 1. every builtin seed (`SeedCorpus::builtin`), the known inputs, applied
//!    exactly once each through `SeedCorpus::replay`, the replay pass. This is
//!    what guarantees that a run checked every known input;
//! 2. every S-expression the small lexicon enumerates, up to `MAX_NODES` nodes
//!    where the count fits `EXHAUSTIVE_BUDGET` and at the largest size that
//!    does otherwise, the exhaustive pass;
//! 3. documents drawn from `SeedCorpus::mixed_strategy`, which interleaves the
//!    seeds with `document_strategy`, the exploring pass. Seeds are sampled
//!    there, so this pass alone could miss one; it adds to the replay pass and
//!    does not replace it.
//!
//! Each parsed tree is counted in one shared `Coverage`. The final assertion
//! is that the run reached every node kind, delimiter and reader prefix on the
//! lists below: a generator that stops producing brackets, or a seed that stops
//! parsing, fails here instead of quietly narrowing what the property covers.
//!
//! This is an example of the API, not a property suite. It checks only
//! that parsing loses no bytes; later properties build on the same three
//! sources.
//!
//! The three phases run one after another inside a single test function.
//! Tests in a binary run in no particular order and on several threads, so a
//! coverage assertion in a separate test could see any subset of the hits.
//!
//! Run with `PAREDIT_PROPTEST_COVERAGE=1 cargo nextest run --no-capture ...` to
//! print the table. A failure is reproduced by the fixed rng seed below; once
//! reduced, its input belongs in `seeds/` or a `SeedCorpus::with` call, which
//! replays it on every run, rather than in a `proptest-regressions` file.

use std::fmt::Debug;

use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::SyntaxTree;
use paredit_dev_test_support::coverage::{
    CATEGORY_DELIMITER, CATEGORY_NODE_KIND, CATEGORY_READER_PREFIX, Coverage, DELIMITERS,
    NODE_KINDS,
};
use paredit_dev_test_support::enumerate::{Lexicon, count_sexprs, enumerate_sexprs};
use paredit_dev_test_support::generate::{DIALECTS, document_strategy};
use paredit_dev_test_support::seeds::SeedCorpus;
use proptest::strategy::Strategy;
use proptest::test_runner::{
    Config as ProptestConfig, FileFailurePersistence, RngAlgorithm, TestCaseError, TestRng,
    TestRunner,
};

/// Shared by every phase of the one test below.
static COVERAGE: Coverage = Coverage::new();

/// Generated documents per dialect when `PROPTEST_CASES` is unset or smaller.
const LOCAL_CASES: u32 = 64;

/// Largest node count the exhaustive pass tries. Raising it grows the
/// enumeration combinatorially; `EXHAUSTIVE_BUDGET` caps what is walked.
const MAX_NODES: usize = 4;

/// The most documents the exhaustive pass may enumerate for one dialect.
const EXHAUSTIVE_BUDGET: u128 = 200_000;

/// Seeds and generated documents are drawn equally often: the exploring pass
/// keeps starting from known inputs, and the generator still gets half the
/// cases. Which seeds appear is left to chance; `SeedCorpus::replay` is what
/// checks all of them.
const SEED_WEIGHT: u32 = 1;

/// Reader prefixes the builtin seeds are written to exercise, so this list
/// holds as long as the seeds parse, whatever the generator does.
///
/// `ReadEval` and `LfeStruct` are left off: no seed is written to guarantee
/// them, and LFE's own reader refuses `#S(`.
const EXPECTED_READER_PREFIXES: [&str; 15] = [
    "Quote",
    "Quasiquote",
    "Unquote",
    "UnquoteSplicing",
    "Function",
    "HashLiteral",
    "Metadata",
    "ReaderConditional",
    "ReaderConditionalSplicing",
    "LfeBinary",
    "LfeMap",
    "Ref",
    "Copy",
    "Deref",
    "StaticArray",
];

/// A fixed rng seed makes this file a gate rather than a lottery; see
/// `tests/parser_robustness.rs` for the argument. Persistence is off for the
/// same reason: the seed reproduces a failure, and a shrunk input is kept as a
/// seed document instead.
fn property_config() -> ProptestConfig {
    let mut config = ProptestConfig::with_cases(cases(LOCAL_CASES));
    config.failure_persistence = Some(Box::new(FileFailurePersistence::Off));
    config.rng_algorithm = RngAlgorithm::ChaCha;
    config
}

/// CI widens the search through `PROPTEST_CASES` (the nextest check sets it);
/// an environment value never lowers the local baseline.
fn cases(local_cases: u32) -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .map_or(local_cases, |configured| local_cases.max(configured))
}

/// `PAREDIT_PROPTEST_SEED=<n>` re-runs with another seed, to widen the search
/// off the critical path.
fn rng_seed() -> [u8; 32] {
    let requested = std::env::var("PAREDIT_PROPTEST_SEED")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(0x5EED_1515_C0FF_EE02);
    let mut seed = [0_u8; 32];
    for (index, chunk) in seed.chunks_mut(8).enumerate() {
        chunk.copy_from_slice(&requested.wrapping_add(index as u64).to_le_bytes());
    }
    seed
}

/// Runs `property` over `strategy` with the fixed seed. `proptest!` would draw
/// its rng from entropy, so the runner is driven directly.
fn check_property<S: Strategy>(
    strategy: &S,
    property: impl Fn(S::Value) -> Result<(), TestCaseError>,
) where
    S::Value: Debug,
{
    let mut runner = TestRunner::new_with_rng(
        property_config(),
        TestRng::from_seed(RngAlgorithm::ChaCha, &rng_seed()),
    );
    if let Err(failure) = runner.run(strategy, property) {
        panic!("{failure}");
    }
}

/// Parses `source` and requires the tree to reproduce it exactly, with every
/// node's span a valid slice of it. Counts the tree in [`COVERAGE`].
fn check_round_trip(dialect: Dialect, source: &str) -> Result<(), String> {
    let tree = SyntaxTree::parse_with_dialect(source, dialect)
        .map_err(|error| format!("{source:?} does not parse as {dialect}: {error:?}"))?;

    if tree.source() != source {
        return Err(format!(
            "the {dialect} tree for {source:?} reproduces {:?}",
            tree.source()
        ));
    }

    let root = tree.root_view();
    let mut pending: Vec<_> = root.children.iter().collect();
    while let Some(view) = pending.pop() {
        if source.get(view.span.as_range()).is_none() {
            return Err(format!(
                "a {dialect} node span {:?} is not a slice of {source:?}",
                view.span
            ));
        }
        pending.extend(view.children.iter());
    }

    COVERAGE.record_syntax_tree(&tree);
    Ok(())
}

fn replay_seeds(corpus: &SeedCorpus, dialect: Dialect) -> usize {
    corpus
        .replay(dialect, |seed| check_round_trip(dialect, &seed.text))
        .unwrap_or_else(|failure| panic!("{failure}"))
}

/// The largest node count up to [`MAX_NODES`] whose enumeration fits
/// [`EXHAUSTIVE_BUDGET`]. Every prefix spelling multiplies the count of a node,
/// so the dialects with three bracket kinds fit fewer nodes than Common Lisp.
fn exhaustive_size(lexicon: &Lexicon) -> usize {
    (1..=MAX_NODES)
        .rev()
        .find(|&size| count_sexprs(lexicon, size) <= EXHAUSTIVE_BUDGET)
        .expect("one node always fits the budget")
}

fn walk_enumerated(dialect: Dialect) -> usize {
    let lexicon = Lexicon::small(dialect);
    let size = exhaustive_size(&lexicon);
    let total = count_sexprs(&lexicon, size);
    assert!(
        (1..=EXHAUSTIVE_BUDGET).contains(&total),
        "the {dialect} enumeration has {total} documents; expected between 1 and {EXHAUSTIVE_BUDGET}"
    );

    let mut visited = 0_usize;
    for source in enumerate_sexprs(&lexicon, size) {
        if let Err(failure) = check_round_trip(dialect, &source) {
            panic!("enumerated document: {failure}");
        }
        visited += 1;
    }
    assert_eq!(
        visited as u128, total,
        "the {dialect} enumeration yielded a different number of documents than it counted"
    );
    visited
}

fn explore_mixed(corpus: &SeedCorpus, dialect: Dialect) {
    let strategy = corpus.mixed_strategy(dialect, document_strategy(dialect), SEED_WEIGHT);
    check_property(&strategy, |source| {
        check_round_trip(dialect, &source).map_err(TestCaseError::fail)
    });
}

#[test]
fn seeds_enumerated_and_generated_documents_round_trip_and_cover_the_syntax() {
    let corpus = SeedCorpus::builtin();

    for dialect in DIALECTS {
        let seeds = replay_seeds(&corpus, dialect);
        let enumerated = walk_enumerated(dialect);
        explore_mixed(&corpus, dialect);
        println!("{dialect}: {seeds} seed(s), {enumerated} enumerated document(s)");
    }

    // Before the assertions, so a failing run still shows what it reached.
    COVERAGE.print_if_requested("syntax round-trip");

    let missing_kinds = COVERAGE.missing(CATEGORY_NODE_KIND, &NODE_KINDS);
    let missing_delimiters = COVERAGE.missing(CATEGORY_DELIMITER, &DELIMITERS);
    let missing_prefixes = COVERAGE.missing(CATEGORY_READER_PREFIX, &EXPECTED_READER_PREFIXES);
    assert!(
        missing_kinds.is_empty() && missing_delimiters.is_empty() && missing_prefixes.is_empty(),
        "the run never produced: node kinds {missing_kinds:?}, delimiters {missing_delimiters:?}, \
         reader prefixes {missing_prefixes:?}"
    );
}
