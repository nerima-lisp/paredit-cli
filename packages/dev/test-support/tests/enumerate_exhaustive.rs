//! The enumerator is the foundation of every exhaustive property, so its own
//! claims are checked first: it yields exactly as many strings as the
//! closed-form count says, each once, in a fixed order, lazily, and every one
//! of them is something the real parser accepts in the dialect it was built for.
//!
//! The counting rule and the recurrence are in the module documentation of
//! `paredit_dev_test_support::enumerate`. The hand-checked counts below are
//! derived from it, not copied from the implementation's output.

use std::collections::HashSet;

use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::SyntaxTree;
use paredit_dev_test_support::enumerate::{Lexicon, count_sexprs, enumerate_sexprs};
use paredit_dev_test_support::generate::DIALECTS;

/// Most strings one dialect's parse pass may enumerate.
const PARSE_BUDGET: u128 = 50_000;

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(ToString::to_string).collect()
}

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(open, close)| ((*open).to_owned(), (*close).to_owned()))
        .collect()
}

fn lexicon(atoms: &[&str], prefixes: &[&str], delimiters: &[(&str, &str)]) -> Lexicon {
    Lexicon::new(strings(atoms), strings(prefixes), pairs(delimiters))
}

fn enumerate(lexicon: &Lexicon, max_nodes: usize) -> Vec<String> {
    enumerate_sexprs(lexicon, max_nodes).collect()
}

// ---------------------------------------------------------------------------
// Hand-checked counts
// ---------------------------------------------------------------------------

/// No atoms, no prefixes, one delimiter pair: only lists exist.
///
/// N(1) = 1 (`()`), and a list of k nodes wraps a sequence of total size k - 1:
/// S(0) = 1, S(1) = N(1) = 1, S(2) = N(1)*S(1) + N(2) = 2, S(3) = 5. So
/// N(2..=4) = S(1..=3) = 1, 2, 5: the Catalan numbers. Per exact size
/// 1, 1, 2, 5; cumulative 1, 2, 4, 9.
#[test]
fn lists_only_lexicon_counts_are_the_catalan_numbers() {
    let lexicon = lexicon(&[], &[], &[("(", ")")]);
    let cumulative: Vec<u128> = (1..=4).map(|n| count_sexprs(&lexicon, n)).collect();
    assert_eq!(cumulative, [1, 2, 4, 9]);
}

#[test]
fn lists_only_lexicon_enumerates_in_the_documented_order() {
    let lexicon = lexicon(&[], &[], &[("(", ")")]);
    assert_eq!(enumerate(&lexicon, 1), ["()"]);
    assert_eq!(enumerate(&lexicon, 2), ["()", "(())"]);
    assert_eq!(
        enumerate(&lexicon, 4),
        [
            // one node
            "()",
            // two nodes
            "(())",
            // three nodes
            "(() ())",
            "((()))",
            // four nodes
            "(() () ())",
            "(() (()))",
            "((()) ())",
            "((() ()))",
            "(((())))",
        ]
    );
}

/// One atom, no prefixes, one delimiter pair.
///
/// N(1) = 1 atom + 1 empty list = 2. S(1) = 2, so N(2) = 2 (`(a)`, `(())`).
/// S(2) = N(1)*S(1) + N(2) = 4 + 2 = 6, so N(3) = 6. S(3) = N(1)*S(2) +
/// N(2)*S(1) + N(3) = 12 + 4 + 6 = 22, so N(4) = 22. Per exact size
/// 2, 2, 6, 22; cumulative 2, 4, 10, 32.
#[test]
fn one_atom_lexicon_counts_match_the_hand_derivation() {
    let lexicon = lexicon(&["a"], &[], &[("(", ")")]);
    let cumulative: Vec<u128> = (1..=4).map(|n| count_sexprs(&lexicon, n)).collect();
    assert_eq!(cumulative, [2, 4, 10, 32]);
    assert_eq!(enumerate(&lexicon, 2), ["a", "()", "(a)", "(())"]);
}

/// One atom, one prefix, one delimiter pair: every node has two spellings.
///
/// N(1) = 2 * (1 + 1) = 4, S(1) = 4. N(2) = 2 * 1 * S(1) = 8. S(2) = N(1)*S(1)
/// + N(2) = 16 + 8 = 24, so N(3) = 48. Cumulative 4, 12, 60.
#[test]
fn a_prefix_doubles_every_node() {
    let lexicon = lexicon(&["a"], &["'"], &[("(", ")")]);
    let cumulative: Vec<u128> = (1..=3).map(|n| count_sexprs(&lexicon, n)).collect();
    assert_eq!(cumulative, [4, 12, 60]);
    assert_eq!(enumerate(&lexicon, 1), ["a", "'a", "()", "'()"]);
}

/// One atom, no prefixes, two delimiter pairs.
///
/// N(1) = 3, S(1) = 3, N(2) = 2 * 3 = 6, S(2) = 3*3 + 6 = 15, N(3) = 30.
/// Cumulative 3, 9, 39.
#[test]
fn a_second_delimiter_pair_doubles_every_list() {
    let lexicon = lexicon(&["a"], &[], &[("(", ")"), ("[", "]")]);
    let cumulative: Vec<u128> = (1..=3).map(|n| count_sexprs(&lexicon, n)).collect();
    assert_eq!(cumulative, [3, 9, 39]);
}

#[test]
fn degenerate_lexicons_and_sizes() {
    let empty = lexicon(&[], &[], &[]);
    assert_eq!(count_sexprs(&empty, 5), 0);
    assert!(enumerate(&empty, 5).is_empty());

    let atoms_only = lexicon(&["a", "b"], &["'"], &[]);
    assert_eq!(count_sexprs(&atoms_only, 5), 4);
    assert_eq!(enumerate(&atoms_only, 5), ["a", "'a", "b", "'b"]);

    let some = lexicon(&["a"], &[], &[("(", ")")]);
    assert_eq!(count_sexprs(&some, 0), 0);
    assert!(enumerate(&some, 0).is_empty());
}

#[test]
fn counts_saturate_instead_of_wrapping() {
    let lexicon = lexicon(&["a"], &[], &[("(", ")")]);
    assert_eq!(count_sexprs(&lexicon, 400), u128::MAX);
}

// ---------------------------------------------------------------------------
// Count equals what is enumerated, for every dialect
// ---------------------------------------------------------------------------

/// `Lexicon::small` with a single atom, no prefixes, every delimiter pair:
/// deeper trees for the same text budget.
fn deep(dialect: Dialect) -> Lexicon {
    let small = Lexicon::small(dialect);
    Lexicon::new(
        small.atoms()[..2].to_vec(),
        Vec::new(),
        small.delimiters().to_vec(),
    )
}

/// `Lexicon::small` with one atom and one delimiter pair but every prefix:
/// the prefixed spellings at depth.
fn prefixed(dialect: Dialect) -> Lexicon {
    let small = Lexicon::small(dialect);
    Lexicon::new(
        small.atoms()[..1].to_vec(),
        small.prefixes().to_vec(),
        small.delimiters()[..1].to_vec(),
    )
}

#[test]
fn count_equals_the_number_enumerated_for_every_dialect() {
    for dialect in DIALECTS {
        let small = Lexicon::small(dialect);
        for max_nodes in 1..=3 {
            assert_eq!(
                enumerate_sexprs(&small, max_nodes).count() as u128,
                count_sexprs(&small, max_nodes),
                "{dialect:?} small lexicon, max_nodes {max_nodes}"
            );
        }
        let deep = deep(dialect);
        for max_nodes in 1..=5 {
            assert_eq!(
                enumerate_sexprs(&deep, max_nodes).count() as u128,
                count_sexprs(&deep, max_nodes),
                "{dialect:?} deep lexicon, max_nodes {max_nodes}"
            );
        }
        let prefixed = prefixed(dialect);
        for max_nodes in 1..=4 {
            assert_eq!(
                enumerate_sexprs(&prefixed, max_nodes).count() as u128,
                count_sexprs(&prefixed, max_nodes),
                "{dialect:?} prefixed lexicon, max_nodes {max_nodes}"
            );
        }
    }
}

#[test]
fn nothing_is_yielded_twice_and_two_runs_agree() {
    for dialect in DIALECTS {
        let small = Lexicon::small(dialect);
        let first = enumerate(&small, 3);
        let second = enumerate(&small, 3);
        assert_eq!(
            first, second,
            "{dialect:?} enumeration is not deterministic"
        );

        let distinct: HashSet<&String> = first.iter().collect();
        assert_eq!(
            distinct.len(),
            first.len(),
            "{dialect:?} enumeration repeats a string"
        );
    }
}

#[test]
fn smaller_node_counts_come_first() {
    let lexicon = lexicon(&["a", "1"], &["'"], &[("(", ")"), ("[", "]")]);
    for size in 1..=4 {
        let exact = count_sexprs(&lexicon, size) - count_sexprs(&lexicon, size - 1);
        let yielded = enumerate(&lexicon, size);
        // Everything of an earlier size is a prefix of the longer run.
        assert_eq!(
            &enumerate(&lexicon, size - 1)[..],
            &yielded[..yielded.len() - usize::try_from(exact).expect("small count")]
        );
    }
}

#[test]
fn enumeration_is_lazy() {
    let lexicon = lexicon(&["a"], &["'"], &[("(", ")"), ("[", "]")]);
    // Far beyond anything that could be materialised: 80 nodes. Taking a few
    // items must neither hang nor allocate the space.
    let head: Vec<String> = enumerate_sexprs(&lexicon, 80).take(6).collect();
    assert_eq!(head, enumerate(&lexicon, 1)[..6]);
}

// ---------------------------------------------------------------------------
// Every enumerated string parses in its dialect
// ---------------------------------------------------------------------------

fn largest_size_within(lexicon: &Lexicon, budget: u128, cap: usize) -> usize {
    (1..=cap)
        .take_while(|size| count_sexprs(lexicon, *size) <= budget)
        .last()
        .unwrap_or(0)
}

/// Parses every string of `max_nodes` over `lexicon` and returns how many
/// there were. Each must be exactly one top-level form.
fn assert_all_parse(dialect: Dialect, lexicon: &Lexicon, max_nodes: usize) -> u128 {
    let mut seen = 0_u128;
    for text in enumerate_sexprs(lexicon, max_nodes) {
        match SyntaxTree::parse_with_dialect(&text, dialect) {
            Ok(tree) => assert_eq!(
                tree.root_children().len(),
                1,
                "{dialect:?}: {text:?} is not exactly one top-level form"
            ),
            Err(error) => panic!("{dialect:?} cannot parse enumerated {text:?}: {error}"),
        }
        seen += 1;
    }
    seen
}

/// Parses everything three lexicons per dialect enumerate.
///
/// * `Lexicon::small`, at the largest size up to 5 nodes whose count stays
///   within [`PARSE_BUDGET`]. Counts (from `count_sexprs`, derived by hand
///   from the recurrence): Common Lisp 27,936 strings at 4 nodes; Emacs Lisp
///   and Scheme 3,549, LFE 2,718, Racket and Clojure 7,368, and Hy, Carp, Janet
///   and Fennel 5,880, all at 3 nodes. Prefixes multiply every node's
///   spellings, which is what limits the depth.
/// * `deep`: the first two atoms, no prefixes, every delimiter pair, at 5
///   nodes. Counts by number of delimiter pairs: 1 pair 375, 2 pairs 3,292,
///   3 pairs 14,405. Common Lisp has one pair; Emacs Lisp, LFE and Scheme two;
///   the other six dialects three.
/// * `prefixed`: the first atom, every prefix, the first pair, at 4 nodes:
///   1,968 strings in every dialect.
fn assert_dialect_parses(dialect: Dialect) {
    let small = Lexicon::small(dialect);
    let small_size = largest_size_within(&small, PARSE_BUDGET, 5);
    assert!(
        small_size >= 3,
        "{dialect:?} small lexicon only fits {small_size} nodes in the budget"
    );
    assert_eq!(
        assert_all_parse(dialect, &small, small_size),
        count_sexprs(&small, small_size)
    );

    let deep = deep(dialect);
    assert_eq!(assert_all_parse(dialect, &deep, 5), count_sexprs(&deep, 5));

    let prefixed = prefixed(dialect);
    assert_eq!(
        assert_all_parse(dialect, &prefixed, 4),
        count_sexprs(&prefixed, 4)
    );
}

macro_rules! parse_per_dialect {
    ($($name:ident => $dialect:expr),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                assert_dialect_parses($dialect);
            }
        )+
    };
}

parse_per_dialect! {
    common_lisp_enumeration_parses => Dialect::CommonLisp,
    emacs_lisp_enumeration_parses => Dialect::EmacsLisp,
    lfe_enumeration_parses => Dialect::Lfe,
    scheme_enumeration_parses => Dialect::Scheme,
    racket_enumeration_parses => Dialect::Racket,
    clojure_enumeration_parses => Dialect::Clojure,
    hy_enumeration_parses => Dialect::Hy,
    carp_enumeration_parses => Dialect::Carp,
    janet_enumeration_parses => Dialect::Janet,
    fennel_enumeration_parses => Dialect::Fennel,
}
