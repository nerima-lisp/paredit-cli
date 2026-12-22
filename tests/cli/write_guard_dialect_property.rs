//! The write guard must reparse rewritten content in the dialect it was read
//! in, not in `Dialect::Unknown`.
//!
//! `validate_write_inputs` re-parses every file a writer is about to persist
//! and refuses the batch if any member does not reparse. That guard used to
//! reparse with `Dialect::Unknown`, so a dialect-specific construct that the
//! reader accepted on the way in (Common Lisp `,.`, Scheme `#;`, Clojure `#_`,
//! Janet backtick strings) made the *output* look unbalanced and the write was
//! refused. This property drives every guard-bearing write entry point with a
//! document that is valid in one dialect and asserts it is not refused.
//!
//! The generated expression supplies the dialect-specific syntax; the two
//! `defun` forms are plain S-expressions in every dialect, and `helper` is a
//! plain symbol, so a symbol-mode rename is dialect-agnostic.
//!
//! The refactor paths write into a `.txt` file (an extension that resolves to
//! no dialect) and force the dialect on `refactor preview`, so `refactor apply`
//! and `refactor undo` — which take no `--dialect` — can only read the dialect
//! back from the manifest and the journal. That is what lets the property catch
//! an undo that re-resolves the dialect from the extension instead of using the
//! journal's recorded value.

use super::*;

use std::path::Path;

use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::SyntaxTree;
use paredit_dev_test_support::generate::{DIALECTS, expression_strategy};
use proptest::test_runner::{RngAlgorithm, TestRng, TestRunner};

/// Cases per dialect when `PROPTEST_CASES` does not ask for more.
const BASELINE_CASES: u32 = 24;

fn config() -> ProptestConfig {
    let mut config = cli_proptest_config(BASELINE_CASES);
    config.rng_algorithm = RngAlgorithm::ChaCha;
    config
}

/// A fixed seed so a failure reproduces and a green run stays green.
fn seed() -> [u8; 32] {
    let requested = std::env::var("PAREDIT_GENERATE_SEED")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(0x6E4E_5EED_0000_0002);
    let mut seed = [0_u8; 32];
    for (index, chunk) in seed.chunks_mut(8).enumerate() {
        chunk.copy_from_slice(&requested.wrapping_add(index as u64).to_le_bytes());
    }
    seed
}

fn runner() -> TestRunner {
    TestRunner::new_with_rng(config(), TestRng::from_seed(RngAlgorithm::ChaCha, &seed()))
}

/// Runs one `paredit` invocation, asserting it succeeds and does not emit the
/// write guard's refusal.
fn check(step: &str, mut cmd: Command) {
    let output = cmd
        .output()
        .unwrap_or_else(|error| panic!("spawn {step}: {error}"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{step} exited with {:?}\nstdout: {stdout}\nstderr: {stderr}",
        output.status.code(),
    );
    assert!(
        !stderr.contains("does not reparse"),
        "{step} emitted a rewrite-does-not-reparse refusal:\n{stderr}"
    );
}

/// `edit wrap --path 1 --write`: `emit_document` → `write_file_with_rollback`.
///
/// `--path 1` wraps the `defun helper` form, so the file always changes and the
/// guard is always reached. `--name helper` would be dialect-agnostic too, but
/// it needs the dialect to recognise `helper` as a definition name, which
/// Scheme and the other non-CL readers here do not.
fn drive_edit(file: &Path) {
    let before = fs::read_to_string(file).expect("read source");
    let mut cmd = paredit();
    cmd.args(["edit", "wrap", "--file"])
        .arg(file)
        .arg("--path")
        .arg("1")
        .arg("--write");
    check("edit wrap", cmd);
    assert_ne!(
        fs::read_to_string(file).expect("read wrapped file"),
        before,
        "edit wrap did not write {}",
        file.display()
    );
}

/// Writes a symbol-rename preview manifest into `dir`, forcing `dialect`, and
/// returns its path.
fn preview_into(dir: &Path, file: &Path, dialect: Dialect) -> PathBuf {
    let manifest = dir.join("manifest.json");
    let mut cmd = paredit();
    cmd.args([
        "refactor",
        "preview",
        "--mode",
        "symbol",
        "--from",
        "helper",
        "--to",
        "helper2",
        "--dialect",
        dialect.label(),
        "--manifest-out",
    ])
    .arg(&manifest)
    .arg(file);
    check("refactor preview", cmd);
    manifest
}

/// `refactor apply --manifest m.json --write`.
fn drive_apply(dir: &Path, file: &Path, dialect: Dialect) {
    let before = fs::read_to_string(file).expect("read source");
    let manifest = preview_into(dir, file, dialect);
    let mut cmd = paredit();
    cmd.args(["refactor", "apply", "--manifest"])
        .arg(&manifest)
        .arg("--write");
    check("refactor apply", cmd);
    assert_ne!(
        fs::read_to_string(file).expect("read rewritten file"),
        before,
        "apply did not write {}",
        file.display()
    );
}

/// `refactor step --manifest m.json --accept 1 --write`.
fn drive_step(dir: &Path, file: &Path, dialect: Dialect) {
    let before = fs::read_to_string(file).expect("read source");
    let manifest = preview_into(dir, file, dialect);
    let mut cmd = paredit();
    cmd.args(["refactor", "step", "--manifest"])
        .arg(&manifest)
        .arg("--accept")
        .arg("1")
        .arg("--write");
    check("refactor step", cmd);
    assert_ne!(
        fs::read_to_string(file).expect("read stepped file"),
        before,
        "step did not write {}",
        file.display()
    );
}

/// `refactor apply --undo-out journal.json` then `refactor undo --write`.
fn drive_undo(dir: &Path, file: &Path, dialect: Dialect) {
    let before = fs::read_to_string(file).expect("read source");
    let manifest = preview_into(dir, file, dialect);
    let journal = dir.join("journal.json");
    let mut cmd = paredit();
    cmd.args(["refactor", "apply", "--manifest"])
        .arg(&manifest)
        .arg("--write")
        .arg("--undo-out")
        .arg(&journal);
    check("refactor apply --undo-out", cmd);
    assert!(
        journal.exists(),
        "apply --undo-out did not write {}",
        journal.display()
    );

    let mut cmd = paredit();
    cmd.args(["refactor", "undo", "--journal"])
        .arg(&journal)
        .arg("--write");
    check("refactor undo", cmd);
    assert_eq!(
        fs::read_to_string(file).expect("read restored file"),
        before,
        "undo did not restore {}",
        file.display()
    );
}

/// The canonical file extension for a dialect, so auto-detection resolves it.
const fn extension_for(dialect: Dialect) -> &'static str {
    match dialect {
        Dialect::CommonLisp => "lisp",
        Dialect::EmacsLisp => "el",
        Dialect::Lfe => "lfe",
        Dialect::Scheme => "scm",
        Dialect::Racket => "rkt",
        Dialect::Clojure => "clj",
        Dialect::Hy => "hy",
        Dialect::Carp => "carp",
        Dialect::Janet => "janet",
        Dialect::Fennel => "fnl",
        Dialect::Unknown => "lisp",
    }
}

fn assert_writes_accepted(dialect: Dialect) {
    let strategy = expression_strategy(dialect);
    let mut runner = runner();
    let result = runner.run(&strategy, |expression| {
        // Fail loudly on a generator regression rather than silently weakening
        // the property by exercising a document that is not what we think.
        assert!(
            SyntaxTree::parse_with_dialect(&expression, dialect).is_ok(),
            "{dialect:?} generated an expression it cannot parse: {expression:?}"
        );

        let source =
            format!("{expression}\n(defun helper (x) (* x 2))\n(defun main (y) (helper y))\n");

        // The edit path resolves the dialect from the file extension.
        let dir = fresh_temp_dir(&format!("write-guard-{}-edit", dialect.label()));
        let file = dir.join(format!("core.{}", extension_for(dialect)));
        fs::write(&file, &source).expect("write edit source");
        drive_edit(&file);

        // The refactor paths write into a `.txt` file and force the dialect on
        // `preview`, so apply/undo must read it back from the manifest/journal.
        let file_name = "core.txt";
        let dir = fresh_temp_dir(&format!("write-guard-{}-apply", dialect.label()));
        let file = dir.join(file_name);
        fs::write(&file, &source).expect("write apply source");
        drive_apply(&dir, &file, dialect);

        let dir = fresh_temp_dir(&format!("write-guard-{}-step", dialect.label()));
        let file = dir.join(file_name);
        fs::write(&file, &source).expect("write step source");
        drive_step(&dir, &file, dialect);

        let dir = fresh_temp_dir(&format!("write-guard-{}-undo", dialect.label()));
        let file = dir.join(file_name);
        fs::write(&file, &source).expect("write undo source");
        drive_undo(&dir, &file, dialect);

        Ok(())
    });
    if let Err(failure) = result {
        panic!("{failure}");
    }
}

/// One test per dialect, so the test runner can run them side by side. The
/// assertions below refuse to compile if a dialect has no test here.
macro_rules! write_tests {
    ($($name:ident => $dialect:ident,)+) => {
        const TESTED: &[Dialect] = &[$(Dialect::$dialect),+];

        $(
            #[test]
            fn $name() {
                assert_writes_accepted(Dialect::$dialect);
            }
        )+
    };
}

write_tests! {
    writes_are_accepted_for_common_lisp => CommonLisp,
    writes_are_accepted_for_emacs_lisp => EmacsLisp,
    writes_are_accepted_for_lfe => Lfe,
    writes_are_accepted_for_scheme => Scheme,
    writes_are_accepted_for_racket => Racket,
    writes_are_accepted_for_clojure => Clojure,
    writes_are_accepted_for_hy => Hy,
    writes_are_accepted_for_carp => Carp,
    writes_are_accepted_for_janet => Janet,
    writes_are_accepted_for_fennel => Fennel,
}

const _: () = {
    // Every dialect but `Unknown` is owned, and each has its test, in order.
    assert!(DIALECTS.len() + 1 == Dialect::ALL.len());
    assert!(TESTED.len() == DIALECTS.len());
    let mut index = 0;
    while index < TESTED.len() {
        assert!(TESTED[index] as u8 == DIALECTS[index] as u8);
        index += 1;
    }
};
