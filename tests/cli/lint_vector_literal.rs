//! A Common Lisp vector literal is data to every lint rule, not a call.
//!
//! `#(car (reverse x))` is a vector whose first element is the symbol `car`.
//! Each top-level form of the golden fixtures is turned into a vector here, so
//! nothing in the file is code any more, and the whole catalogue must say so.
//! A rule that still fires has read data as a call.
//!
//! The rules in [`NOT_DISPATCHED_AS_CALLS`] are the ones that do not go
//! through the head dispatch the fix lives in: they are handed every node, or
//! the whole document, and decide for themselves. They are a list of known
//! gaps, and a rule that learns to leave vectors alone should leave it.

use super::*;
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{Delimiter, ExpressionKind, SyntaxTree};

const NOT_DISPATCHED_AS_CALLS: [&str; 9] = [
    "commented-out-code",
    "declarative-style-score",
    "defpackage-without-in-package",
    "duplicate-lambda-list-keyword",
    "duplicate-parameters",
    "lambda-list-keyword-order",
    "leftover-print-debug",
    "nested-cxr",
    "redundant-quote",
];

fn findings(source: &str, label: &str) -> Vec<String> {
    let dir = fresh_temp_dir(label);
    let file = dir.join("a.lisp");
    fs::write(&file, source).expect("write a.lisp");
    let output = paredit()
        .args([
            "inspect",
            "lint",
            "--dialect",
            "common-lisp",
            "--output",
            "json",
        ])
        .arg(&file)
        .output()
        .expect("run paredit");
    assert!(
        output.status.code().is_some_and(|code| code <= 3),
        "{output:?}"
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json report");
    report["findings"]
        .as_array()
        .expect("findings array")
        .iter()
        .map(|finding| finding["rule"].as_str().expect("rule name").to_owned())
        .collect()
}

/// `source` with a `#` in front of every top-level `(...)` form.
fn every_top_level_form_a_vector(source: &str) -> (String, usize) {
    let tree = SyntaxTree::parse_with_dialect(source, Dialect::CommonLisp).expect("parse");
    let starts: Vec<usize> = tree
        .root_view()
        .children
        .iter()
        .filter(|form| {
            form.kind == ExpressionKind::List
                && form.delimiter == Some(Delimiter::Paren)
                && form.reader_prefixes.is_empty()
        })
        .map(|form| form.span.start().get())
        .collect();
    let mut wrapped = source.to_owned();
    for start in starts.iter().rev() {
        wrapped.insert(*start, '#');
    }
    (wrapped, starts.len())
}

#[test]
fn a_vector_that_looks_like_a_call_is_not_reported() {
    for source in [
        "#(car (reverse x))\n",
        "#((car (reverse x)))\n",
        "#(1 (car (reverse x)))\n",
        "'#(car (reverse x))\n",
    ] {
        assert_eq!(
            findings(source, "vector-not-a-call"),
            Vec::<String>::new(),
            "{source}"
        );
    }
    assert_eq!(
        findings("(car (reverse x))\n", "call-is-a-call"),
        ["car-reverse"],
        "the control: the same call outside a vector is still reported"
    );
}

#[test]
fn a_comma_under_a_backquote_still_reaches_code_inside_a_vector() {
    assert_eq!(
        findings("`#(a ,(car (reverse x)))\n", "unquote-in-vector"),
        ["car-reverse"]
    );
    assert_eq!(
        findings("#(`(a ,(car (reverse x))))\n", "backquote-in-vector"),
        Vec::<String>::new()
    );
}

#[test]
fn no_rule_reads_a_golden_fixture_vectorised_as_code() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lint_golden");
    for name in ["broad.lisp", "nested.lisp"] {
        let source = fs::read_to_string(fixtures.join(name)).expect("read fixture");
        let (wrapped, forms) = every_top_level_form_a_vector(&source);
        assert!(forms >= 9, "{name}: only {forms} forms wrapped");
        assert!(
            !findings(&source, "fixture-as-written").is_empty(),
            "{name}: the unwrapped fixture must report something, or this proves nothing"
        );
        let unexpected: Vec<String> = findings(&wrapped, "fixture-vectorised")
            .into_iter()
            .filter(|rule| !NOT_DISPATCHED_AS_CALLS.contains(&rule.as_str()))
            .collect();
        assert_eq!(unexpected, Vec::<String>::new(), "{name}");
    }
}
