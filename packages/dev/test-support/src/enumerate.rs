//! Exhaustive S-expression enumerator.
//!
//! [`enumerate_sexprs`] yields every S-expression over a [`Lexicon`] with at
//! most a given number of nodes, each exactly once, lazily. [`count_sexprs`]
//! computes how many that is without generating anything, so a test can check
//! the enumerator against a closed-form recurrence and a pull request can
//! quote the size of the space it covered.
//!
//! # Counting rule
//!
//! * A node is an atom or a list. An empty list is one node. A list with
//!   children is `1 +` the sum of its children's node counts.
//! * Each node carries a reader-prefix chain: a sequence of at most
//!   [`Lexicon::max_prefix_chain`] prefixes drawn, with repetition and in
//!   order, from the lexicon's prefixes. The chain is part of its node and adds
//!   nothing to the node count, so `''a` is one node. The bound is what keeps
//!   the set finite: without it every node count would have infinitely many
//!   expressions.
//! * A lexicon with `p` prefixes and a bound of `m` gives every node
//!   `P = p^0 + p^1 + ... + p^m` spellings (one with no prefixes, whatever the
//!   bound, and one when the bound is `0`).
//! * Children are separated by a single space. The output has no leading or
//!   trailing whitespace. The chain is glued to its node with no space, and the
//!   prefixes of one chain are glued to each other: `'` then `'` then `a` is
//!   `''a`, and `#'` then `'` then `(a)` is `#''(a)`.
//! * An expression is one node.
//!
//! With `A` atoms, `D` delimiter pairs and `P` spellings, let `N(k)` be the
//! number of expressions with exactly `k` nodes and `S(s)` the number of
//! sequences of nodes whose counts sum to `s` (`S(0) = 1`, the empty
//! sequence):
//!
//! ```text
//! N(1) = P * (A + D)               an atom, or an empty list
//! N(k) = P * D * S(k - 1)          for k >= 2: a list around a non-empty sequence
//! S(s) = sum over j in 1..=s of N(j) * S(s - j)
//! ```
//!
//! [`count_sexprs`] returns `N(1) + ... + N(max_nodes)`. Counts saturate at
//! `u128::MAX` instead of wrapping, and so does `P`.
//!
//! # Order
//!
//! Deterministic, and smaller node counts first: every expression with `k`
//! nodes precedes every expression with `k + 1`. Within one node count:
//!
//! * One node: the atoms in lexicon order, then the empty lists in delimiter
//!   order.
//! * More nodes: the delimiter pairs in lexicon order; within one pair, the
//!   child sequences ordered by the node count of their first child
//!   (ascending), then by that child's own order, then by the rest of the
//!   sequence in the same way.
//! * Every such bare form is followed immediately by its prefixed spellings.
//!   Chains sort by length first: the empty chain, then every chain of one
//!   prefix in lexicon order, then every chain of two, and so on up to the
//!   bound. Within one length, chains compare by the lexicon positions of their
//!   prefixes, the first prefix most significant. With prefixes `'` and `#'`
//!   and a bound of `2` the spellings of `a` are `a`, `'a`, `#'a`, `''a`,
//!   `'#'a`, `#''a` and `#'#'a`.
//!
//! # Uniqueness
//!
//! Each tree is produced once. Two trees produce the same text only if the
//! lexicon itself is ambiguous, for example an atom that contains a space, or
//! prefixes `,`, `@` and `,@` together, where the chain `,` `@` and the single
//! prefix `,@` spell the same text and that one text is yielded twice (the
//! counts still count both).
//!
//! A lexicon is unambiguous for chains of every length when no prefix is a
//! prefix of another prefix, no two prefixes are equal, and no atom or opening
//! delimiter starts with a prefix. Then the leading prefix of a text is the one
//! prefix it starts with, if any, so the chain and the bare node can be read
//! back off the text uniquely. The lexicons built by [`Lexicon::small`] satisfy
//! this in every dialect, so no chain there spells a different prefix: the
//! Emacs Lisp and Scheme lexicons hold `,@` but neither `,` nor `@`.
//!
//! Whether the real parser reads a chain back as the same prefixes is a
//! separate question, checked by `tests/enumerate_exhaustive.rs` for every
//! dialect's [`Lexicon::small`], at the sizes it enumerates.

use paredit_core_syntax::dialect::Dialect;

const PAREN: (&str, &str) = ("(", ")");
const BRACKET: (&str, &str) = ("[", "]");
const BRACE: (&str, &str) = ("{", "}");

/// The longest reader-prefix chain on one node that [`Lexicon::new`] and
/// [`Lexicon::small`] allow.
pub const DEFAULT_MAX_PREFIX_CHAIN: usize = 2;

/// The atoms, reader prefixes and list delimiters an enumeration is built from.
#[derive(Debug, Clone)]
pub struct Lexicon {
    atoms: Vec<String>,
    prefixes: Vec<String>,
    delimiters: Vec<(String, String)>,
    max_prefix_chain: usize,
}

impl Lexicon {
    /// A small lexicon for `dialect`.
    ///
    /// Three atoms every dialect reads the same way (a symbol, a number and a
    /// string), the dialect's keyword or character literal where it has one,
    /// two reader prefixes, and the bracket pairs the dialect's reader admits
    /// as lists. Prefix chains are bounded by [`DEFAULT_MAX_PREFIX_CHAIN`].
    /// Every text it produces parses in `dialect`.
    ///
    /// The two prefixes are chosen so that chains stay unambiguous: neither is
    /// a prefix of the other and no atom or opening delimiter starts with
    /// either (see the module documentation). In particular no dialect gets
    /// both `,` and `@`, or both `,` and `,@`, whose chain would spell the
    /// other prefix.
    #[must_use]
    pub fn small(dialect: Dialect) -> Self {
        let (extra_atoms, prefixes, delimiters): (&[&str], &[&str], &[(&str, &str)]) = match dialect
        {
            Dialect::CommonLisp => (&[":k", "#\\a"], &["'", "#'"], &[PAREN]),
            Dialect::EmacsLisp => (&[":k", "?a"], &["'", ",@"], &[PAREN, BRACKET]),
            Dialect::Lfe => (&["#\\a"], &["'", "#'"], &[PAREN, BRACKET]),
            Dialect::Scheme => (&["#:k", "#\\a"], &["'", ",@"], &[PAREN, BRACKET]),
            Dialect::Racket => (&["#:k", "#\\a"], &["'", "#'"], &[PAREN, BRACKET, BRACE]),
            Dialect::Clojure => (&[":k", "\\a"], &["'", "@"], &[PAREN, BRACKET, BRACE]),
            Dialect::Hy => (&[":k"], &["'", "`"], &[PAREN, BRACKET, BRACE]),
            Dialect::Carp => (&["\\a"], &["'", "&"], &[PAREN, BRACKET, BRACE]),
            Dialect::Janet => (&[":k"], &["'", ";"], &[PAREN, BRACKET, BRACE]),
            Dialect::Fennel => (&[":k"], &["'", "#"], &[PAREN, BRACKET, BRACE]),
            Dialect::Unknown => (&[":k"], &["'", ","], &[PAREN, BRACKET, BRACE]),
        };
        let mut atoms: Vec<String> = ["a", "1", "\"s\""]
            .iter()
            .map(ToString::to_string)
            .collect();
        atoms.extend(extra_atoms.iter().map(ToString::to_string));
        Self::new(
            atoms,
            prefixes.iter().map(ToString::to_string).collect(),
            delimiters
                .iter()
                .map(|(open, close)| ((*open).to_owned(), (*close).to_owned()))
                .collect(),
        )
    }

    /// A lexicon from explicit parts, with prefix chains bounded by
    /// [`DEFAULT_MAX_PREFIX_CHAIN`].
    ///
    /// `atoms` must not contain whitespace, or two different trees can spell
    /// the same text. Any of the three lists may be empty: no atoms leaves
    /// only lists, no prefixes leaves every node a single spelling, and no
    /// delimiters leaves only atoms. Prefixes that can be concatenated into
    /// another prefix, or atoms that start with one, make the output repeat
    /// texts; see the module documentation.
    #[must_use]
    pub const fn new(
        atoms: Vec<String>,
        prefixes: Vec<String>,
        delimiters: Vec<(String, String)>,
    ) -> Self {
        Self {
            atoms,
            prefixes,
            delimiters,
            max_prefix_chain: DEFAULT_MAX_PREFIX_CHAIN,
        }
    }

    /// The same lexicon with prefix chains of at most `max` prefixes per node.
    /// `0` allows no prefix at all, whatever the lexicon's prefixes are.
    #[must_use]
    pub const fn with_max_prefix_chain(mut self, max: usize) -> Self {
        self.max_prefix_chain = max;
        self
    }

    /// The atoms, in enumeration order.
    #[must_use]
    pub fn atoms(&self) -> &[String] {
        &self.atoms
    }

    /// The reader prefixes, in enumeration order.
    #[must_use]
    pub fn prefixes(&self) -> &[String] {
        &self.prefixes
    }

    /// The opening and closing text of each list kind, in enumeration order.
    #[must_use]
    pub fn delimiters(&self) -> &[(String, String)] {
        &self.delimiters
    }

    /// The most prefixes one node's chain may hold.
    #[must_use]
    pub const fn max_prefix_chain(&self) -> usize {
        self.max_prefix_chain
    }
}

/// Every S-expression with at most `max_nodes` nodes over `lexicon`, once
/// each, in the order the module documentation describes.
///
/// Lazy: nothing is generated until the iterator is advanced, and no more than
/// the strings of one partially built sequence are held at a time.
pub fn enumerate_sexprs(lexicon: &Lexicon, max_nodes: usize) -> impl Iterator<Item = String> + '_ {
    (1..=max_nodes).flat_map(move |size| nodes(lexicon, size))
}

/// How many strings [`enumerate_sexprs`] yields for `max_nodes`, computed
/// from the recurrence in the module documentation without generating any.
#[must_use]
pub fn count_sexprs(lexicon: &Lexicon, max_nodes: usize) -> u128 {
    let per_node = spelling_count(lexicon.prefixes.len() as u128, lexicon.max_prefix_chain);
    let atoms = lexicon.atoms.len() as u128;
    let delimiters = lexicon.delimiters.len() as u128;

    // `exact[k]` is N(k), with an unused entry at index 0; `sequences[s]` is
    // S(s). Both grow by one entry per size, so each recurrence only reads
    // entries that already exist.
    let mut exact: Vec<u128> = vec![0];
    let mut sequences: Vec<u128> = vec![1];
    let mut total = 0_u128;
    for size in 1..=max_nodes {
        let count = if size == 1 {
            per_node.saturating_mul(atoms.saturating_add(delimiters))
        } else {
            per_node
                .saturating_mul(delimiters)
                .saturating_mul(sequences[size - 1])
        };
        exact.push(count);
        total = total.saturating_add(count);
        let ways = (1..=size).fold(0_u128, |sum, first| {
            sum.saturating_add(exact[first].saturating_mul(sequences[size - first]))
        });
        sequences.push(ways);
    }
    total
}

/// How many spellings one node has: `1 + p + p^2 + ... + p^max_chain` for `p`
/// prefixes, saturating at `u128::MAX`. Closed forms for `p <= 1` keep an
/// absurd bound from looping, and a saturated power ends the loop early.
fn spelling_count(prefixes: u128, max_chain: usize) -> u128 {
    match prefixes {
        0 => 1,
        1 => (max_chain as u128).saturating_add(1),
        _ => {
            let mut power = 1_u128;
            let mut total = 1_u128;
            for _ in 0..max_chain {
                power = power.saturating_mul(prefixes);
                total = total.saturating_add(power);
                if power == u128::MAX {
                    break;
                }
            }
            total
        }
    }
}

/// Every prefix chain of exactly `length` prefixes, each spelled as one string,
/// in lexicon order with the first prefix most significant. The empty chain,
/// for `length == 0`, is the empty string.
fn chains(lexicon: &Lexicon, length: usize) -> Box<dyn Iterator<Item = String> + '_> {
    if length == 0 {
        return Box::new(std::iter::once(String::new()));
    }
    Box::new(chains(lexicon, length - 1).flat_map(move |head| {
        lexicon
            .prefixes
            .iter()
            .map(move |prefix| format!("{head}{prefix}"))
    }))
}

/// Every prefix chain a node may carry, shortest first. Without any prefix
/// only the empty chain exists, whatever the bound is.
fn spellings(lexicon: &Lexicon) -> impl Iterator<Item = String> + '_ {
    let longest = if lexicon.prefixes.is_empty() {
        0
    } else {
        lexicon.max_prefix_chain
    };
    (0..=longest).flat_map(move |length| chains(lexicon, length))
}

/// Every expression with exactly `size` nodes, prefixed spellings included.
fn nodes(lexicon: &Lexicon, size: usize) -> Box<dyn Iterator<Item = String> + '_> {
    let bare: Box<dyn Iterator<Item = String> + '_> = if size == 1 {
        Box::new(
            lexicon.atoms.iter().cloned().chain(
                lexicon
                    .delimiters
                    .iter()
                    .map(|(open, close)| format!("{open}{close}")),
            ),
        )
    } else {
        Box::new(lexicon.delimiters.iter().flat_map(move |(open, close)| {
            sequences(lexicon, size - 1).map(move |body| format!("{open}{body}{close}"))
        }))
    };
    Box::new(
        bare.flat_map(move |text| spellings(lexicon).map(move |chain| format!("{chain}{text}"))),
    )
}

/// Every space-separated sequence of nodes whose counts sum to `size`. The
/// empty sequence, for `size == 0`, is the empty string.
fn sequences(lexicon: &Lexicon, size: usize) -> Box<dyn Iterator<Item = String> + '_> {
    if size == 0 {
        return Box::new(std::iter::once(String::new()));
    }
    Box::new((1..=size).flat_map(move |first_size| {
        nodes(lexicon, first_size).flat_map(move |first| {
            sequences(lexicon, size - first_size).map(move |rest| {
                if rest.is_empty() {
                    first.clone()
                } else {
                    format!("{first} {rest}")
                }
            })
        })
    }))
}
