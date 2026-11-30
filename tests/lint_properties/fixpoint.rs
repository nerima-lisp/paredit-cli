use std::{fs, process::Command};

use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_syntax::dialect::Dialect;
use paredit_dev_test_support::lint::run_catalog;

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

fn check_fixpoint(dialect: Dialect, source: &str) -> Result<(String, Vec<&'static str>), String> {
    let serial = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("paredit-fixpoint-{}-{serial}", std::process::id()));
    fs::create_dir(&path).map_err(|e| e.to_string())?;
    let dir = TempDir(path);
    let ext = extension(dialect);
    assert_eq!(Dialect::from_extension(ext), dialect);
    let file = if ext.is_empty() {
        dir.0.join("input")
    } else {
        dir.0.join(format!("input.{ext}"))
    };
    fs::write(&file, source).map_err(|e| e.to_string())?;
    let apply = || -> Result<(String, Vec<&'static str>), String> {
        let output = Command::new(env!("CARGO_BIN_EXE_paredit"))
            .current_dir(&dir.0)
            .args(["fix", "apply", "--preset", "all", "--output", "json"])
            .arg(&file)
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(format!(
                "fix apply failed for {dialect:?}: {source:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        let report: serde_json::Value = serde_json::from_slice(&output.stdout)
            .map_err(|error| format!("invalid fix report: {error}"))?;
        let files = report["files"]
            .as_array()
            .ok_or("fix report has no files")?;
        let mut rules = Vec::new();
        for file in files {
            let entries = file["per_rule"]
                .as_array()
                .ok_or("fix report has no per_rule")?;
            for entry in entries {
                let name = entry["rule"].as_str().ok_or("fix report has no rule")?;
                let count = entry["count"].as_u64().ok_or("fix report has no count")?;
                let rule = CATALOG
                    .names()
                    .find(|candidate| *candidate == name)
                    .ok_or_else(|| format!("unknown applied rule: {name}"))?;
                if count > 0 {
                    rules.push(rule);
                }
            }
        }
        let fixed = fs::read_to_string(&file).map_err(|e| e.to_string())?;
        Ok((fixed, rules))
    };
    let (fixed, rules) = apply()?;
    let remaining: Vec<_> = run_catalog(CATALOG, head_index(), dialect, &fixed)
        .into_iter()
        .filter_map(|outcome| {
            let (finding, fix) = outcome.into_parts();
            fix.map(|_| finding.rule)
        })
        .collect();
    if !remaining.is_empty() {
        return Err(format!(
            "fix apply left fixable findings {remaining:?} for {dialect:?}: {source:?} -> {fixed:?}"
        ));
    }
    Ok((fixed, rules))
}

#[test]
fn fix_apply_changes_known_input_then_is_idempotent() {
    let (fixed, rules) = check_fixpoint(Dialect::CommonLisp, "(progn x)").unwrap();
    assert_eq!(fixed, "x");
    assert!(rules.contains(&"redundant-progn"));
}

#[test]
fn fix_apply_is_idempotent() {
    super::support::run_property_without_enumeration(
        "proptest-regressions/lint_fixpoint_properties.txt",
        |dialect, source| {
            let (_, rules) = check_fixpoint(dialect, source)?;
            Ok(rules)
        },
    );
}
