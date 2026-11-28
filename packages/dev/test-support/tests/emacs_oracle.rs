//! Integration tests for the Emacs `indent-region` oracle.
//!
//! The first two tests run in every environment. The rest use a real Emacs and
//! run only when `PAREDIT_EMACS_ORACLE` asks for it; once it does, they must
//! assert, so an unavailable Emacs is a failure, not a skip.

use std::ffi::OsStr;

use paredit_core_syntax::dialect::Dialect;
use paredit_dev_test_support::emacs_oracle::{
    ENV_REQUESTED, OracleError, indent_region_if_requested, indent_region_with, mode_for,
    oracle_requested,
};

/// Runs the oracle for a test that was asked for it. Panics on every failure:
/// a requested oracle that cannot run must not look like a pass.
fn requested_output(input: &str, dialect: Dialect) -> String {
    indent_region_if_requested(input, dialect)
        .unwrap_or_else(|error| panic!("{dialect:?}: oracle failed: {error}"))
        .unwrap_or_else(|| panic!("{dialect:?}: oracle was requested but returned no output"))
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

#[test]
fn oracle_not_requested_returns_none() {
    let result = indent_region_if_requested("(a)\n", Dialect::EmacsLisp);
    if oracle_requested() {
        // Someone enabled the oracle for this run: it must have run, so the
        // outcome is a value or an error, never "not requested".
        assert!(
            !matches!(result, Ok(None)),
            "{ENV_REQUESTED} is set but the oracle reported it was not requested"
        );
    } else {
        assert!(matches!(result, Ok(None)), "{result:?}");
    }
}

// Expected strings were derived by running GNU Emacs 31.1.90 with
// `emacs --batch -Q`; they use only long-standing rules (`defun`, `let`, `if`,
// extended `loop`) so they are stable across Emacs versions.
#[test]
fn common_lisp_and_emacs_lisp_expected_output() {
    if !oracle_requested() {
        eprintln!("skipped: set {ENV_REQUESTED}=1 to run the Emacs oracle");
        return;
    }

    // Common Lisp (`common-lisp-indent-function`): both branches of `if` align,
    // and `do` lines up under `for` in an extended `loop`.
    let common_lisp = requested_output(
        "(defun f (x)\n(if x\n1\n2)\n(loop for i below 3\ndo (print i)))",
        Dialect::CommonLisp,
    );
    assert_eq!(
        common_lisp,
        "(defun f (x)\n  (if x\n      1\n      2)\n  (loop for i below 3\n        do (print i)))"
    );

    // Emacs Lisp: the else branch of `if` is a body form indented by two.
    let emacs_lisp = requested_output(
        "(defun f (x)\n(if x\n1\n2)\n(let ((a 1))\na))",
        Dialect::EmacsLisp,
    );
    assert_eq!(
        emacs_lisp,
        "(defun f (x)\n  (if x\n      1\n    2)\n  (let ((a 1))\n    a))"
    );
}

#[test]
fn trailing_newlines_and_tabs_are_handled_exactly() {
    if !oracle_requested() {
        eprintln!("skipped: set {ENV_REQUESTED}=1 to run the Emacs oracle");
        return;
    }

    // No newline is added or removed, and tabs in the input become spaces.
    assert_eq!(requested_output("(a\nb)", Dialect::EmacsLisp), "(a\n b)");
    assert_eq!(
        requested_output("(a\nb)\n\n", Dialect::EmacsLisp),
        "(a\n b)\n\n"
    );
    assert_eq!(requested_output("(a\n\tb)", Dialect::EmacsLisp), "(a\n b)");
}

#[test]
fn every_dialect_mode_reports_missing_or_works() {
    if !oracle_requested() {
        eprintln!("skipped: set {ENV_REQUESTED}=1 to run the Emacs oracle");
        return;
    }

    let sample = "(define (f x)\n(foo\n(bar 1)\n2))\n";
    for dialect in Dialect::ALL {
        if mode_for(dialect).is_none() {
            continue;
        }
        let result = indent_region_if_requested(sample, dialect);
        match result {
            Ok(Some(output)) => eprintln!("{dialect:?}: ok ({} bytes)", output.len()),
            Ok(None) => panic!("{dialect:?}: oracle was requested but returned no output"),
            Err(OracleError::ModeUnavailable { mode, detail, .. }) => {
                // Emacs's own modes are always present, so they may not be missing.
                assert!(
                    !matches!(dialect, Dialect::CommonLisp | Dialect::EmacsLisp),
                    "{dialect:?}: built-in mode {mode} unavailable: {detail}"
                );
                eprintln!("{dialect:?}: mode {mode} unavailable: {detail}");
            }
            Err(error) => panic!("{dialect:?}: unexpected oracle error: {error}"),
        }
    }
}
