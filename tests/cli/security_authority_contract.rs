use super::*;

#[test]
fn rooted_missing_input_is_an_io_error() {
    let root = fresh_temp_dir("authority-missing");
    let output = paredit()
        .env("PAREDIT_ROOT", &root)
        .args(["inspect", "check", "--file"])
        .arg(root.join("missing.lisp"))
        .args(["--output", "json"])
        .output()
        .expect("command");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("environment.io"));
}

#[test]
fn mcp_responds_without_closing_stdin() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    use std::time::Duration;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_paredit"))
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("mcp");
    let mut input = child.stdin.take().expect("stdin");
    let output = child.stdout.take().expect("stdout");
    let (sender, receiver) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    writeln!(
        input,
        "{}",
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}})
    )
    .unwrap();
    receiver
        .recv_timeout(Duration::from_secs(20))
        .expect("initialize response")
        .unwrap();
    writeln!(input, "{}", serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"paredit_run","arguments":{"args":["inspect","check"]}}})).unwrap();
    let response = receiver.recv_timeout(Duration::from_secs(20));
    drop(input);
    let _ = child.kill();
    let _ = child.wait();
    reader.join().unwrap();
    let line = response
        .expect("tool response while stdin remains open")
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&line).unwrap()["id"],
        2
    );
}

#[cfg(unix)]
#[test]
fn external_diagnostics_uses_root_scratch_with_outside_tmpdir() {
    use std::os::unix::fs::PermissionsExt;
    let root = fs::canonicalize(fresh_temp_dir("authority-scratch-root")).unwrap();
    let outside = fresh_temp_dir("authority-scratch-outside");
    let source = root.join("input.lisp");
    let program = root.join("fake-sbcl");
    fs::write(&source, "(print 1)\n").unwrap();
    fs::write(&program, "#!/bin/sh\nfor d in \"$PAREDIT_ROOT\"/paredit-external-*; do [ -d \"$d\" ] && printf '%s' \"$d\" > \"$PAREDIT_ROOT/observed\"; done\nexit 0\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    paredit()
        .env("PAREDIT_ROOT", &root)
        .env("TMPDIR", &outside)
        .args(["inspect", "external-diagnostics"])
        .arg(&source)
        .args(["--implementation", "sbcl", "--implementation-path"])
        .arg(&program)
        .assert()
        .success();
    let observed = fs::read_to_string(root.join("observed")).expect("scratch observed");
    assert!(std::path::Path::new(&observed).starts_with(fs::canonicalize(&root).unwrap()));
    assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
}

#[test]
fn rooted_discovery_cache_is_reused_and_cleared() {
    let root = fresh_temp_dir("authority-rooted-cache");
    let source = root.join("source");
    let cache = root.join("cache");
    fs::create_dir(&source).expect("source directory");
    fs::write(source.join("a.lisp"), "(print 1)\n").expect("source");
    let scan = |clear: bool| {
        let mut command = paredit();
        command
            .env("PAREDIT_ROOT", &root)
            .args(["inspect", "sources", "--output", "json", "--cache-dir"])
            .arg(&cache);
        if clear {
            command.arg("--clear-cache");
        }
        let result = command.arg(&source).assert().success();
        serde_json::from_slice::<serde_json::Value>(&result.get_output().stdout).expect("JSON")
    };
    assert_eq!(scan(false)["cache"], "missing");
    assert_eq!(scan(false)["cache"], "hit");
    assert_eq!(scan(true)["cache"], "missing");
}

#[cfg(unix)]
#[test]
fn rooted_cache_rejects_outside_and_symlink_destinations() {
    use std::os::unix::fs::symlink;
    let root = fresh_temp_dir("authority-cache-root");
    let outside = fresh_temp_dir("authority-cache-outside");
    let source = root.join("a.lisp");
    fs::write(&source, "(print 1)\n").expect("source");
    let linked = root.join("linked");
    symlink(&outside, &linked).expect("symlink");
    let inner = root.join("inner");
    fs::create_dir(&inner).expect("inner");
    let inner_link = root.join("inner-link");
    symlink(&inner, &inner_link).expect("inner symlink");
    for cache in [&outside, &linked, &inner_link] {
        let output = paredit()
            .env("PAREDIT_ROOT", &root)
            .args(["inspect", "sources", "--output", "json", "--cache-dir"])
            .arg(cache)
            .arg(&source)
            .output()
            .expect("command");
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("refusal.write-target"));
    }
    assert_eq!(fs::read_dir(outside).expect("outside").count(), 0);
    assert_eq!(fs::read_dir(inner).expect("inner").count(), 0);
}

#[cfg(unix)]
#[test]
fn rooted_lint_cache_does_not_block_on_fifo_secret() {
    let root = fresh_temp_dir("authority-cache-fifo");
    let source = root.join("a.lisp");
    let cache = root.join("cache");
    fs::create_dir(&cache).expect("cache");
    fs::write(&source, "(print 1)\n").expect("source");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(cache.join(".secret"))
            .status()
            .expect("mkfifo")
            .success()
    );
    paredit()
        .env("PAREDIT_ROOT", &root)
        .args(["inspect", "lint", "--cache-dir"])
        .arg(&cache)
        .arg(&source)
        .assert()
        .success();
}

#[test]
fn root_rejects_auxiliary_reads_and_manifest_escape() {
    let directory = fresh_temp_dir("authority-auxiliary-reads");
    let root = directory.join("root");
    let outside = directory.join("outside");
    fs::create_dir(&root).expect("root");
    fs::create_dir(&outside).expect("outside");
    let source = root.join("input.lisp");
    let baseline = outside.join("baseline.json");
    fs::write(&source, "(print 1)\n").expect("source");
    fs::write(&baseline, "{}\n").expect("baseline");
    fs::write(root.join("deps.edn"), "{:paths [\"../outside\"]}\n").expect("manifest");
    for arguments in [
        vec![
            "inspect".into(),
            "lint".into(),
            "--baseline".into(),
            baseline.clone(),
            source.clone(),
        ],
        vec![
            "inspect".into(),
            "agent-report".into(),
            "--file".into(),
            source.clone(),
            "--since".into(),
            baseline.clone(),
        ],
        vec![
            "inspect".into(),
            "lint".into(),
            "--custom-rules".into(),
            outside.clone(),
            source.clone(),
        ],
        vec![
            "inspect".into(),
            "sources".into(),
            "--from-manifest".into(),
            root.clone(),
        ],
    ] {
        let output = paredit()
            .env("PAREDIT_ROOT", &root)
            .args(arguments)
            .output()
            .expect("command");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            !output.status.success() && combined.contains("refusal.workspace"),
            "{combined}"
        );
    }
}

#[test]
fn root_allows_custom_rules_inside_the_workspace() {
    let directory = fresh_temp_dir("authority-custom-rules-inside");
    let rules = directory.join("rules");
    fs::create_dir(&rules).expect("rules");
    paredit()
        .env("PAREDIT_ROOT", &directory)
        .args(["inspect", "lint", "--list-rules", "--custom-rules"])
        .arg(rules)
        .assert()
        .success();
}

#[test]
fn patch_preview_is_allowed_in_read_only_mode() {
    let directory = fresh_temp_dir("authority-patch-preview");
    let before = directory.join("before.lisp");
    let after = directory.join("after.lisp");
    let target = directory.join("target.lisp");
    fs::write(&before, "(print 1)\n").expect("before");
    fs::write(&after, "(print 2)\n").expect("after");
    fs::write(&target, "(print 1)\n").expect("target");
    paredit()
        .env("PAREDIT_READ_ONLY", "1")
        .args(["refactor", "patch", "--from"])
        .arg(before)
        .arg("--to")
        .arg(after)
        .arg("--apply-to")
        .arg(&target)
        .assert()
        .success();
    assert_eq!(fs::read_to_string(target).expect("target"), "(print 1)\n");
}

#[test]
fn suppression_removal_is_refused_before_dispatch() {
    let directory = fresh_temp_dir("authority-suppression-removal");
    let source = directory.join("input.lisp");
    let text = "; paredit:ignore unused-variable\n(print 1)\n";
    fs::write(&source, text).expect("source");
    for flag in ["--dry-run", "--read-only"] {
        let mut command = paredit();
        if flag == "--read-only" {
            command.env("PAREDIT_READ_ONLY", "1");
        } else {
            command.arg(flag);
        }
        let output = command
            .args([
                "inspect",
                "lint",
                "--output",
                "json",
                "--remove-unused-suppressions",
            ])
            .arg(&source)
            .output()
            .expect("command");
        assert_eq!(output.status.code(), Some(1));
        let error: serde_json::Value = serde_json::from_slice(&output.stderr).expect("JSON error");
        assert_eq!(error["error"]["code"], "refusal.dry-run", "{flag}");
        assert_eq!(fs::read_to_string(&source).expect("source"), text);
    }
}

#[test]
fn repair_reset_is_reported_as_an_auxiliary_artifact_write() {
    let output = paredit()
        .args([
            "inspect",
            "capabilities",
            "--output",
            "json",
            "--schema-version",
            "1",
        ])
        .output()
        .expect("capabilities");
    assert!(output.status.success());
    let catalog: serde_json::Value = serde_json::from_slice(&output.stdout).expect("catalog");
    let mut pending = vec![&catalog["commands"]];
    let mut found = 0;
    while let Some(children) = pending.pop() {
        for command in children.as_array().expect("commands") {
            if let Some(nested) = command.get("commands") {
                pending.push(nested);
                continue;
            }
            if command["args"]
                .as_array()
                .expect("args")
                .iter()
                .any(|arg| arg["long"] == "repair-reset")
            {
                found += 1;
                assert!(
                    command["auxiliary_effects"]
                        .as_array()
                        .expect("effects")
                        .iter()
                        .any(|effect| effect == "artifact_write")
                );
            }
        }
    }
    assert!(found > 0);
}

fn mcp_call(extra: &[&str], arguments: serde_json::Value) -> serde_json::Value {
    let init = serde_json::json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":{}});
    let call = serde_json::json!({"jsonrpc":"2.0", "id":2, "method":"tools/call", "params":{"name":"paredit_run", "arguments":{"args":arguments}}});
    let output = paredit()
        .arg("mcp")
        .args(extra)
        .write_stdin(format!("{init}\n{call}\n"))
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    serde_json::from_slice(output.split(|byte| *byte == b'\n').nth(1).expect("reply"))
        .expect("JSON-RPC response")
}

#[test]
fn read_only_mcp_treats_passive_cache_as_a_miss() {
    let directory = fresh_temp_dir("authority-cache");
    let file = directory.join("input.lisp");
    let cache = directory.join("cache");
    fs::write(&file, "(defun f () 1)\n").expect("fixture");
    let reply = mcp_call(
        &["--read-only"],
        serde_json::json!(["inspect", "sources", "--cache-dir", cache, file]),
    );
    assert_eq!(reply["result"]["isError"], false, "{reply}");
    assert!(!cache.exists());
}

#[test]
fn mcp_root_rejects_a_file_outside_the_workspace() {
    let directory = fresh_temp_dir("authority-root");
    let root = directory.join("root");
    fs::create_dir(&root).expect("root");
    let outside = directory.join("outside.lisp");
    fs::write(&outside, "(defun outside () 1)\n").expect("fixture");
    let root = root.to_string_lossy().into_owned();
    let reply = mcp_call(
        &["--root", &root],
        serde_json::json!(["inspect", "check", "--file", outside]),
    );
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert!(reply.to_string().contains("refusal.workspace"), "{reply}");
}

#[test]
fn mcp_root_rejects_an_output_outside_the_workspace() {
    let directory = fresh_temp_dir("authority-root-output");
    let root = directory.join("root");
    fs::create_dir(&root).expect("root");
    let file = root.join("input.lisp");
    let outside = directory.join("tests.lisp");
    fs::write(&file, "(defun f (x) x)\n").expect("fixture");
    let root_arg = root.to_string_lossy().into_owned();
    let reply = mcp_call(
        &["--root", &root_arg],
        serde_json::json!(["generate", "tests", "--write", "--into", outside, file]),
    );
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert!(
        reply.to_string().contains("refusal.write-target"),
        "{reply}"
    );
    assert!(!outside.exists());
}

#[test]
fn mcp_root_rejects_workspace_discovery_outside_the_workspace() {
    let directory = fresh_temp_dir("authority-root-scan");
    let root = directory.join("root");
    let outside = directory.join("outside");
    fs::create_dir(&root).expect("root");
    fs::create_dir(&outside).expect("outside");
    fs::write(outside.join("input.lisp"), "(defun f () 1)\n").expect("fixture");
    let root_arg = root.to_string_lossy().into_owned();
    let reply = mcp_call(
        &["--root", &root_arg],
        serde_json::json!(["inspect", "sources", outside]),
    );
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert!(reply.to_string().contains("refusal.workspace"), "{reply}");
}

#[test]
fn mcp_root_rejects_a_baseline_outside_the_workspace() {
    let directory = fresh_temp_dir("authority-root-baseline");
    let root = directory.join("root");
    fs::create_dir(&root).expect("root");
    let source = root.join("source.lisp");
    let baseline = directory.join("baseline.json");
    fs::write(&source, "(defun f () 1)\n").expect("source");
    fs::write(&baseline, "{}").expect("baseline");
    let root_arg = root.to_string_lossy().into_owned();
    let reply = mcp_call(
        &["--root", &root_arg],
        serde_json::json!(["inspect", "api-diff", "--baseline", baseline, source]),
    );
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert!(reply.to_string().contains("refusal.workspace"), "{reply}");
}

#[test]
fn mcp_root_rejects_ring_parent_outside_workspace_before_creating_it() {
    let directory = fresh_temp_dir("authority-root-ring");
    let root = directory.join("root");
    fs::create_dir(&root).expect("root");
    let source = root.join("source.lisp");
    let outside = directory.join("outside");
    let ring = outside.join("ring.json");
    fs::write(&source, "(defun f () 1)\n").expect("source");
    let root_arg = root.to_string_lossy().into_owned();
    let reply = mcp_call(
        &["--root", &root_arg],
        serde_json::json!([
            "edit",
            "copy",
            "--path",
            "0.1",
            "--to-ring",
            "--ring",
            ring,
            "--file",
            source
        ]),
    );
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert!(!outside.exists());
}

#[test]
fn mcp_dry_run_refuses_auxiliary_writes_before_starting_the_child() {
    let directory = fresh_temp_dir("authority-dry-run-ring");
    let source = directory.join("source.lisp");
    let ring = directory.join("ring.json");
    fs::write(&source, "(defun f () 1)\n").expect("source");
    let reply = mcp_call(
        &["--dry-run"],
        serde_json::json!([
            "edit",
            "copy",
            "--path",
            "0.1",
            "--to-ring",
            "--ring",
            ring,
            "--file",
            source
        ]),
    );
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert!(reply.to_string().contains("refusal.dry-run"), "{reply}");
    assert!(
        reply["result"].get("structuredContent").is_none(),
        "{reply}"
    );
    assert!(!ring.exists());
}

#[test]
fn invalid_archive_does_not_create_rooted_destination() {
    let directory = fresh_temp_dir("authority-invalid-archive");
    let archive = directory.join("input.tar");
    let target = directory.join("extract");
    fs::write(&archive, [b'x'; 512]).expect("invalid archive");
    let root = directory.to_string_lossy().into_owned();
    let reply = mcp_call(
        &["--root", &root],
        serde_json::json!([
            "inspect",
            "sources",
            "--from-archive",
            archive,
            "--extract-to",
            target,
            directory
        ]),
    );
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert!(!target.exists());
}

#[cfg(unix)]
#[test]
fn mcp_root_rejects_symlink_outside_the_workspace() {
    let directory = fresh_temp_dir("authority-root-link");
    let root = directory.join("root");
    fs::create_dir(&root).expect("root");
    let outside = directory.join("outside.lisp");
    let link = root.join("link.lisp");
    fs::write(&outside, "(defun outside () 1)\n").expect("fixture");
    std::os::unix::fs::symlink(&outside, &link).expect("symlink");
    let root_arg = root.to_string_lossy().into_owned();
    let reply = mcp_call(
        &["--root", &root_arg],
        serde_json::json!(["inspect", "check", "--file", link]),
    );
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert!(reply.to_string().contains("refusal.workspace"), "{reply}");
}

#[test]
fn dry_run_refuses_archive_extraction_before_creating_directory() {
    let directory = fresh_temp_dir("authority-archive");
    let archive = directory.join("input.tar");
    let target = directory.join("extract");
    fs::write(&archive, []).expect("fixture");
    paredit()
        .args(["inspect", "sources", "--dry-run", "--from-archive"])
        .arg(&archive)
        .arg("--extract-to")
        .arg(&target)
        .arg(&target)
        .assert()
        .failure()
        .stderr(predicate::str::contains("refusal.dry-run"));
    assert!(!target.exists());
}

#[test]
fn dry_run_preserves_write_requirements_before_refusing_other_disk_changes() {
    let directory = fresh_temp_dir("authority-requires");
    let file = directory.join("input.lisp");
    let target = directory.join("tests.lisp");
    fs::write(&file, "(defun f () 1)\n").expect("fixture");
    paredit()
        .args(["generate", "tests", "--dry-run", "--into"])
        .arg(&target)
        .arg(&file)
        .assert()
        .code(2);
    paredit()
        .args(["generate", "tests", "--dry-run", "--write", "--into"])
        .arg(&target)
        .arg(&file)
        .assert()
        .code(1)
        .stderr(predicate::str::contains("refusal.dry-run"));
    assert!(!target.exists());
}

#[test]
fn authority_classifies_every_catalog_leaf_and_writing_flag() {
    use paredit_core_safety::authority::{
        Authority, CommandEffect, ExecutionSurface, classify_arguments,
    };
    let output = paredit()
        .args([
            "inspect",
            "capabilities",
            "--output",
            "json",
            "--schema-version",
            "1",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let catalog: serde_json::Value = serde_json::from_slice(&output).expect("catalog");
    let writing_flags = [
        "write",
        "fix",
        "apply",
        "in-place",
        "remove-unused-suppressions",
        "write-baseline",
        "manifest-out",
        "to-ring",
        "save-baseline",
        "undo-out",
        "into",
        "repair-reset",
        "extract-to",
        "from-archive",
        "clear-cache",
        "verify-command",
    ];
    let mut pending = vec![(Vec::<String>::new(), &catalog["commands"])];
    let mut leaves = 0;
    let mut flags = 0;
    let mut counterexamples = 0;
    while let Some((prefix, children)) = pending.pop() {
        for child in children.as_array().expect("commands") {
            let mut path = prefix.clone();
            path.push(child["name"].as_str().expect("name").to_owned());
            if let Some(nested) = child.get("commands") {
                pending.push((path, nested));
                continue;
            }
            leaves += 1;
            let effects = classify_arguments(&path);
            assert!(!effects.is_empty(), "unclassified leaf: {path:?}");
            if [
                &["fix", "apply"][..],
                &["config", "init"][..],
                &["refactor", "create-checkpoint"][..],
                &["refactor", "delete-checkpoint"][..],
            ]
            .iter()
            .any(|verb| verb.iter().copied().eq(path.iter().map(String::as_str)))
            {
                assert!(
                    effects
                        .iter()
                        .any(|effect| *effect != CommandEffect::PureRead),
                    "{path:?}"
                );
            }
            for argument in child["args"].as_array().expect("arguments") {
                let Some(flag) = argument["long"].as_str() else {
                    continue;
                };
                if !writing_flags.contains(&flag) {
                    continue;
                }
                flags += 1;
                let mut argv = path.clone();
                argv.push(format!("--{flag}"));
                let effects = classify_arguments(&argv);
                assert!(
                    effects
                        .iter()
                        .any(|effect| *effect != CommandEffect::PureRead),
                    "{argv:?}"
                );
                let authority = Authority {
                    surface: ExecutionSurface::McpRun,
                    read_only: true,
                    ..Authority::default()
                };
                assert!(
                    effects
                        .iter()
                        .any(|effect| authority.check(*effect, None).is_err()),
                    "{argv:?}"
                );
                let broken_source_write_only = effects
                    .iter()
                    .all(|effect| *effect != CommandEffect::SourceWrite);
                if broken_source_write_only {
                    counterexamples += 1;
                }
            }
        }
    }
    eprintln!(
        "leaves={leaves} writing_flags={flags} broken_source_write_only_counterexamples={counterexamples}"
    );
    assert!(leaves >= 488);
    assert!(flags > 0);
    assert!(counterexamples > 0);
}

#[test]
fn read_only_environment_refuses_source_writes() {
    let directory = fresh_temp_dir("authority-read-only");
    let file = directory.join("source.lisp");
    let source = "(defun f (x)\n(if x 1 2))\n";
    fs::write(&file, source).expect("write fixture");
    paredit()
        .env("PAREDIT_READ_ONLY", "1")
        .args(["edit", "format", "--file"])
        .arg(&file)
        .arg("--write")
        .assert()
        .failure();
    assert_eq!(fs::read_to_string(file).expect("read fixture"), source);
}

#[test]
fn mcp_file_tool_treats_dash_prefixed_path_as_data() {
    let directory = fresh_temp_dir("authority-dash-path");
    let initialize =
        serde_json::json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":{}});
    let call = serde_json::json!({"jsonrpc":"2.0", "id":2, "method":"tools/call", "params":{"name":"paredit_check", "arguments":{"path":"--help"}}});
    let input = format!("{initialize}\n{call}\n");
    let output = paredit()
        .current_dir(directory)
        .arg("mcp")
        .write_stdin(input)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let response: serde_json::Value = serde_json::from_slice(
        output
            .split(|byte| *byte == b'\n')
            .nth(1)
            .expect("tool reply"),
    )
    .expect("JSON-RPC response");
    assert_eq!(response["result"]["structuredContent"]["exit_code"], 1);
}

#[test]
fn mcp_dry_run_inherits_authority_in_its_child() {
    let directory = fresh_temp_dir("authority-mcp-dry-run");
    let file = directory.join("input.lisp");
    let source = "(defun f (x)\n(if x 1 2))\n";
    fs::write(&file, source).expect("fixture");
    let reply = mcp_call(
        &["--dry-run"],
        serde_json::json!(["edit", "format", "--file", file, "--write"]),
    );
    assert_eq!(reply["result"]["isError"], false, "{reply}");
    assert_eq!(fs::read_to_string(file).expect("input"), source);
}

#[test]
fn mcp_rejects_calls_before_initialize_and_unknown_arguments() {
    let messages = [
        serde_json::json!({"jsonrpc":"2.0", "id":1, "method":"tools/call", "params":{"name":"paredit_capabilities", "arguments":{}}}),
        serde_json::json!({"jsonrpc":"2.0", "id":2, "method":"initialize", "params":{}}),
        serde_json::json!({"jsonrpc":"2.0", "id":3, "method":"tools/call", "params":{"name":"paredit_capabilities", "arguments":{"unknown":true}}}),
    ];
    let input = messages
        .iter()
        .map(serde_json::Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let output = paredit()
        .arg("mcp")
        .write_stdin(input)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let replies: Vec<serde_json::Value> = String::from_utf8(output)
        .expect("UTF-8")
        .lines()
        .map(|line| serde_json::from_str(line).expect("JSON-RPC response"))
        .collect();
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["error"]["code"], -32600);
    assert_eq!(replies[1]["result"]["serverInfo"]["name"], "paredit");
    assert_eq!(replies[2]["error"]["code"], -32602);
}
