//! Hit counters for the "what did the generator actually exercise" report.
//!
//! A property test that passes says nothing about which constructs it
//! reached. A [`Coverage`] counts them by `(category, key)`, so a pull request
//! can quote a table and a test can assert that nothing on an expected list
//! was missed ([`Coverage::missing`]).
//!
//! The counters live behind a mutex so one `static COVERAGE: Coverage` can be
//! shared by every test in a binary, which nextest and `cargo test` run on
//! several threads.
//!
//! Keys recorded from a syntax tree are the `Debug` names of the
//! `paredit_core_syntax` variants (`List`, `Quote`, `Paren`, ...), so a rename
//! there shows up as a missing key rather than as a silently different one.
//! [`NODE_KINDS`] and [`DELIMITERS`] list every key of those two categories;
//! the reader-prefix list depends on the dialect, so the caller supplies it.
//!
//! Set [`ENV_PRINT`] and run with `--no-capture` to print a report.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use paredit_core_lint_engine::model::LintOutcome;
use paredit_core_syntax::sexpr::SyntaxTree;

/// Category for the kinds of syntax-tree node ([`NODE_KINDS`]).
pub const CATEGORY_NODE_KIND: &str = "node-kind";
/// Category for reader prefixes (`Quote`, `Quasiquote`, `Metadata`, ...).
pub const CATEGORY_READER_PREFIX: &str = "reader-prefix";
/// Category for list delimiters ([`DELIMITERS`]).
pub const CATEGORY_DELIMITER: &str = "delimiter";
/// Category for lint rule ids.
pub const CATEGORY_RULE: &str = "rule";

/// Every node kind [`Coverage::record_syntax_tree`] records. The virtual root
/// is not one of them: every tree has exactly one, so counting it says nothing.
pub const NODE_KINDS: [&str; 2] = ["List", "Atom"];
/// Every delimiter kind [`Coverage::record_syntax_tree`] records.
pub const DELIMITERS: [&str; 3] = ["Paren", "Bracket", "Brace"];

/// Environment variable that makes [`Coverage::print_if_requested`] print.
pub const ENV_PRINT: &str = "PAREDIT_PROPTEST_COVERAGE";

type Counts = BTreeMap<(String, String), u64>;

/// Thread-safe hit counters keyed by `(category, key)`.
#[derive(Debug, Default)]
pub struct Coverage {
    counts: Mutex<Counts>,
}

impl Coverage {
    /// An empty counter set. `const`, so it can initialise a `static`.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            counts: Mutex::new(BTreeMap::new()),
        }
    }

    // A panicking property run poisons the mutex while it holds only a plain
    // map of integers, which a panic cannot leave half-updated, so the data is
    // still sound and the report is still wanted.
    fn lock(&self) -> MutexGuard<'_, Counts> {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts one hit of `key` in `category`.
    pub fn record(&self, category: &str, key: &str) {
        bump(&mut self.lock(), (category.to_owned(), key.to_owned()), 1);
    }

    /// Counts every node kind, reader prefix and delimiter in `tree`.
    ///
    /// Each node adds one hit to [`CATEGORY_NODE_KIND`]; each reader prefix on
    /// a node adds one to [`CATEGORY_READER_PREFIX`]; each list adds one to
    /// [`CATEGORY_DELIMITER`]. The tree is tallied locally first, so the lock
    /// is taken once per tree.
    pub fn record_syntax_tree(&self, tree: &SyntaxTree) {
        use paredit_core_syntax::sexpr::ExpressionKind;

        let root = tree.root_view();
        let mut tally: Counts = BTreeMap::new();
        let mut pending = vec![&root];
        while let Some(view) = pending.pop() {
            if view.kind != ExpressionKind::Root {
                bump(
                    &mut tally,
                    (CATEGORY_NODE_KIND.to_owned(), format!("{:?}", view.kind)),
                    1,
                );
            }
            for prefix in &view.reader_prefixes {
                bump(
                    &mut tally,
                    (CATEGORY_READER_PREFIX.to_owned(), format!("{prefix:?}")),
                    1,
                );
            }
            if let Some(delimiter) = view.delimiter {
                bump(
                    &mut tally,
                    (CATEGORY_DELIMITER.to_owned(), format!("{delimiter:?}")),
                    1,
                );
            }
            pending.extend(view.children.iter());
        }

        let mut counts = self.lock();
        for (key, hits) in tally {
            bump(&mut counts, key, hits);
        }
    }

    /// Counts one hit of the lint rule `rule_id`, in [`CATEGORY_RULE`].
    pub fn record_rule_hit(&self, rule_id: &str) {
        self.record(CATEGORY_RULE, rule_id);
    }

    /// Counts one [`CATEGORY_RULE`] hit per outcome, keyed by the finding's
    /// rule id.
    ///
    /// `LintOutcome` exposes its finding only through the consuming
    /// `into_parts`, so this clones each outcome to read the rule id. That is
    /// cheap next to the lint pass that produced the outcomes.
    pub fn record_lint_outcomes(&self, outcomes: &[LintOutcome]) {
        for outcome in outcomes {
            let (finding, _fix) = outcome.clone().into_parts();
            self.record_rule_hit(finding.rule);
        }
    }

    /// The number of hits recorded for `key` in `category`; zero if none.
    #[must_use]
    pub fn count(&self, category: &str, key: &str) -> u64 {
        self.lock()
            .get(&(category.to_owned(), key.to_owned()))
            .copied()
            .unwrap_or(0)
    }

    /// A copy of every counter, ordered by category and then key.
    #[must_use]
    pub fn snapshot(&self) -> CoverageReport {
        let entries = self
            .lock()
            .iter()
            .map(|((category, key), count)| CoverageEntry {
                category: category.clone(),
                key: key.clone(),
                count: *count,
            })
            .collect();
        CoverageReport { entries }
    }

    /// The entries of `expected` that have no hit in `category`, in the order
    /// given. This is the "the generator never produced X" report.
    #[must_use]
    pub fn missing(&self, category: &str, expected: &[&str]) -> Vec<String> {
        let counts = self.lock();
        expected
            .iter()
            .copied()
            .filter(|key| !counts.contains_key(&(category.to_owned(), (*key).to_owned())))
            .map(str::to_owned)
            .collect()
    }

    /// Prints `label` and the Markdown report to stdout when [`ENV_PRINT`] is
    /// set to a non-empty value other than `0`.
    ///
    /// Uses `println!`, so run the test with `--no-capture` to see it.
    pub fn print_if_requested(&self, label: &str) {
        if print_requested(std::env::var(ENV_PRINT).ok().as_deref()) {
            println!("### {label}\n\n{}", self.snapshot());
        }
    }
}

fn bump(counts: &mut Counts, key: (String, String), hits: u64) {
    let slot = counts.entry(key).or_insert(0);
    *slot = slot.saturating_add(hits);
}

/// Whether an [`ENV_PRINT`] value asks for output. Split out so the rule can
/// be tested without mutating the process environment.
fn print_requested(value: Option<&str>) -> bool {
    value.is_some_and(|value| !matches!(value.trim(), "" | "0"))
}

/// One counter in a [`CoverageReport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverageEntry {
    pub category: String,
    pub key: String,
    pub count: u64,
}

/// An ordered copy of a [`Coverage`]'s counters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverageReport {
    entries: Vec<CoverageEntry>,
}

impl CoverageReport {
    /// The counters, sorted by category and then key.
    #[must_use]
    pub fn entries(&self) -> &[CoverageEntry] {
        &self.entries
    }

    /// A Markdown table of `category | key | count`, in the same order as
    /// [`Self::entries`]. The same counters always give the same text.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut table = String::from("| category | key | count |\n| --- | --- | ---: |\n");
        for entry in &self.entries {
            table.push_str(&format!(
                "| {} | {} | {} |\n",
                escape_cell(&entry.category),
                escape_cell(&entry.key),
                entry.count
            ));
        }
        table
    }
}

impl fmt::Display for CoverageReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_markdown())
    }
}

/// Keeps a key that contains `|` or a line break from splitting its table row.
fn escape_cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::thread;

    use paredit_core_lint_engine::model::LintFinding;
    use paredit_core_syntax::sexpr::{ByteOffset, ByteSpan};

    use super::*;

    #[test]
    fn counts_hits_per_category_and_key() {
        let coverage = Coverage::new();
        coverage.record("a", "x");
        coverage.record("a", "x");
        coverage.record("a", "y");
        coverage.record("b", "x");
        assert_eq!(coverage.count("a", "x"), 2);
        assert_eq!(coverage.count("a", "y"), 1);
        assert_eq!(coverage.count("b", "x"), 1);
        assert_eq!(coverage.count("a", "never"), 0);
        assert_eq!(coverage.count("never", "x"), 0);
    }

    #[test]
    fn new_is_usable_in_a_static() {
        static SHARED: Coverage = Coverage::new();
        SHARED.record("static", "k");
        assert!(SHARED.count("static", "k") >= 1);
    }

    #[test]
    fn two_threads_lose_no_hits() {
        let coverage = Coverage::new();
        thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    for _ in 0..500 {
                        coverage.record("threads", "k");
                    }
                });
            }
        });
        assert_eq!(coverage.count("threads", "k"), 1000);
    }

    #[test]
    fn a_poisoned_lock_still_reports() {
        let coverage = Coverage::new();
        coverage.record("c", "k");
        let outcome = thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _guard = coverage.lock();
                    panic!("poison the mutex on purpose");
                })
                .join()
        });
        assert!(outcome.is_err(), "the helper thread must have panicked");
        coverage.record("c", "k");
        assert_eq!(coverage.count("c", "k"), 2);
    }

    #[test]
    fn markdown_is_sorted_and_deterministic() {
        let forward = Coverage::new();
        forward.record("zeta", "b");
        forward.record("alpha", "z");
        forward.record("alpha", "a");
        forward.record("alpha", "a");

        let backward = Coverage::new();
        backward.record("alpha", "a");
        backward.record("alpha", "a");
        backward.record("alpha", "z");
        backward.record("zeta", "b");

        let expected = "| category | key | count |\n\
                        | --- | --- | ---: |\n\
                        | alpha | a | 2 |\n\
                        | alpha | z | 1 |\n\
                        | zeta | b | 1 |\n";
        assert_eq!(forward.snapshot().to_markdown(), expected);
        assert_eq!(backward.snapshot(), forward.snapshot());
        assert_eq!(forward.snapshot().to_string(), expected);
    }

    #[test]
    fn an_empty_report_is_just_the_header() {
        let report = Coverage::new().snapshot();
        assert!(report.entries().is_empty());
        assert_eq!(
            report.to_markdown(),
            "| category | key | count |\n| --- | --- | ---: |\n"
        );
    }

    #[test]
    fn a_pipe_in_a_key_does_not_split_the_row() {
        let coverage = Coverage::new();
        coverage.record("c", "a|b\nc");
        assert_eq!(
            coverage.snapshot().to_markdown().lines().last(),
            Some("| c | a\\|b c | 1 |")
        );
    }

    #[test]
    fn missing_lists_only_expected_keys_with_no_hits_in_order() {
        let coverage = Coverage::new();
        coverage.record("kind", "List");
        coverage.record("other", "Atom");
        assert_eq!(
            coverage.missing("kind", &["Atom", "List", "Root"]),
            vec!["Atom".to_owned(), "Root".to_owned()]
        );
        assert!(coverage.missing("kind", &["List"]).is_empty());
        assert!(coverage.missing("kind", &[]).is_empty());
    }

    #[test]
    fn a_syntax_tree_is_counted_by_node_kind_prefix_and_delimiter() {
        let tree = SyntaxTree::parse("(a [b] {c} 'd)").expect("parses");
        let coverage = Coverage::new();
        coverage.record_syntax_tree(&tree);

        // Three lists, four atoms; the virtual root is not counted.
        assert_eq!(coverage.count(CATEGORY_NODE_KIND, "List"), 3);
        assert_eq!(coverage.count(CATEGORY_NODE_KIND, "Atom"), 4);
        assert_eq!(coverage.count(CATEGORY_NODE_KIND, "Root"), 0);
        assert_eq!(coverage.count(CATEGORY_DELIMITER, "Paren"), 1);
        assert_eq!(coverage.count(CATEGORY_DELIMITER, "Bracket"), 1);
        assert_eq!(coverage.count(CATEGORY_DELIMITER, "Brace"), 1);
        assert_eq!(coverage.count(CATEGORY_READER_PREFIX, "Quote"), 1);
        assert!(coverage.missing(CATEGORY_NODE_KIND, &NODE_KINDS).is_empty());
        assert!(coverage.missing(CATEGORY_DELIMITER, &DELIMITERS).is_empty());

        coverage.record_syntax_tree(&tree);
        assert_eq!(coverage.count(CATEGORY_NODE_KIND, "Atom"), 8);
    }

    #[test]
    fn lint_outcomes_are_counted_per_rule() {
        let outcome = |rule: &'static str| {
            LintOutcome::new(
                LintFinding {
                    rule,
                    path: PathBuf::from("app.lisp"),
                    span: ByteSpan::new(ByteOffset::new(0), ByteOffset::new(1)),
                    message: String::new(),
                },
                None,
            )
        };
        let coverage = Coverage::new();
        coverage.record_lint_outcomes(&[outcome("r1"), outcome("r2"), outcome("r1")]);
        coverage.record_rule_hit("r3");
        assert_eq!(coverage.count(CATEGORY_RULE, "r1"), 2);
        assert_eq!(coverage.count(CATEGORY_RULE, "r2"), 1);
        assert_eq!(coverage.count(CATEGORY_RULE, "r3"), 1);
    }

    #[test]
    fn only_a_non_empty_non_zero_value_requests_output() {
        assert!(!print_requested(None));
        assert!(!print_requested(Some("")));
        assert!(!print_requested(Some("0")));
        assert!(!print_requested(Some("  ")));
        assert!(print_requested(Some("1")));
        assert!(print_requested(Some("yes")));
    }
}
