use std::{cell::Cell, fs, process::Command};

use paredit_cli::lint::CATALOG;
use paredit_core_syntax::dialect::Dialect;
use paredit_dev_test_support::{
    enumerate::{Lexicon, enumerate_sexprs},
    generate::document_strategy,
    lint::lint_corpus,
};
use proptest::test_runner::{Config, FileFailurePersistence, TestCaseError, TestRunner};

const fn extension(dialect: Dialect) -> &'static str {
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
        Dialect::Unknown => "",
    }
}

static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn check_fixpoint(dialect: Dialect, source: &str) -> Result<String, String> {
    let serial = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("paredit-fixpoint-{}-{serial}", std::process::id()));
    fs::create_dir(&path).map_err(|e| e.to_string())?;
    let dir = TempDir(path);
    let ext = extension(dialect);
    let file = if ext.is_empty() {
        dir.0.join("input")
    } else {
        dir.0.join(format!("input.{ext}"))
    };
    fs::write(&file, source).map_err(|e| e.to_string())?;
    let apply = || -> Result<String, String> {
        let output = Command::new(env!("CARGO_BIN_EXE_paredit"))
            .current_dir(&dir.0)
            .args(["fix", "apply", "--preset", "all"])
            .arg(&file)
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(format!(
                "fix apply failed for {dialect:?}: {source:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        fs::read_to_string(&file).map_err(|e| e.to_string())
    };
    // Each invocation has its own 64-pass cap; permit up to 64 invocations
    // to observe a fixed point rather than assuming one invocation is enough.
    let mut previous = source.to_owned();
    for _ in 0..64 {
        let current = apply()?;
        if current == previous {
            return Ok(current);
        }
        previous = current;
    }
    Err(format!(
        "fix apply did not converge within 64 invocations for {dialect:?}: {source:?} -> {previous:?}"
    ))
}

#[test]
fn fix_apply_changes_known_input_then_converges() {
    assert_eq!(
        check_fixpoint(Dialect::CommonLisp, "(progn x)").unwrap(),
        "x"
    );
}

#[test]
fn fix_apply_converges_for_seeds_and_enumerated_inputs() {
    let mut cases = 0;
    let mut changed = 0;
    lint_corpus(
        CATALOG,
        include_str!("fixtures/lint_golden/broad.lisp"),
        include_str!("fixtures/lint_golden/emacs-lisp.el"),
    )
    .replay_all(|seed| {
        changed += usize::from(check_fixpoint(seed.dialect, &seed.text)? != seed.text);
        cases += 1;
        Ok::<_, String>(())
    })
    .unwrap();
    let seeds = cases;
    for dialect in Dialect::ALL {
        let lexicon = Lexicon::small(dialect);
        for source in enumerate_sexprs(&lexicon, 1) {
            changed += usize::from(check_fixpoint(dialect, &source).unwrap() != source);
            cases += 1;
        }
    }
    println!(
        "fixpoint: {seeds} seeds, {} enumerated, {changed} changed",
        cases - seeds
    );
}

#[test]
fn fix_apply_converges_for_generated_inputs() {
    let cases = Cell::new(0);
    let changed = Cell::new(0);
    for dialect in Dialect::ALL {
        let mut runner = TestRunner::new(Config {
            failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
                "proptest-regressions/lint_fixpoint_properties.txt",
            ))),
            ..Config::default()
        });
        runner
            .run(&document_strategy(dialect), |source| {
                changed.set(
                    changed.get()
                        + usize::from(
                            check_fixpoint(dialect, &source).map_err(TestCaseError::fail)?
                                != source,
                        ),
                );
                cases.set(cases.get() + 1);
                Ok(())
            })
            .unwrap();
    }
    println!(
        "fixpoint: {} generated, {} changed",
        cases.get(),
        changed.get()
    );
}
