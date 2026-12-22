use super::*;

#[test]
fn budgets_count_the_actual_json_including_truncation() {
    let dir = fresh_temp_dir("token-budget-format");
    let file = dir.join("input.lisp");
    fs::write(
        &file,
        (0..150)
            .map(|i| format!("(defun f{i} (x) (+ x {i}))\n"))
            .collect::<String>(),
    )
    .expect("fixture");
    for extra in [vec![], vec!["--compact-json"]] {
        let output = paredit()
            .args(["inspect", "agent-report", "--file"])
            .arg(&file)
            .args(["--output", "json", "--max-tokens", "1800"])
            .args(extra)
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        let report: serde_json::Value = serde_json::from_slice(&output).expect("JSON");
        assert!(report.get("truncation").is_some());
        assert!(output.len() <= 1800 * 4, "{} bytes", output.len());
        let broken_compact_estimate = serde_json::to_vec(&report).expect("compact").len();
        if output.iter().filter(|byte| **byte == b'\n').count() > 1 {
            assert!(broken_compact_estimate < output.len());
            let broken_budget = broken_compact_estimate;
            assert!(output.len() > broken_budget);
        }
    }
}

#[test]
fn impossible_budget_refuses_instead_of_printing_an_oversized_report() {
    paredit()
        .args([
            "inspect",
            "agent-report",
            "--output",
            "json",
            "--max-tokens",
            "1",
        ])
        .write_stdin("(defun f () 1)")
        .assert()
        .failure()
        .stdout("");
}

#[test]
fn execute_previews_explicit_files_with_function_mode() {
    let dir = fresh_temp_dir("execute-files");
    let file = dir.join("input.lisp");
    let source = "(defun old-name () 1)\n(old-name)\n";
    fs::write(&file, source).expect("fixture");
    let output = paredit()
        .args([
            "refactor", "execute", "--from", "old-name", "--to", "new-name",
        ])
        .arg(&file)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: serde_json::Value = serde_json::from_slice(&output).expect("JSON");
    assert_eq!(report["command"], "refactor execute");
    assert_eq!(report["mode"], "function");
    assert_eq!(fs::read_to_string(file).expect("input"), source);
}

#[test]
fn execute_retains_the_explicit_dialect_during_verification() {
    let dir = fresh_temp_dir("execute-dialect");
    let file = dir.join("input.el");
    fs::write(&file, "(defun old-name () 1)\n(old-name)\n").expect("fixture");
    paredit()
        .args([
            "refactor",
            "execute",
            "--dialect",
            "common-lisp",
            "--from",
            "old-name",
            "--to",
            "new-name",
        ])
        .arg(file)
        .assert()
        .success();
}

#[test]
fn refactor_omits_rewritten_and_unchanged_files() {
    let dir = fresh_temp_dir("refactor-compact");
    let changed = dir.join("changed.lisp");
    let unchanged = dir.join("unchanged.lisp");
    let changed2 = dir.join("changed2.lisp");
    let unchanged2 = dir.join("unchanged2.lisp");
    fs::write(&changed, "(defun old-name () 1)\n(old-name)\n").expect("fixture");
    fs::write(&unchanged, "(defun unrelated () 1)\n").expect("fixture");
    fs::write(&changed2, "(old-name)\n").expect("fixture");
    fs::write(&unchanged2, "(unrelated)\n").expect("fixture");
    let output = paredit()
        .args([
            "refactor",
            "rename-function",
            "--from",
            "old-name",
            "--to",
            "new-name",
            "--omit-rewritten",
            "--changed-only",
        ])
        .arg(&changed)
        .arg(&unchanged)
        .arg(&changed2)
        .arg(&unchanged2)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: serde_json::Value = serde_json::from_slice(&output).expect("JSON");
    let files = report["files"].as_array().expect("files");
    assert_eq!(files.len(), 2);
    let paths: Vec<_> = files
        .iter()
        .map(|file| file["path"].as_str().unwrap())
        .collect();
    assert!(paths.contains(&changed.to_str().unwrap()));
    assert!(paths.contains(&changed2.to_str().unwrap()));
    assert!(files.iter().all(|file| file.get("rewritten").is_none()));
}

#[test]
fn default_and_configured_json_formats_are_distinct() {
    let baseline = paredit()
        .env_remove("PAREDIT_COMPACT_JSON")
        .args([
            "inspect",
            "check",
            "--dialect",
            "common-lisp",
            "--output",
            "json",
        ])
        .write_stdin("(a)\n")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(baseline, b"{\n  \"dialect\": \"common-lisp\",\n  \"error\": null,\n  \"errors\": [],\n  \"file\": null,\n  \"paredit_config\": null,\n  \"schema_version\": 1,\n  \"status\": \"ok\"\n}\n");
    let dir = fresh_temp_dir("json-default-format");
    let run = |env: Option<&str>| {
        let mut command = paredit();
        command.current_dir(&dir).env_remove("PAREDIT_COMPACT_JSON");
        if let Some(value) = env {
            command.env("PAREDIT_COMPACT_JSON", value);
        }
        command
            .args([
                "inspect",
                "capabilities",
                "--namespace",
                "refactor",
                "--command",
                "execute",
            ])
            .assert()
            .success()
            .get_output()
            .stdout
            .clone()
    };
    let normal = run(None);
    let value: serde_json::Value = serde_json::from_slice(&normal).unwrap();
    assert_eq!(value["schema_version"], 1);
    assert_eq!(
        normal,
        format!("{}\n", serde_json::to_string_pretty(&value).unwrap()).as_bytes()
    );
    let compact = format!("{}\n", serde_json::to_string(&value).unwrap());
    assert_eq!(run(Some("1")), compact.as_bytes());
    assert_eq!(run(Some("true")), compact.as_bytes());
    fs::write(dir.join("paredit.toml"), "[output]\ncompact-json = true\n").unwrap();
    assert_eq!(run(None), compact.as_bytes());
}

#[test]
fn compact_json_applies_to_invalid_configuration_warning() {
    let dir = fresh_temp_dir("compact-config-warning");
    fs::write(dir.join("paredit.toml"), "[output\n").unwrap();
    let output = paredit()
        .current_dir(&dir)
        .args([
            "--compact-json",
            "inspect",
            "capabilities",
            "--namespace",
            "refactor",
            "--command",
            "execute",
        ])
        .assert()
        .success()
        .get_output()
        .stderr
        .clone();
    let warning: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(warning["status"], "warning");
    assert_eq!(
        output,
        format!("{}\n", serde_json::to_string(&warning).unwrap()).as_bytes()
    );
}

#[test]
fn refactor_output_flags_survive_invalid_configuration() {
    let dir = fresh_temp_dir("invalid-config-refactor");
    fs::write(dir.join("paredit.toml"), "[output\n").unwrap();
    let changed = dir.join("changed.lisp");
    let unchanged = dir.join("unchanged.lisp");
    fs::write(&changed, "(defun old-name () 1)\n").unwrap();
    fs::write(&unchanged, "(defun other () 1)\n").unwrap();
    let output = paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "rename-function",
            "--from",
            "old-name",
            "--to",
            "new-name",
            "--omit-rewritten",
            "--changed-only",
        ])
        .arg(&changed)
        .arg(&unchanged)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: serde_json::Value = serde_json::from_slice(&output).unwrap();
    let files = report["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["path"], changed.to_str().unwrap());
    assert!(files[0].get("rewritten").is_none());
}

#[test]
fn execute_writes_explicit_files() {
    let dir = fresh_temp_dir("execute-write");
    let file = dir.join("input.lisp");
    fs::write(&file, "(defun old-name () 1)\n(old-name)\n").unwrap();
    paredit()
        .args([
            "refactor", "execute", "--from", "old-name", "--to", "new-name", "--write",
        ])
        .arg(&file)
        .assert()
        .success();
    assert_eq!(
        fs::read_to_string(file).unwrap(),
        "(defun new-name () 1)\n(new-name)\n"
    );
}

#[cfg(unix)]
#[test]
fn execute_write_failure_preserves_every_input() {
    use std::os::unix::fs::PermissionsExt;
    let dir = fresh_temp_dir("execute-write-failure");
    let protected = dir.join("protected");
    fs::create_dir(&protected).unwrap();
    let first = dir.join("first.lisp");
    let second = protected.join("second.lisp");
    let source = "(defun old-name () 1)\n(old-name)\n";
    fs::write(&first, source).unwrap();
    fs::write(&second, source).unwrap();
    fs::set_permissions(&protected, fs::Permissions::from_mode(0o500)).unwrap();
    let outcome = paredit()
        .args([
            "refactor", "execute", "--from", "old-name", "--to", "new-name", "--write",
        ])
        .arg(&first)
        .arg(&second)
        .assert();
    fs::set_permissions(&protected, fs::Permissions::from_mode(0o700)).unwrap();
    outcome.failure();
    assert_eq!(fs::read_to_string(first).unwrap(), source);
    assert_eq!(fs::read_to_string(second).unwrap(), source);
}

#[test]
fn inspect_changed_only_keeps_only_files_with_results() {
    let dir = fresh_temp_dir("inspect-changed-only");
    let paths: Vec<_> = (0..4).map(|i| dir.join(format!("{i}.lisp"))).collect();
    for (i, path) in paths.iter().enumerate() {
        fs::write(
            path,
            if i % 2 == 0 {
                "(target)\n"
            } else {
                "(other)\n"
            },
        )
        .unwrap();
    }
    let output = paredit()
        .args(["inspect", "calls", "--symbol", "target", "--changed-only"])
        .args(&paths)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: serde_json::Value = serde_json::from_slice(&output).unwrap();
    let files = report["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    let actual: Vec<_> = files
        .iter()
        .map(|file| file["path"].as_str().unwrap())
        .collect();
    assert!(actual.contains(&paths[0].to_str().unwrap()));
    assert!(actual.contains(&paths[2].to_str().unwrap()));
    paredit()
        .args(["inspect", "outline", "--changed-only"])
        .write_stdin("(a)")
        .assert()
        .failure();
    paredit()
        .args(["inspect", "calls", "--changed-only", "--output", "text"])
        .args(&paths)
        .assert()
        .failure();
}

#[test]
fn refactor_changed_only_rejects_single_file_before_reading_it() {
    let output = paredit()
        .args([
            "refactor",
            "bulk",
            "missing.lisp",
            "--request",
            "missing.json",
            "--changed-only",
        ])
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    assert!(
        String::from_utf8(output)
            .unwrap()
            .contains("--changed-only requires")
    );
}

#[test]
fn refactor_changed_only_rejects_configured_text_output() {
    let dir = fresh_temp_dir("refactor-changed-text");
    fs::write(dir.join("paredit.toml"), "[output]\nformat = \"text\"\n").unwrap();
    let output = paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "execute",
            "--from",
            "old",
            "--to",
            "new",
            "--changed-only",
            "missing.lisp",
        ])
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    assert!(
        String::from_utf8(output)
            .unwrap()
            .contains("--changed-only requires")
    );
}

#[test]
fn omit_rewritten_removes_both_sides_of_definition_move() {
    let dir = fresh_temp_dir("omit-move");
    let from = dir.join("from.lisp");
    let to = dir.join("to.lisp");
    fs::write(&from, "(defun old-name () 1)\n").unwrap();
    let output = paredit()
        .args(["refactor", "move-definition", "--from-file"])
        .arg(&from)
        .arg("--to-file")
        .arg(&to)
        .args(["--path", "0", "--omit-rewritten"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert!(report.get("from_rewritten").is_none());
    assert!(report.get("to_rewritten").is_none());
}

#[test]
fn capabilities_reject_unknown_names() {
    paredit()
        .args([
            "inspect",
            "capabilities",
            "--namespace",
            "no-such-namespace",
        ])
        .assert()
        .failure();
    paredit()
        .args([
            "inspect",
            "capabilities",
            "--namespace",
            "refactor",
            "--command",
            "no-such-command",
        ])
        .assert()
        .failure();
}

#[test]
fn workspace_execute_preserves_symbol_default_in_help_and_catalog() {
    let help = paredit()
        .args(["refactor", "workspace-execute", "--help"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert!(
        String::from_utf8(help)
            .unwrap()
            .contains("[default: symbol]")
    );
    let output = paredit()
        .args([
            "inspect",
            "capabilities",
            "--namespace",
            "refactor",
            "--command",
            "workspace-execute",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: serde_json::Value = serde_json::from_slice(&output).unwrap();
    let args = report["commands"][0]["commands"][0]["args"]
        .as_array()
        .unwrap();
    let mode = args.iter().find(|arg| arg["id"] == "mode").unwrap();
    assert_eq!(mode["default_values"], serde_json::json!(["symbol"]));
}

#[test]
fn compact_json_and_capability_filter() {
    let output = paredit()
        .args([
            "--compact-json",
            "inspect",
            "capabilities",
            "--schema-version",
            "4",
            "--namespace",
            "refactor",
            "--command",
            "rename-function",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(output).expect("UTF-8");
    assert_eq!(text.lines().count(), 1);
    let report: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(report["schema_version"], 4);
    assert!(report["global_args"].is_array());
    assert_eq!(report["commands"].as_array().expect("commands").len(), 1);
    assert!(text.len() < 20_000);
}

#[test]
fn lint_limits_findings_without_changing_the_count() {
    let dir = fresh_temp_dir("lint-limit");
    let file = dir.join("input.lisp");
    fs::write(&file, "(defun f () (print 1) (print 2))\n").expect("fixture");
    let output = paredit()
        .args([
            "inspect",
            "lint",
            "--active-rules-only",
            "--max-findings",
            "0",
            "--compact-json",
        ])
        .arg(file)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: serde_json::Value = serde_json::from_slice(&output).expect("JSON");
    let total = report["finding_count"].as_u64().expect("count");
    assert!(total > 0);
    assert_eq!(report["findings"].as_array().expect("findings").len(), 0);
    assert_eq!(report["truncated"]["omitted"], total);
    assert!(
        report["per_rule"]
            .as_array()
            .expect("rules")
            .iter()
            .all(|rule| rule["count"].as_u64().unwrap_or(0) > 0)
    );
}

#[test]
fn outline_names_definitions_only() {
    let output = paredit()
        .args([
            "inspect",
            "outline",
            "--dialect",
            "common-lisp",
            "--output",
            "json",
        ])
        .write_stdin("(defun example () 1)\n(print value)\n")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let entries: serde_json::Value = serde_json::from_slice(&output).expect("valid JSON");
    let entries = entries.as_array().expect("outline array");
    assert_eq!(entries[0]["name"], "example");
    assert!(entries[1]["name"].is_null());
}

#[test]
fn lint_docs_filter_custom_rules() {
    let dir = fresh_temp_dir("lint-docs-filter");
    fs::write(
        dir.join("rules.lisp"),
        r#"(defrule first-rule :category suspicious :severity error
             :description "first" :pattern (print ?x) :message "first")
           (defrule second-rule :category suspicious :severity error
             :description "second" :pattern (write ?x) :message "second")"#,
    )
    .expect("write rules");
    let output = paredit()
        .args([
            "inspect",
            "lint",
            "--docs",
            "--rule",
            "first-rule",
            "--custom-rules",
        ])
        .arg(&dir)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let docs = String::from_utf8(output).expect("UTF-8");
    assert!(docs.contains("### `first-rule`"));
    assert!(!docs.contains("### `second-rule`"));
}
