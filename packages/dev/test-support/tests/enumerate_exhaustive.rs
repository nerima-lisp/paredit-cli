//! The enumerator is the foundation of every exhaustive property, so its own
//! claims are checked first: it yields exactly as many strings as the
//! closed-form count says, each once, in a fixed order, lazily, with reader
//! prefix chains bounded as documented, and every one of them is something the
//! real parser accepts in the dialect it was built for.
//!
//! The counting rule and the recurrence are in the module documentation of
//! `paredit_dev_test_support::enumerate`. The hand-checked counts below are
//! derived from it, not copied from the implementation's output.

use std::collections::HashSet;

use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::SyntaxTree;
use paredit_dev_test_support::enumerate::{
    DEFAULT_MAX_PREFIX_CHAIN, Lexicon, count_sexprs, enumerate_sexprs,
};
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

/// `count_sexprs` for 1, 2 and 3 nodes.
fn cumulative(lexicon: &Lexicon) -> [u128; 3] {
    [
        count_sexprs(lexicon, 1),
        count_sexprs(lexicon, 2),
        count_sexprs(lexicon, 3),
    ]
}

fn contains(texts: &[String], wanted: &str) -> bool {
    texts.iter().any(|text| text.as_str() == wanted)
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

/// One atom, one prefix, one delimiter pair: the chain bound alone decides how
/// many spellings P every node has, P = 1 + 1 + ... + 1 = bound + 1.
///
/// N(1) = P*2, S(1) = N(1), N(2) = P*1*S(1), S(2) = N(1)*S(1) + N(2),
/// N(3) = P*1*S(2).
///
/// * Bound 0, P = 1: N = 2, 2, 6; cumulative 2, 4, 10 (the no-prefix lexicon).
/// * Bound 1, P = 2: N(1) = 4, N(2) = 2*4 = 8, S(2) = 16 + 8 = 24,
///   N(3) = 48; cumulative 4, 12, 60.
/// * Bound 2, P = 3: N(1) = 6, N(2) = 3*6 = 18, S(2) = 36 + 18 = 54,
///   N(3) = 162; cumulative 6, 24, 186.
/// * Bound 3, P = 4: N(1) = 8, N(2) = 4*8 = 32, S(2) = 64 + 32 = 96,
///   N(3) = 384; cumulative 8, 40, 424.
#[test]
fn one_prefix_gives_one_more_spelling_per_chain_length() {
    let base = lexicon(&["a"], &["'"], &[("(", ")")]);
    let cases: [(usize, [u128; 3]); 4] = [
        (0, [2, 4, 10]),
        (1, [4, 12, 60]),
        (2, [6, 24, 186]),
        (3, [8, 40, 424]),
    ];
    for (bound, expected) in cases {
        let lexicon = base.clone().with_max_prefix_chain(bound);
        assert_eq!(cumulative(&lexicon), expected, "bound {bound}");
    }

    let with = |bound: usize| enumerate(&base.clone().with_max_prefix_chain(bound), 1);
    assert_eq!(with(0), ["a", "()"]);
    assert_eq!(with(1), ["a", "'a", "()", "'()"]);
    assert_eq!(with(2), ["a", "'a", "''a", "()", "'()", "''()"]);
}

/// The size-2 strings of one atom, one prefix, bound 1, one pair.
///
/// P = 2 and N(2) = P*D*S(1) = 2*1*4 = 8: a list around one child, the child
/// being any of the four one-node spellings `a`, `'a`, `()`, `'()` in that
/// order, each bare list followed by its prefixed spelling. The four one-node
/// strings come first.
#[test]
fn prefixed_children_and_lists_enumerate_in_the_documented_order() {
    let lexicon = lexicon(&["a"], &["'"], &[("(", ")")]).with_max_prefix_chain(1);
    assert_eq!(
        enumerate(&lexicon, 2),
        [
            // one node
            "a", "'a", "()", "'()", // two nodes
            "(a)", "'(a)", "('a)", "'('a)", "(())", "'(())", "('())", "'('())",
        ]
    );
}

/// Two prefixes, a bound of 2, no atoms besides `a` and no lists: only the
/// chains are left. P = 1 + 2 + 4 = 7, and with no delimiter N(k) = 0 for
/// k >= 2.
///
/// Chains sort by length, then by lexicon position with the first prefix most
/// significant: the empty chain, quote, backtick, then quote-quote,
/// quote-backtick, backtick-quote, backtick-backtick.
#[test]
fn two_prefixes_sort_chains_by_length_then_lexicon_order() {
    let lexicon = lexicon(&["a"], &["'", "`"], &[]);
    assert_eq!(
        enumerate(&lexicon, 1),
        ["a", "'a", "`a", "''a", "'`a", "`'a", "``a"]
    );
    assert_eq!(cumulative(&lexicon), [7, 7, 7]);

    // Bound 1: P = 3. Bound 3: P = 1 + 2 + 4 + 8 = 15.
    assert_eq!(
        count_sexprs(&lexicon.clone().with_max_prefix_chain(1), 1),
        3
    );
    assert_eq!(count_sexprs(&lexicon.with_max_prefix_chain(3), 1), 15);
}

/// One atom, two prefixes, one delimiter pair, bound 2: P = 7.
///
/// N(1) = 7*2 = 14, S(1) = 14. N(2) = 7*1*14 = 98, S(2) = 14*14 + 98 = 294.
/// N(3) = 7*294 = 2,058. Cumulative 14, 112, 2,170.
///
/// With bound 1 the two prefixes give P = 3, exactly what one prefix gives at
/// bound 2: only the spelling count enters the recurrence. N(1) = 6,
/// N(2) = 18, S(2) = 36 + 18 = 54, N(3) = 162; cumulative 6, 24, 186.
#[test]
fn two_prefixes_count_through_the_spelling_count_alone() {
    let two = lexicon(&["a"], &["'", "`"], &[("(", ")")]);
    assert_eq!(cumulative(&two), [14, 112, 2_170]);

    let two_bound_one = two.with_max_prefix_chain(1);
    let one_bound_two = lexicon(&["a"], &["'"], &[("(", ")")]).with_max_prefix_chain(2);
    assert_eq!(cumulative(&two_bound_one), [6, 24, 186]);
    assert_eq!(cumulative(&one_bound_two), [6, 24, 186]);
}

/// Spellings per node, P = p^0 + ... + p^bound, for atoms only (one atom, no
/// delimiters), where `count_sexprs` at any size is P itself.
///
/// | p \ bound | 0 | 1 | 2  | 3  | 4   |
/// |-----------|---|---|----|----|-----|
/// | 0         | 1 | 1 | 1  | 1  | 1   |
/// | 1         | 1 | 2 | 3  | 4  | 5   |
/// | 2         | 1 | 3 | 7  | 15 | 31  |
/// | 3         | 1 | 4 | 13 | 40 | 121 |
///
/// (p = 3: 1, 1 + 3, + 9, + 27, + 81.)
#[test]
fn spelling_counts_follow_the_geometric_sum() {
    let table: [[u128; 5]; 4] = [
        [1, 1, 1, 1, 1],
        [1, 2, 3, 4, 5],
        [1, 3, 7, 15, 31],
        [1, 4, 13, 40, 121],
    ];
    let prefix_pool = ["'", "`", ";"];
    for (prefix_count, row) in table.iter().enumerate() {
        let base = lexicon(&["a"], &prefix_pool[..prefix_count], &[]);
        for (bound, expected) in row.iter().enumerate() {
            let lexicon = base.clone().with_max_prefix_chain(bound);
            for max_nodes in [1, 5] {
                assert_eq!(
                    count_sexprs(&lexicon, max_nodes),
                    *expected,
                    "{prefix_count} prefixes, bound {bound}, {max_nodes} nodes"
                );
            }
            let texts = enumerate(&lexicon, 1);
            let distinct: HashSet<&String> = texts.iter().collect();
            assert_eq!(
                texts.len() as u128,
                *expected,
                "{prefix_count} prefixes, bound {bound}: strings yielded"
            );
            assert_eq!(
                distinct.len(),
                texts.len(),
                "{prefix_count} prefixes, bound {bound}: repeated string"
            );
        }
    }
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

    // Two atoms, one prefix, default bound 2: P = 3, so 2 * 3 = 6 strings; with
    // bound 1, P = 2 and 4 strings. No delimiters: nothing beyond one node.
    let atoms_only = lexicon(&["a", "b"], &["'"], &[]);
    assert_eq!(count_sexprs(&atoms_only, 5), 6);
    assert_eq!(
        enumerate(&atoms_only, 5),
        ["a", "'a", "''a", "b", "'b", "''b"]
    );
    let atoms_only = atoms_only.with_max_prefix_chain(1);
    assert_eq!(count_sexprs(&atoms_only, 5), 4);
    assert_eq!(enumerate(&atoms_only, 5), ["a", "'a", "b", "'b"]);

    let some = lexicon(&["a"], &[], &[("(", ")")]);
    assert_eq!(count_sexprs(&some, 0), 0);
    assert!(enumerate(&some, 0).is_empty());

    // Without prefixes the bound is irrelevant, however large: one spelling, and
    // neither the count nor the enumeration loops over the bound.
    let unbounded = lexicon(&["a"], &[], &[]).with_max_prefix_chain(usize::MAX);
    assert_eq!(count_sexprs(&unbounded, 3), 1);
    assert_eq!(enumerate(&unbounded, 3), ["a"]);
}

#[test]
fn counts_saturate_instead_of_wrapping() {
    let lexicon = lexicon(&["a"], &[], &[("(", ")")]);
    assert_eq!(count_sexprs(&lexicon, 400), u128::MAX);

    // Two prefixes at bound 200: P = 2^0 + ... + 2^200 exceeds u128::MAX, so
    // the spelling count itself saturates.
    let spellings = lexicon_with_chain(&["a"], &["'", "`"], 200);
    assert_eq!(count_sexprs(&spellings, 1), u128::MAX);

    // One prefix has P = bound + 1, which needs no loop over the bound.
    let one = lexicon_with_chain(&["a"], &["'"], 1_000_000);
    assert_eq!(count_sexprs(&one, 1), 1_000_001);
    let one = lexicon_with_chain(&["a"], &["'"], usize::MAX);
    assert_eq!(count_sexprs(&one, 1), usize::MAX as u128 + 1);
}

fn lexicon_with_chain(atoms: &[&str], prefixes: &[&str], bound: usize) -> Lexicon {
    lexicon(atoms, prefixes, &[]).with_max_prefix_chain(bound)
}

// ---------------------------------------------------------------------------
// The chain bound as a parameter
// ---------------------------------------------------------------------------

#[test]
fn the_chain_bound_defaults_to_two_and_can_be_changed() {
    assert_eq!(DEFAULT_MAX_PREFIX_CHAIN, 2);
    assert_eq!(lexicon(&["a"], &["'"], &[]).max_prefix_chain(), 2);
    for dialect in DIALECTS {
        assert_eq!(Lexicon::small(dialect).max_prefix_chain(), 2, "{dialect:?}");
    }

    let base = lexicon(&["a"], &["'"], &[("(", ")")]);
    let changed = base.clone().with_max_prefix_chain(5);
    assert_eq!(changed.max_prefix_chain(), 5);
    // The builder touches nothing else.
    assert_eq!(changed.atoms(), base.atoms());
    assert_eq!(changed.prefixes(), base.prefixes());
    assert_eq!(changed.delimiters(), base.delimiters());
}

/// The number of prefixes in the longest chain `text` contains, reading it left
/// to right and taking whichever of `prefixes` starts at each position. A chain
/// is a run of consecutive prefixes: the node after it, or a space or
/// delimiter, ends the run. Only meaningful when no prefix starts another and
/// no atom starts with one, which `chain_ambiguity` checks for the lexicons
/// used here.
fn longest_chain(text: &str, prefixes: &[&str]) -> usize {
    let mut longest = 0_usize;
    let mut run = 0_usize;
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        if let Some(prefix) = prefixes.iter().find(|prefix| rest.starts_with(**prefix)) {
            run += 1;
            longest = longest.max(run);
            rest = &rest[prefix.len()..];
        } else {
            run = 0;
            rest = &rest[next.len_utf8()..];
        }
    }
    longest
}

/// Two single-character prefixes, two atoms, one pair, two nodes, for every
/// bound 0 to 3: no chain is longer than the bound and the bound is reached.
///
/// With A = 2 and D = 1, N(1) = P*3 and N(2) = P*1*S(1) = P*N(1), and
/// P = 1, 3, 7, 15 for bounds 0 to 3. Bound 0: 3 + 3 = 6. Bound 1: 9 + 27 = 36.
/// Bound 2: 21 + 147 = 168. Bound 3: 45 + 675 = 720.
#[test]
fn no_chain_exceeds_the_bound_and_the_bound_is_reached() {
    let base = lexicon(&["a", "b"], &["'", "`"], &[("(", ")")]);
    let expected_counts = [6_u128, 36, 168, 720];
    for (bound, expected) in expected_counts.into_iter().enumerate() {
        let lexicon = base.clone().with_max_prefix_chain(bound);
        let texts = enumerate(&lexicon, 2);
        assert_eq!(texts.len() as u128, expected, "bound {bound}");
        let mut longest = 0_usize;
        for text in &texts {
            let run = longest_chain(text, &["'", "`"]);
            assert!(run <= bound, "bound {bound}: {text:?} has a chain of {run}");
            longest = longest.max(run);
        }
        assert_eq!(longest, bound, "bound {bound} is never reached");
    }
}

/// Chains of two exist at the default bound, at every node count and for both
/// kinds of node, including multi-byte prefixes in either order.
#[test]
fn chains_of_two_appear() {
    let lexicon = lexicon(&["a"], &["'", "#'"], &[("(", ")")]);
    let texts = enumerate(&lexicon, 2);
    for wanted in [
        "''a", "#''a", "'#'a", "#'#'a", "''()", "#'#'()", "''(a)", "#''(a)", "'#'(a)",
    ] {
        assert!(contains(&texts, wanted), "{wanted:?} was never enumerated");
    }
    // Nothing is longer than the bound, and the bound is reached.
    let longest = texts
        .iter()
        .map(|text| longest_chain(text, &["'", "#'"]))
        .max();
    assert_eq!(longest, Some(2));
}

/// With a bound of 1 the chains of two are gone and the single prefixes stay.
#[test]
fn chains_of_two_disappear_at_bound_one() {
    let lexicon = lexicon(&["a"], &["'", "#'"], &[("(", ")")]).with_max_prefix_chain(1);
    let texts = enumerate(&lexicon, 2);
    for wanted in ["'a", "#'a", "'()", "#'(a)", "('a)", "(#'a)"] {
        assert!(contains(&texts, wanted), "{wanted:?} was never enumerated");
    }
    // No chain of two, and the single prefixes are what is left.
    let longest = texts
        .iter()
        .map(|text| longest_chain(text, &["'", "#'"]))
        .max();
    assert_eq!(longest, Some(1));
    assert!(!contains(&texts, "''a"));
    assert!(!contains(&texts, "#''(a)"));
}

// ---------------------------------------------------------------------------
// Chains cannot merge into another prefix
// ---------------------------------------------------------------------------

/// Why a lexicon's prefix chains could spell the same text two ways, if they
/// can. The conditions are the ones the module documentation gives: no empty
/// prefix, no prefix that starts another (this includes equal prefixes), and no
/// atom or opening delimiter that starts with a prefix. Then the first prefix of
/// a text, if any, is the one prefix it starts with, so chain and node read back
/// uniquely.
fn chain_ambiguity(lexicon: &Lexicon) -> Option<String> {
    let prefixes = lexicon.prefixes();
    for (index, prefix) in prefixes.iter().enumerate() {
        if prefix.is_empty() {
            return Some("an empty prefix".to_owned());
        }
        for (other_index, other) in prefixes.iter().enumerate() {
            if index != other_index && other.starts_with(prefix.as_str()) {
                return Some(format!("prefix {prefix:?} starts prefix {other:?}"));
            }
        }
        if let Some(atom) = lexicon
            .atoms()
            .iter()
            .find(|atom| atom.starts_with(prefix.as_str()))
        {
            return Some(format!("atom {atom:?} starts with prefix {prefix:?}"));
        }
        if let Some((open, _)) = lexicon
            .delimiters()
            .iter()
            .find(|(open, _)| open.starts_with(prefix.as_str()))
        {
            return Some(format!("opener {open:?} starts with prefix {prefix:?}"));
        }
    }
    None
}

/// Every dialect's small lexicon, including `Dialect::Unknown`, whose lexicon
/// the enumerator also builds.
#[test]
fn small_lexicon_chains_are_unambiguous_in_every_dialect() {
    for dialect in DIALECTS.into_iter().chain([Dialect::Unknown]) {
        let small = Lexicon::small(dialect);
        assert_eq!(
            small.prefixes().len(),
            2,
            "{dialect:?} should keep two prefixes"
        );
        assert_eq!(
            chain_ambiguity(&small),
            None,
            "{dialect:?} small lexicon has ambiguous prefix chains"
        );
    }
}

/// The checker itself is not vacuous: prefixes `,`, `@` and `,@` together are
/// ambiguous, and the enumerator then repeats a text.
///
/// P = 1 + 3 + 9 = 13 spellings, so `count_sexprs` is 13 for the one atom `a`.
/// The nine two-prefix chains are `,,`, `,@`, `,,@`, `@,`, `@@`, `@,@`, `,@,`,
/// `,@@`, `,@,@`; the chain `,` `@` spells `,@`, which is also the single
/// prefix `,@`. So one text is produced twice and 12 texts are distinct.
#[test]
fn ambiguous_prefixes_are_detected_and_repeat_a_text() {
    let ambiguous = lexicon(&["a"], &[",", "@", ",@"], &[]);
    assert!(chain_ambiguity(&ambiguous).is_some());

    assert_eq!(count_sexprs(&ambiguous, 1), 13);
    let texts = enumerate(&ambiguous, 1);
    assert_eq!(texts.len(), 13);
    let distinct: HashSet<&String> = texts.iter().collect();
    assert_eq!(distinct.len(), 12);
    assert_eq!(
        texts.iter().filter(|text| text.as_str() == ",@a").count(),
        2
    );

    // An atom that starts with a prefix is detected too.
    assert!(chain_ambiguity(&lexicon(&["@x"], &["@"], &[])).is_some());
    // An unambiguous lexicon of the same shape is not.
    assert_eq!(chain_ambiguity(&lexicon(&["a"], &["'", "`"], &[])), None);
}

// ---------------------------------------------------------------------------
// Hand-checked counts of every dialect's small lexicon
// ---------------------------------------------------------------------------

/// Cumulative counts at 1, 2 and 3 nodes of `Lexicon::small`, by dialect: the
/// first array with chains bounded by 1 (P = 3), the second at the default
/// bound of 2 (P = 7). The second bound is the one a test normally sees.
///
/// With A atoms and D pairs: N(1) = P*(A + D), N(2) = P*D*N(1),
/// N(3) = P*D*(N(1)^2 + N(2)); cumulative is the running sum.
///
/// | dialects                | A | D | P | N(1) | N(2) | N(3)   | cumulative        |
/// |-------------------------|---|---|---|------|------|--------|-------------------|
/// | Common Lisp             | 5 | 1 | 3 | 18   | 54   | 1,134  | 18, 72, 1,206     |
/// | Emacs Lisp, Scheme      | 5 | 2 | 3 | 21   | 126  | 3,402  | 21, 147, 3,549    |
/// | LFE                     | 4 | 2 | 3 | 18   | 108  | 2,592  | 18, 126, 2,718    |
/// | Racket, Clojure         | 5 | 3 | 3 | 24   | 216  | 7,128  | 24, 240, 7,368    |
/// | Hy, Carp, Janet, Fennel | 4 | 3 | 3 | 21   | 189  | 5,670  | 21, 210, 5,880    |
/// | Common Lisp             | 5 | 1 | 7 | 42   | 294  | 14,406 | 42, 336, 14,742   |
/// | Emacs Lisp, Scheme      | 5 | 2 | 7 | 49   | 686  | 43,218 | 49, 735, 43,953   |
/// | LFE                     | 4 | 2 | 7 | 42   | 588  | 32,928 | 42, 630, 33,558   |
/// | Racket, Clojure         | 5 | 3 | 7 | 56   | 1,176| 90,552 | 56, 1,232, 91,784 |
/// | Hy, Carp, Janet, Fennel | 4 | 3 | 7 | 49   | 1,029| 72,030 | 49, 1,078, 73,108 |
///
/// For example Racket at P = 7: N(1) = 7*8 = 56, N(2) = 7*3*56 = 1,176,
/// N(3) = 7*3*(56^2 + 1,176) = 21 * 4,312 = 90,552.
const SMALL_COUNTS: [(Dialect, [u128; 3], [u128; 3]); 10] = [
    (Dialect::CommonLisp, [18, 72, 1_206], [42, 336, 14_742]),
    (Dialect::EmacsLisp, [21, 147, 3_549], [49, 735, 43_953]),
    (Dialect::Lfe, [18, 126, 2_718], [42, 630, 33_558]),
    (Dialect::Scheme, [21, 147, 3_549], [49, 735, 43_953]),
    (Dialect::Racket, [24, 240, 7_368], [56, 1_232, 91_784]),
    (Dialect::Clojure, [24, 240, 7_368], [56, 1_232, 91_784]),
    (Dialect::Hy, [21, 210, 5_880], [49, 1_078, 73_108]),
    (Dialect::Carp, [21, 210, 5_880], [49, 1_078, 73_108]),
    (Dialect::Janet, [21, 210, 5_880], [49, 1_078, 73_108]),
    (Dialect::Fennel, [21, 210, 5_880], [49, 1_078, 73_108]),
];

#[test]
fn small_lexicon_counts_match_the_hand_derivation() {
    assert_eq!(SMALL_COUNTS.map(|(dialect, _, _)| dialect), DIALECTS);
    for (dialect, bound_one, bound_two) in SMALL_COUNTS {
        let small = Lexicon::small(dialect);
        assert_eq!(cumulative(&small), bound_two, "{dialect:?} default bound");
        assert_eq!(
            cumulative(&small.with_max_prefix_chain(1)),
            bound_one,
            "{dialect:?} bound 1"
        );
    }
}

/// A bound of 0 is the lexicon without prefixes: the same counts and the same
/// strings.
#[test]
fn a_bound_of_zero_is_the_lexicon_without_prefixes() {
    for dialect in DIALECTS {
        let small = Lexicon::small(dialect);
        let bare = Lexicon::new(
            small.atoms().to_vec(),
            Vec::new(),
            small.delimiters().to_vec(),
        );
        let zero = small.with_max_prefix_chain(0);
        for max_nodes in 1..=5 {
            assert_eq!(
                count_sexprs(&zero, max_nodes),
                count_sexprs(&bare, max_nodes),
                "{dialect:?}, {max_nodes} nodes"
            );
        }
        assert_eq!(enumerate(&zero, 3), enumerate(&bare, 3), "{dialect:?}");
    }
}

// ---------------------------------------------------------------------------
// Count equals what is enumerated, for every dialect
// ---------------------------------------------------------------------------

/// `Lexicon::small` with the first two atoms, no prefixes, every delimiter
/// pair: deeper trees for the same text budget.
fn deep(dialect: Dialect) -> Lexicon {
    let small = Lexicon::small(dialect);
    Lexicon::new(
        small.atoms()[..2].to_vec(),
        Vec::new(),
        small.delimiters().to_vec(),
    )
}

/// `Lexicon::small` with one atom and one delimiter pair but every prefix and
/// chains of up to `bound` prefixes: the prefixed spellings at depth.
fn prefixed(dialect: Dialect, bound: usize) -> Lexicon {
    let small = Lexicon::small(dialect);
    Lexicon::new(
        small.atoms()[..1].to_vec(),
        small.prefixes().to_vec(),
        small.delimiters()[..1].to_vec(),
    )
    .with_max_prefix_chain(bound)
}

/// The `prefixed` passes: chain bound, node count, and the count of strings
/// that makes, the same in every dialect (two prefixes, one atom, one pair,
/// so A = 1, D = 1, and P = 1 + 2 + ... + 2^bound).
///
/// * Bound 1, 4 nodes. P = 3: N(1) = 6, N(2) = 3*6 = 18, S(2) = 36 + 18 = 54,
///   N(3) = 162, S(3) = 6*54 + 18*6 + 162 = 594, N(4) = 3*594 = 1,782.
///   Cumulative 6 + 18 + 162 + 1,782 = 1,968.
/// * Bound 2, 3 nodes. P = 7: N(1) = 14, N(2) = 7*14 = 98,
///   S(2) = 196 + 98 = 294, N(3) = 7*294 = 2,058. Cumulative 2,170. A fourth
///   node would add 7 * (14*294 + 98*14 + 2,058) = 7 * 7,546 = 52,822, which
///   takes this pass past [`PARSE_BUDGET`] (2,170 + 52,822 = 54,992).
/// * Bound 3, 3 nodes. P = 15: N(1) = 30, N(2) = 15*30 = 450,
///   S(2) = 900 + 450 = 1,350, N(3) = 15*1,350 = 20,250. Cumulative 20,730.
const PREFIXED_PASSES: [(usize, usize, u128); 3] = [(1, 4, 1_968), (2, 3, 2_170), (3, 3, 20_730)];

/// The largest node count up to `cap` whose total stays within `budget`.
fn largest_size_within(lexicon: &Lexicon, budget: u128, cap: usize) -> usize {
    (1..=cap)
        .take_while(|size| count_sexprs(lexicon, *size) <= budget)
        .last()
        .unwrap_or(0)
}

#[test]
fn count_equals_the_number_enumerated_for_every_dialect() {
    for dialect in DIALECTS {
        let small = Lexicon::small(dialect);
        let small_size = largest_size_within(&small, PARSE_BUDGET, 3);
        assert!(
            small_size >= 2,
            "{dialect:?} small lexicon only fits {small_size} nodes in the budget"
        );
        for max_nodes in 1..=small_size {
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
        for (bound, nodes, _) in PREFIXED_PASSES {
            let prefixed = prefixed(dialect, bound);
            for max_nodes in 1..=nodes {
                assert_eq!(
                    enumerate_sexprs(&prefixed, max_nodes).count() as u128,
                    count_sexprs(&prefixed, max_nodes),
                    "{dialect:?} prefixed lexicon, bound {bound}, max_nodes {max_nodes}"
                );
            }
        }
    }
}

#[test]
fn nothing_is_yielded_twice_and_two_runs_agree() {
    let check = |label: &str, lexicon: &Lexicon, max_nodes: usize| {
        let first = enumerate(lexicon, max_nodes);
        let second = enumerate(lexicon, max_nodes);
        assert_eq!(first, second, "{label} enumeration is not deterministic");

        let distinct: HashSet<&String> = first.iter().collect();
        assert_eq!(
            distinct.len(),
            first.len(),
            "{label} enumeration repeats a string"
        );
    };
    for dialect in DIALECTS {
        // Chains of one and two prefixes inside lists, at the largest size the
        // budget allows.
        let small = Lexicon::small(dialect);
        check(
            &format!("{dialect:?} small"),
            &small,
            largest_size_within(&small, PARSE_BUDGET, 3),
        );
        // Chains of three, which the small lexicon does not reach by default.
        check(
            &format!("{dialect:?} prefixed, bound 3"),
            &prefixed(dialect, 3),
            2,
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
    // The atom with its three spellings (bound 2), then the empty parentheses
    // with theirs.
    assert_eq!(head, ["a", "'a", "''a", "()", "'()", "''()"]);
}

// ---------------------------------------------------------------------------
// Every enumerated string parses in its dialect
// ---------------------------------------------------------------------------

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

/// Parses everything four lexicons per dialect enumerate. A chain is parsed by
/// the same loop whatever its length, so the passes cover chains of 1, 2 and 3
/// prefixes in turn, each at the depth the budget allows.
///
/// * `Lexicon::small` at its default bound of 2, at the largest size up to 5
///   nodes whose count stays within [`PARSE_BUDGET`]. Counts (`SMALL_COUNTS`,
///   derived by hand from the recurrence): Common Lisp 14,742 strings, Emacs
///   Lisp and Scheme 43,953, and LFE 33,558, all at 3 nodes; Racket and Clojure
///   1,232, and Hy, Carp, Janet and Fennel 1,078, all at 2 nodes (their 3-node
///   counts, 91,784 and 73,108, exceed the budget). Chains give every node 7
///   spellings, which is what limits the depth.
/// * `Lexicon::small` with chains bounded by 1: the single-prefix lexicon, which
///   fits more nodes. Counts: Common Lisp 27,936 strings at 4 nodes; Emacs Lisp
///   and Scheme 3,549, LFE 2,718, Racket and Clojure 7,368, and Hy, Carp, Janet
///   and Fennel 5,880, all at 3 nodes.
/// * `deep`: the first two atoms, no prefixes, every delimiter pair, at 5
///   nodes. Counts by number of delimiter pairs: 1 pair 375, 2 pairs 3,292,
///   3 pairs 14,405. Common Lisp has one pair; Emacs Lisp, LFE and Scheme two;
///   the other six dialects three.
/// * `prefixed`: the first atom, every prefix, the first pair, at the depth
///   `PREFIXED_PASSES` gives for each chain bound: 1,968 strings at bound 1
///   (4 nodes), 2,170 at bound 2 (3 nodes), 20,730 at bound 3 (3 nodes), in
///   every dialect.
fn assert_dialect_parses(dialect: Dialect) {
    let small = Lexicon::small(dialect);
    let small_size = largest_size_within(&small, PARSE_BUDGET, 5);
    assert!(
        small_size >= 2,
        "{dialect:?} small lexicon only fits {small_size} nodes in the budget"
    );
    assert_eq!(
        assert_all_parse(dialect, &small, small_size),
        count_sexprs(&small, small_size)
    );

    let single = small.with_max_prefix_chain(1);
    let single_size = largest_size_within(&single, PARSE_BUDGET, 5);
    assert!(
        single_size >= 3,
        "{dialect:?} single-prefix lexicon only fits {single_size} nodes in the budget"
    );
    assert_eq!(
        assert_all_parse(dialect, &single, single_size),
        count_sexprs(&single, single_size)
    );

    let deep = deep(dialect);
    assert_eq!(assert_all_parse(dialect, &deep, 5), count_sexprs(&deep, 5));

    for (bound, nodes, expected) in PREFIXED_PASSES {
        let prefixed = prefixed(dialect, bound);
        assert_eq!(
            count_sexprs(&prefixed, nodes),
            expected,
            "{dialect:?} prefixed, bound {bound}"
        );
        assert_eq!(
            assert_all_parse(dialect, &prefixed, nodes),
            expected,
            "{dialect:?} prefixed, bound {bound}"
        );
    }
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
