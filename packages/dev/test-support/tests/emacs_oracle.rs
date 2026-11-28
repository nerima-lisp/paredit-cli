//! Integration tests for the Emacs `indent-region` oracle.
//!
//! The first two tests need no Emacs and run in every environment. The rest
//! use a real Emacs: they are `#[ignore]`d, so a normal run lists them as
//! ignored instead of reporting a pass that verified nothing. Run them with
//!
//! ```text
//! PAREDIT_EMACS_ORACLE=1 cargo nextest run -p paredit-dev-test-support --run-ignored only
//! ```
//!
//! Each starts with `assert!(oracle_requested(), ..)`, so un-ignoring them
//! without `PAREDIT_EMACS_ORACLE` fails with that instruction. Past that, a
//! missing Emacs or major mode is a failure, never a skip.

use std::ffi::OsStr;

use paredit_core_syntax::dialect::Dialect;
use paredit_dev_test_support::emacs_oracle::{
    ENV_EMACS, OracleError, indent_region, indent_region_with, mode_for, oracle_requested,
};

/// Dialects for which no Emacs major mode is known to exist in nixpkgs, so the
/// oracle may report `ModeUnavailable` for them. Every other dialect with a
/// mode in the table must work.
const DIALECTS_WITHOUT_MODE: [Dialect; 1] = [Dialect::Carp];

/// Message of the assertion every Emacs-using test starts with.
const REQUEST_HINT: &str = "set PAREDIT_EMACS_ORACLE=1 to run the Emacs oracle tests: \
    PAREDIT_EMACS_ORACLE=1 cargo nextest run -p paredit-dev-test-support --run-ignored only";

/// Runs the oracle and panics on every failure.
fn expect_indent(input: &str, dialect: Dialect) -> String {
    indent_region(input, dialect)
        .unwrap_or_else(|error| panic!("{dialect:?}: oracle failed: {error}"))
}

/// The lines of `text` without their leading whitespace.
fn unindented(text: &str) -> Vec<&str> {
    text.lines().map(str::trim_start).collect()
}

#[test]
fn missing_emacs_fails() {
    let result = indent_region_with(
        OsStr::new("definitely-not-an-emacs-binary"),
        "(a)\n",
        Dialect::EmacsLisp,
    );
    match result {
        Err(OracleError::EmacsNotFound { executable, .. }) => {
            assert_eq!(
                executable.to_string_lossy(),
                "definitely-not-an-emacs-binary"
            );
        }
        other => panic!("expected EmacsNotFound, got {other:?}"),
    }
}

#[test]
fn unknown_dialect_is_unsupported() {
    let result = indent_region_with(
        OsStr::new("definitely-not-an-emacs-binary"),
        "(a)\n",
        Dialect::Unknown,
    );
    assert!(
        matches!(
            result,
            Err(OracleError::UnsupportedDialect(Dialect::Unknown))
        ),
        "{result:?}"
    );
}

// Expected strings were derived by running GNU Emacs 31.1.90 with
// `emacs --batch -Q`; they use only long-standing rules (`defun`, `let`, `if`,
// extended `loop`) so they are stable across Emacs versions.
#[test]
#[ignore = "needs Emacs: PAREDIT_EMACS_ORACLE=1 cargo nextest run -p paredit-dev-test-support --run-ignored only"]
fn common_lisp_and_emacs_lisp_expected_output() {
    assert!(oracle_requested(), "{REQUEST_HINT}");

    // Common Lisp (`common-lisp-indent-function`): both branches of `if` align,
    // and `do` lines up under `for` in an extended `loop`.
    let common_lisp = expect_indent(
        "(defun f (x)\n(if x\n1\n2)\n(loop for i below 3\ndo (print i)))",
        Dialect::CommonLisp,
    );
    assert_eq!(
        common_lisp,
        "(defun f (x)\n  (if x\n      1\n      2)\n  (loop for i below 3\n        do (print i)))"
    );

    // Emacs Lisp: the else branch of `if` is a body form indented by two.
    let emacs_lisp = expect_indent(
        "(defun f (x)\n(if x\n1\n2)\n(let ((a 1))\na))",
        Dialect::EmacsLisp,
    );
    assert_eq!(
        emacs_lisp,
        "(defun f (x)\n  (if x\n      1\n    2)\n  (let ((a 1))\n    a))"
    );
}

#[test]
#[ignore = "needs Emacs: PAREDIT_EMACS_ORACLE=1 cargo nextest run -p paredit-dev-test-support --run-ignored only"]
fn trailing_newlines_and_tabs_are_handled_exactly() {
    assert!(oracle_requested(), "{REQUEST_HINT}");

    // No newline is added or removed, and tabs in the input become spaces.
    assert_eq!(expect_indent("(a\nb)", Dialect::EmacsLisp), "(a\n b)");
    assert_eq!(
        expect_indent("(a\nb)\n\n", Dialect::EmacsLisp),
        "(a\n b)\n\n"
    );
    assert_eq!(expect_indent("(a\n\tb)", Dialect::EmacsLisp), "(a\n b)");
}

// Every dialect with a mode in the table must work. Only the dialects listed in
// `DIALECTS_WITHOUT_MODE` may report a missing mode; for any other dialect a
// missing mode means the Emacs under test lacks a package, which is a failure
// to fix by pointing `PAREDIT_EMACS` at an Emacs that has it.
#[test]
#[ignore = "needs Emacs: PAREDIT_EMACS_ORACLE=1 cargo nextest run -p paredit-dev-test-support --run-ignored only"]
fn every_dialect_mode_works() {
    assert!(oracle_requested(), "{REQUEST_HINT}");

    let sample = "(define (f x)\n(foo\n(bar 1)\n2))\n";
    let mut failures = Vec::new();
    for dialect in Dialect::ALL {
        let Some(spec) = mode_for(dialect) else {
            continue;
        };
        match indent_region(sample, dialect) {
            Ok(output) => {
                // Indentation changes leading whitespace and nothing else.
                if unindented(&output) == unindented(sample) && output.ends_with('\n') {
                    eprintln!("{dialect:?}: ok");
                } else {
                    failures.push(format!(
                        "{dialect:?}: output changed more than indentation: {output:?}"
                    ));
                }
            }
            Err(OracleError::ModeUnavailable { mode, detail, .. })
                if DIALECTS_WITHOUT_MODE.contains(&dialect) =>
            {
                eprintln!("{dialect:?}: mode {mode} unavailable, allowed: {detail}");
            }
            Err(OracleError::ModeUnavailable { mode, detail, .. }) => failures.push(format!(
                "{dialect:?}: Emacs major mode `{mode}` (library `{}`) is unavailable: {detail}. \
                 Set {ENV_EMACS} to an Emacs that provides it.",
                spec.library
            )),
            Err(error) => failures.push(format!("{dialect:?}: unexpected oracle error: {error}")),
        }
    }
    assert!(
        failures.is_empty(),
        "dialects without a working oracle:\n{}",
        failures.join("\n")
    );
}
