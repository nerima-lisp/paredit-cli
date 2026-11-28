//! Existing example inputs, mixed into generated ones.
//!
//! A generator explores; it does not remember. The inputs that once broke the
//! parser, the formatter or an edit are written down as fixtures and corpus
//! files, and a property over generated documents alone never sees them again.
//! [`SeedCorpus::mixed_strategy`] puts them back: it yields a seed most of the
//! time and a generated document the rest, so every run replays the known
//! inputs and still explores.
//!
//! [`SeedCorpus::builtin`] is the starter set. A phase that has inputs of its
//! own (a lint rule's fixtures, say) adds them with [`SeedCorpus::with`] or
//! [`SeedCorpus::add_dir`] and mixes the result, so the starter set is not the
//! ceiling.
//!
//! # Where the builtin seeds live
//!
//! They are `include_str!`-ed from `seeds/<dialect>/*.txt` in this package, so
//! the crate does not depend on the layout of the rest of the repository. The
//! extension is `.txt` on purpose: the repository formatter rewrites every
//! file with a Lisp extension, and a seed is only worth anything byte for byte.
//!
//! Each file is a complete document that its dialect's reader accepts
//! ([`SeedCorpus::builtin`]'s unit test parses every one). Inputs that a reader
//! must *refuse* are kept apart in [`SeedCorpus::builtin_invalid`] so they never
//! reach a property that expects valid input.

use std::fs;
use std::io;
use std::path::Path;

use paredit_core_syntax::dialect::Dialect;
use proptest::sample::select;
use proptest::strategy::{BoxedStrategy, Strategy, Union};

/// One named example input and the dialect it is written in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seed {
    pub dialect: Dialect,
    /// A label for failure messages: a file name, or a short description.
    pub name: String,
    pub text: String,
}

/// A set of [`Seed`]s, in insertion order.
#[derive(Debug, Clone, Default)]
pub struct SeedCorpus {
    seeds: Vec<Seed>,
}

macro_rules! builtin_seed {
    ($dialect:ident, $dir:literal, $name:literal) => {
        (
            Dialect::$dialect,
            $name,
            include_str!(concat!("../seeds/", $dir, "/", $name, ".txt")),
        )
    };
}

// Provenance: the Common Lisp `basic`, `bar-quoted-symbol`,
// `character-delimiters`, `feature-expressions`, `nested-block-comment` and
// `numeric-dispatch` files are copies of `fuzz/corpus/parse/*.lisp`;
// `circular-literal` is the parse-test form of the corpus's circular literal.
// The `lfe/collections`, `carp/sigils`, `carp/characters`, `hy/commas` and
// `clojure/reader-conditionals` files are inputs that
// `packages/core/syntax/src/sexpr/tests/parser.rs` asserts on. The rest are
// small hand-written documents that exercise one reader prefix each.
const BUILTIN: &[(Dialect, &str, &str)] = &[
    builtin_seed!(CommonLisp, "common-lisp", "basic"),
    builtin_seed!(CommonLisp, "common-lisp", "bar-quoted-symbol"),
    builtin_seed!(CommonLisp, "common-lisp", "character-delimiters"),
    builtin_seed!(CommonLisp, "common-lisp", "circular-literal"),
    builtin_seed!(CommonLisp, "common-lisp", "feature-expressions"),
    builtin_seed!(CommonLisp, "common-lisp", "nested-block-comment"),
    builtin_seed!(CommonLisp, "common-lisp", "numeric-dispatch"),
    builtin_seed!(CommonLisp, "common-lisp", "reader-prefixes"),
    builtin_seed!(EmacsLisp, "emacs-lisp", "basic"),
    builtin_seed!(EmacsLisp, "emacs-lisp", "quoting"),
    builtin_seed!(EmacsLisp, "emacs-lisp", "characters"),
    builtin_seed!(Lfe, "lfe", "basic"),
    builtin_seed!(Lfe, "lfe", "collections"),
    builtin_seed!(Lfe, "lfe", "quasiquote"),
    builtin_seed!(Scheme, "scheme", "basic"),
    builtin_seed!(Scheme, "scheme", "quasiquote-and-vector"),
    builtin_seed!(Scheme, "scheme", "bracket-let-and-datum-comment"),
    builtin_seed!(Scheme, "scheme", "characters"),
    builtin_seed!(Racket, "racket", "basic"),
    builtin_seed!(Racket, "racket", "syntax-rules"),
    builtin_seed!(Racket, "racket", "brackets-and-datum-comment"),
    builtin_seed!(Clojure, "clojure", "basic"),
    builtin_seed!(Clojure, "clojure", "macros"),
    builtin_seed!(Clojure, "clojure", "literals"),
    builtin_seed!(Clojure, "clojure", "reader-conditionals"),
    builtin_seed!(Hy, "hy", "basic"),
    builtin_seed!(Hy, "hy", "quoting"),
    builtin_seed!(Hy, "hy", "commas"),
    builtin_seed!(Carp, "carp", "basic"),
    builtin_seed!(Carp, "carp", "sigils"),
    builtin_seed!(Carp, "carp", "characters"),
    builtin_seed!(Janet, "janet", "basic"),
    builtin_seed!(Janet, "janet", "literals"),
    builtin_seed!(Janet, "janet", "macros"),
    builtin_seed!(Fennel, "fennel", "basic"),
    builtin_seed!(Fennel, "fennel", "macros"),
    builtin_seed!(Fennel, "fennel", "tables"),
];

/// Inputs a reader must refuse, as `(dialect, name, text)`.
///
/// Inline rather than files, because the exact bytes are the point: a trailing
/// newline turns the Emacs Lisp `?\` from a truncated escape into the character
/// literal for a newline, and an editor adds one without being asked.
const BUILTIN_INVALID: &[(Dialect, &str, &str)] = &[
    (Dialect::CommonLisp, "deep-unclosed", "(((((((((((((((((((("),
    (Dialect::Scheme, "dangling-quote", "(a ')"),
    (Dialect::EmacsLisp, "truncated-escaped-char", "?\\"),
    (Dialect::Lfe, "truncated-char-prefix", "(f #\\"),
];

fn corpus_from(table: &[(Dialect, &str, &str)]) -> SeedCorpus {
    SeedCorpus {
        seeds: table
            .iter()
            .map(|&(dialect, name, text)| Seed {
                dialect,
                name: name.to_owned(),
                text: text.to_owned(),
            })
            .collect(),
    }
}

impl SeedCorpus {
    /// A corpus with no seeds.
    #[must_use]
    pub const fn new() -> Self {
        Self { seeds: Vec::new() }
    }

    /// The starter seeds: at least three valid documents for each of the ten
    /// real dialects, and none for [`Dialect::Unknown`].
    ///
    /// Every one parses in its own dialect, so a property that expects valid
    /// input can use them all. Most come from the parser's fuzz corpus and its
    /// unit-test inputs; see the files under `seeds/`.
    #[must_use]
    pub fn builtin() -> Self {
        corpus_from(BUILTIN)
    }

    /// Inputs a dialect's reader must refuse, such as the truncated literals
    /// that once crashed it.
    ///
    /// Never mix these into a property that expects valid input. They are for
    /// properties about refusal: "returns an error, does not panic".
    #[must_use]
    pub fn builtin_invalid() -> Self {
        corpus_from(BUILTIN_INVALID)
    }

    /// Adds one seed. This is how a package contributes its own examples.
    #[must_use]
    pub fn with(
        mut self,
        dialect: Dialect,
        name: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        self.seeds.push(Seed {
            dialect,
            name: name.into(),
            text: text.into(),
        });
        self
    }

    /// Appends every seed of `other`.
    pub fn extend(&mut self, other: Self) {
        self.seeds.extend(other.seeds);
    }

    /// Adds every file directly in `dir` whose extension names a dialect
    /// (`.lisp`, `.clj`, `.rkt`, ...), taking the dialect from
    /// [`Dialect::detect`] and the seed name from the file name.
    ///
    /// Files are added in file-name order, so the result does not depend on the
    /// order the file system lists them. Files with another extension, and
    /// subdirectories, are skipped: this is not a recursive walk.
    ///
    /// # Errors
    ///
    /// Fails if `dir` cannot be listed or a matching file cannot be read as
    /// UTF-8 text. The error names the file.
    pub fn add_dir(mut self, dir: &Path) -> io::Result<Self> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_file() {
                paths.push(path);
            }
        }
        paths.sort();

        for path in paths {
            let dialect = Dialect::detect(Some(path.as_path()), None);
            if dialect == Dialect::Unknown {
                continue;
            }
            let text = fs::read_to_string(&path).map_err(|error| {
                io::Error::new(error.kind(), format!("{}: {error}", path.display()))
            })?;
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            self.seeds.push(Seed {
                dialect,
                name,
                text,
            });
        }
        Ok(self)
    }

    /// Every seed, in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = &Seed> {
        self.seeds.iter()
    }

    /// The seeds written in `dialect`, in insertion order.
    #[must_use]
    pub fn for_dialect(&self, dialect: Dialect) -> Vec<&Seed> {
        self.seeds
            .iter()
            .filter(|seed| seed.dialect == dialect)
            .collect()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.seeds.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.seeds.is_empty()
    }

    /// A strategy that yields one of this corpus's seeds for `dialect` with
    /// weight `seed_weight` and a `generated` document with weight 1.
    ///
    /// With `seed_weight` 1 the two are even; with 3 a seed comes up three
    /// times in four.
    ///
    /// # Panics
    ///
    /// Panics if the corpus has no seed for `dialect`, or if `seed_weight` is
    /// zero. Either would quietly turn this into the generated strategy alone,
    /// and a mix that has stopped replaying the regression inputs looks exactly
    /// like one that still does. The panic fires when the strategy is built, so
    /// the test fails before it runs a single case.
    pub fn mixed_strategy(
        &self,
        dialect: Dialect,
        generated: BoxedStrategy<String>,
        seed_weight: u32,
    ) -> BoxedStrategy<String> {
        assert!(
            seed_weight > 0,
            "mixed_strategy: seed_weight must be at least 1, or no seed is ever drawn"
        );
        let texts: Vec<String> = self
            .for_dialect(dialect)
            .into_iter()
            .map(|seed| seed.text.clone())
            .collect();
        assert!(
            !texts.is_empty(),
            "mixed_strategy: the corpus has no seed for dialect {dialect}; \
             a mix without seeds silently drops the regression inputs it exists to replay"
        );
        Union::new_weighted(vec![(seed_weight, select(texts).boxed()), (1, generated)]).boxed()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use paredit_core_syntax::sexpr::SyntaxTree;
    use proptest::strategy::{Just, ValueTree};
    use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

    use super::*;

    fn real_dialects() -> impl Iterator<Item = Dialect> {
        Dialect::ALL
            .into_iter()
            .filter(|dialect| *dialect != Dialect::Unknown)
    }

    fn sample(strategy: &BoxedStrategy<String>, draws: usize) -> Vec<String> {
        let mut runner = TestRunner::new_with_rng(
            Config::default(),
            TestRng::from_seed(RngAlgorithm::ChaCha, &[7_u8; 32]),
        );
        (0..draws)
            .map(|_| strategy.new_tree(&mut runner).expect("tree").current())
            .collect()
    }

    fn scratch_dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("paredit-seeds-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    #[test]
    fn builtin_has_at_least_three_seeds_for_each_real_dialect() {
        let corpus = SeedCorpus::builtin();
        for dialect in real_dialects() {
            let count = corpus.for_dialect(dialect).len();
            assert!(count >= 3, "{dialect} has only {count} builtin seed(s)");
        }
        assert_eq!(corpus.len(), BUILTIN.len());
        assert!(!corpus.is_empty());
    }

    #[test]
    fn builtin_seed_names_are_unique_per_dialect_and_texts_are_not_empty() {
        let mut seen = BTreeSet::new();
        for seed in SeedCorpus::builtin().iter() {
            assert!(!seed.text.trim().is_empty(), "{} is empty", seed.name);
            assert!(
                seen.insert((seed.dialect.label(), seed.name.clone())),
                "duplicate builtin seed {} for {}",
                seed.name,
                seed.dialect
            );
        }
    }

    #[test]
    fn every_builtin_seed_parses_in_its_own_dialect_and_round_trips() {
        for seed in SeedCorpus::builtin().iter() {
            let tree =
                SyntaxTree::parse_with_dialect(&seed.text, seed.dialect).unwrap_or_else(|error| {
                    panic!(
                        "builtin seed {} does not parse as {}: {error:?}",
                        seed.name, seed.dialect
                    )
                });
            assert_eq!(
                tree.source(),
                seed.text,
                "builtin seed {} is not reproduced by its tree",
                seed.name
            );
        }
    }

    #[test]
    fn every_builtin_invalid_seed_is_refused_by_its_dialect() {
        let invalid = SeedCorpus::builtin_invalid();
        assert!(!invalid.is_empty());
        for seed in invalid.iter() {
            assert!(
                SyntaxTree::parse_with_dialect(&seed.text, seed.dialect).is_err(),
                "builtin_invalid seed {} now parses as {}; it no longer belongs there",
                seed.name,
                seed.dialect
            );
        }
    }

    #[test]
    fn invalid_seeds_are_not_part_of_the_builtin_set() {
        let valid = SeedCorpus::builtin();
        for invalid in SeedCorpus::builtin_invalid().iter() {
            assert!(
                !valid.iter().any(|seed| seed.text == invalid.text),
                "{} appears in both lists",
                invalid.name
            );
        }
    }

    #[test]
    fn with_and_extend_append_in_order() {
        let mut corpus = SeedCorpus::new();
        assert!(corpus.is_empty());
        corpus = corpus.with(Dialect::Scheme, "one", "(one)");
        let other = SeedCorpus::new()
            .with(Dialect::Clojure, String::from("two"), String::from("[two]"))
            .with(Dialect::Scheme, "three", "(three)");
        corpus.extend(other);

        assert_eq!(corpus.len(), 3);
        let names: Vec<&str> = corpus.iter().map(|seed| seed.name.as_str()).collect();
        assert_eq!(names, ["one", "two", "three"]);
        let scheme: Vec<&str> = corpus
            .for_dialect(Dialect::Scheme)
            .into_iter()
            .map(|seed| seed.text.as_str())
            .collect();
        assert_eq!(scheme, ["(one)", "(three)"]);
        assert!(corpus.for_dialect(Dialect::Hy).is_empty());
    }

    #[test]
    fn add_dir_reads_dialect_files_in_name_order_and_skips_the_rest() {
        let dir = scratch_dir("add-dir");
        fs::write(dir.join("b.clj"), "[b]").expect("write");
        fs::write(dir.join("a.lisp"), "(a)").expect("write");
        fs::write(dir.join("c.fnl"), "(c)").expect("write");
        fs::write(dir.join("notes.md"), "not a seed").expect("write");
        fs::write(dir.join("noextension"), "(skipped)").expect("write");
        fs::create_dir(dir.join("nested.lisp")).expect("mkdir");

        let corpus = SeedCorpus::new()
            .with(Dialect::Hy, "existing", "(x)")
            .add_dir(&dir)
            .expect("add_dir");
        fs::remove_dir_all(&dir).expect("cleanup");

        let got: Vec<(Dialect, &str, &str)> = corpus
            .iter()
            .map(|seed| (seed.dialect, seed.name.as_str(), seed.text.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (Dialect::Hy, "existing", "(x)"),
                (Dialect::CommonLisp, "a.lisp", "(a)"),
                (Dialect::Clojure, "b.clj", "[b]"),
                (Dialect::Fennel, "c.fnl", "(c)"),
            ]
        );
    }

    #[test]
    fn add_dir_reports_a_missing_directory() {
        let missing =
            std::env::temp_dir().join(format!("paredit-seeds-missing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&missing);
        assert!(SeedCorpus::new().add_dir(&missing).is_err());
    }

    #[test]
    #[should_panic(expected = "no seed for dialect hy")]
    fn mixing_without_a_seed_for_the_dialect_panics() {
        let corpus = SeedCorpus::new().with(Dialect::Scheme, "only-scheme", "(x)");
        let _ = corpus.mixed_strategy(Dialect::Hy, Just("(g)".to_owned()).boxed(), 1);
    }

    #[test]
    #[should_panic(expected = "seed_weight must be at least 1")]
    fn mixing_with_zero_seed_weight_panics() {
        let corpus = SeedCorpus::new().with(Dialect::Scheme, "s", "(x)");
        let _ = corpus.mixed_strategy(Dialect::Scheme, Just("(g)".to_owned()).boxed(), 0);
    }

    #[test]
    fn a_mix_yields_both_seeds_and_generated_texts() {
        let corpus = SeedCorpus::new()
            .with(Dialect::CommonLisp, "one", "(seed-one)")
            .with(Dialect::CommonLisp, "two", "(seed-two)")
            .with(Dialect::Scheme, "other-dialect", "(never-for-lisp)");
        let strategy = corpus.mixed_strategy(
            Dialect::CommonLisp,
            Just("(generated)".to_owned()).boxed(),
            3,
        );

        let drawn = sample(&strategy, 200);
        let distinct: BTreeSet<&str> = drawn.iter().map(String::as_str).collect();
        assert_eq!(
            distinct,
            BTreeSet::from(["(seed-one)", "(seed-two)", "(generated)"]),
            "another dialect's seed must not leak in"
        );

        let generated = drawn.iter().filter(|text| *text == "(generated)").count();
        let seeds = drawn.len() - generated;
        assert!(
            seeds > generated,
            "weight 3 against 1 should favour seeds: {seeds} seeds, {generated} generated"
        );
    }

    #[test]
    fn a_mix_is_reproducible_for_a_fixed_rng_seed() {
        let corpus = SeedCorpus::builtin();
        let strategy =
            corpus.mixed_strategy(Dialect::Clojure, Just("(generated)".to_owned()).boxed(), 1);
        assert_eq!(sample(&strategy, 50), sample(&strategy, 50));
    }
}
