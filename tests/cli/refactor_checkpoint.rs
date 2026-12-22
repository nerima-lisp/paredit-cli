//! `refactor create-checkpoint` / `list-checkpoints` / `restore-checkpoint` /
//! `delete-checkpoint`: a named point in time an agent can come back to
//! across separate CLI invocations, built on the same undo-journal content
//! hashing `refactor undo` uses.
//!
//! The property under test throughout is the one FR-008 exists for: a
//! checkpoint that no longer matches what is on disk must refuse to restore,
//! whether the drift came from this tool or from a person's editor, because
//! the two are indistinguishable from a content hash alone.

use super::*;

use serde_json::Value;

const ORIGINAL: &str = "(defun greet (name) (format t \"hi ~a\" name))\n";

#[test]
fn checkpoint_directory_is_not_created_without_write_authority() {
    let dir = workspace_with_source("checkpoint-authority-before-directory");
    for control in ["dry-run", "read-only"] {
        for rooted in [false, true] {
            let store = dir.join(format!("{control}-{rooted}/nested"));
            let mut command = paredit();
            command.current_dir(&dir);
            if control == "dry-run" {
                command.arg("--dry-run");
            } else {
                command.env("PAREDIT_READ_ONLY", "1");
            }
            command
                .args([
                    "refactor",
                    "create-checkpoint",
                    "--name",
                    "cp",
                    "--checkpoints-dir",
                ])
                .arg(&store);
            if rooted {
                command.arg("--root").arg(&dir);
            }
            command.arg("core.lisp").assert().failure();
            assert!(!store.parent().expect("store parent").exists());
        }
    }
}

#[test]
fn oversized_checkpoint_is_refused_before_publication() {
    let dir = workspace_with_source("checkpoint-size-limit");
    let store = dir.join("checkpoints");
    paredit()
        .current_dir(&dir)
        .args([
            "--max-input-bytes",
            "128",
            "refactor",
            "create-checkpoint",
            "--name",
            "cp",
            "--checkpoints-dir",
        ])
        .arg(&store)
        .arg("core.lisp")
        .assert()
        .failure();
    assert!(!store.join("cp.json").exists());
    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "create-checkpoint",
            "--name",
            "cp",
            "--checkpoints-dir",
        ])
        .arg(&store)
        .arg("core.lisp")
        .assert()
        .success();
    let saved = fs::read(store.join("cp.json")).expect("read original checkpoint");
    paredit()
        .current_dir(&dir)
        .args([
            "--max-input-bytes",
            "128",
            "refactor",
            "create-checkpoint",
            "--name",
            "cp",
            "--force",
            "--checkpoints-dir",
        ])
        .arg(&store)
        .arg("core.lisp")
        .assert()
        .failure();
    assert_eq!(
        fs::read(store.join("cp.json")).expect("read checkpoint"),
        saved
    );
}

#[test]
fn checkpoint_store_outside_refactor_root_is_refused() {
    let dir = workspace_with_source("checkpoint-store-root");
    let root = dir.join("root");
    fs::create_dir(&root).expect("create root");
    fs::write(root.join("core.lisp"), ORIGINAL).expect("write source");
    let outside = dir.join("outside");
    paredit()
        .current_dir(&dir)
        .args(["refactor", "create-checkpoint", "--name", "cp", "--root"])
        .arg(&root)
        .arg("--checkpoints-dir")
        .arg(&outside)
        .arg("core.lisp")
        .assert()
        .failure();
    assert!(!outside.exists());
}

#[test]
fn rooted_checkpoint_can_restore_and_does_not_replace_without_force() {
    let dir = workspace_with_source("checkpoint-store-inside-root");
    let store = dir.join("checkpoints");
    let create = || {
        let mut command = paredit();
        command
            .current_dir(&dir)
            .args(["refactor", "create-checkpoint", "--name", "cp", "--root"])
            .arg(&dir)
            .arg("--checkpoints-dir")
            .arg(&store)
            .arg("core.lisp");
        command
    };
    create().assert().success();
    let original = fs::read(store.join("cp.json")).expect("checkpoint");
    create().assert().failure();
    assert_eq!(
        fs::read(store.join("cp.json")).expect("checkpoint"),
        original
    );
    fs::write(dir.join("core.lisp"), "(changed)\n").expect("change source");
    paredit()
        .current_dir(&dir)
        .args(["refactor", "restore-checkpoint", "--name", "cp", "--root"])
        .arg(&dir)
        .arg("--checkpoints-dir")
        .arg(&store)
        .args(["--write", "--force"])
        .assert()
        .success();
    assert_eq!(read(&dir, "core.lisp"), ORIGINAL);
}

#[cfg(unix)]
#[test]
fn rooted_checkpoint_store_rejects_symlink_escape() {
    use std::os::unix::fs::symlink;
    let dir = workspace_with_source("checkpoint-store-symlink");
    let root = dir.join("root");
    let outside = dir.join("outside");
    fs::create_dir(&root).expect("root");
    fs::create_dir(&outside).expect("outside");
    fs::write(root.join("core.lisp"), ORIGINAL).expect("source");
    symlink(&outside, root.join("link")).expect("symlink");
    paredit()
        .current_dir(&dir)
        .args(["refactor", "create-checkpoint", "--name", "cp", "--root"])
        .arg(&root)
        .arg("--checkpoints-dir")
        .arg(root.join("link/checkpoints"))
        .arg("core.lisp")
        .assert()
        .failure();
    assert!(!outside.join("checkpoints").exists());
}

#[test]
fn rooted_checkpoint_store_obeys_authority_root_before_creation() {
    let dir = workspace_with_source("checkpoint-authority-root");
    let authority = dir.join("authority");
    fs::create_dir(&authority).expect("authority root");
    fs::write(authority.join("inside.lisp"), ORIGINAL).expect("source");
    let outside = dir.join("outside");
    paredit()
        .current_dir(&dir)
        .env("PAREDIT_ROOT", &authority)
        .args(["refactor", "create-checkpoint", "--name", "cp", "--root"])
        .arg(&dir)
        .arg("--checkpoints-dir")
        .arg(&outside)
        .arg(authority.join("inside.lisp"))
        .assert()
        .failure();
    assert!(!outside.exists());
}

#[test]
fn checkpoint_listing_does_not_disclose_names_outside_authority_root() {
    let dir = workspace_with_source("checkpoint-list-authority");
    let root = dir.join("root");
    let outside = dir.join("outside");
    fs::create_dir(&root).expect("root");
    fs::create_dir(&outside).expect("outside");
    fs::write(outside.join("private-name.json"), "{}\n").expect("outside entry");
    for action in ["list-checkpoints", "restore-checkpoint"] {
        let mut command = paredit();
        command
            .current_dir(&dir)
            .env("PAREDIT_ROOT", &root)
            .args(["refactor", action, "--checkpoints-dir"])
            .arg(&outside);
        if action == "restore-checkpoint" {
            command.args(["--name", "missing"]);
        }
        let output = command.output().expect("run");
        assert!(!output.status.success());
        assert!(!String::from_utf8_lossy(&output.stdout).contains("private-name"));
        assert!(!String::from_utf8_lossy(&output.stderr).contains("private-name"));
    }
}

#[test]
fn force_restores_multiple_drifted_files() {
    let dir = workspace_with_source("checkpoint-force-multiple");
    fs::write(dir.join("other.lisp"), "(original)\n").expect("write other");
    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "create-checkpoint",
            "--name",
            "cp",
            "core.lisp",
            "other.lisp",
        ])
        .assert()
        .success();
    fs::write(dir.join("core.lisp"), "(changed)\n").expect("change core");
    fs::write(dir.join("other.lisp"), "(changed)\n").expect("change other");
    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "restore-checkpoint",
            "--name",
            "cp",
            "--force",
            "--write",
        ])
        .assert()
        .success();
    assert_eq!(read(&dir, "core.lisp"), ORIGINAL);
    assert_eq!(read(&dir, "other.lisp"), "(original)\n");
}

#[test]
fn legacy_checkpoint_refuses_force_without_a_snapshot() {
    let dir = workspace_with_source("checkpoint-force-legacy");
    paredit()
        .current_dir(&dir)
        .args(["refactor", "create-checkpoint", "--name", "cp", "core.lisp"])
        .assert()
        .success();
    let path = dir.join(".paredit/checkpoints/cp.json");
    let mut value: Value = serde_json::from_slice(&fs::read(&path).expect("read checkpoint"))
        .expect("parse checkpoint");
    value["schema_version"] = 1.into();
    value.as_object_mut().expect("object").remove("snapshots");
    fs::write(
        path,
        serde_json::to_vec(&value).expect("serialize checkpoint"),
    )
    .expect("write checkpoint");
    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "restore-checkpoint",
            "--name",
            "cp",
            "--force",
            "--write",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("no saved snapshots"));
    assert_eq!(read(&dir, "core.lisp"), ORIGINAL);
}

fn workspace_with_source(label: &str) -> PathBuf {
    let dir = fresh_temp_dir(label);
    fs::write(dir.join("core.lisp"), ORIGINAL).expect("write source");
    dir
}

fn read(dir: &std::path::Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).expect("read file")
}

#[test]
fn create_checkpoint_records_the_current_content() {
    let dir = workspace_with_source("checkpoint-create");

    let output = paredit()
        .current_dir(&dir)
        .args(["refactor", "create-checkpoint", "--name", "before-rename"])
        .arg("core.lisp")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: Value = serde_json::from_slice(&output).expect("create report is JSON");

    assert_eq!(report["name"], "before-rename");
    assert_eq!(report["replaced_existing"], false);
    assert_eq!(report["files"].as_array().expect("files").len(), 1);

    let stored = fs::read_to_string(dir.join(".paredit/checkpoints/before-rename.json"))
        .expect("checkpoint file exists");
    let stored: Value = serde_json::from_str(&stored).expect("checkpoint is JSON");
    assert_eq!(stored["name"], "before-rename");
    assert_eq!(stored["journal"]["file_count"], 1);
}

#[test]
fn a_duplicate_checkpoint_name_is_refused_without_force() {
    let dir = workspace_with_source("checkpoint-duplicate");
    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "create-checkpoint",
            "--name",
            "cp1",
            "core.lisp",
        ])
        .assert()
        .success();

    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "create-checkpoint",
            "--name",
            "cp1",
            "core.lisp",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("already exists"));

    // --force replaces it and succeeds.
    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "create-checkpoint",
            "--name",
            "cp1",
            "--force",
            "core.lisp",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"replaced_existing\": true"));
}

#[test]
fn an_invalid_checkpoint_name_is_refused() {
    let dir = workspace_with_source("checkpoint-invalid-name");
    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "create-checkpoint",
            "--name",
            "../escape",
            "core.lisp",
        ])
        .assert()
        .failure();
}

#[test]
fn list_checkpoints_reports_name_and_files() {
    let dir = workspace_with_source("checkpoint-list");
    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "create-checkpoint",
            "--name",
            "cp1",
            "core.lisp",
        ])
        .assert()
        .success();

    let output = paredit()
        .current_dir(&dir)
        .args(["refactor", "list-checkpoints"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: Value = serde_json::from_slice(&output).expect("list report is JSON");

    assert_eq!(report["checkpoint_count"], 1);
    assert_eq!(report["checkpoints"][0]["name"], "cp1");
    assert_eq!(
        report["checkpoints"][0]["files"]
            .as_array()
            .expect("files")
            .len(),
        1
    );
}

#[test]
fn list_checkpoints_is_empty_when_none_were_created() {
    let dir = fresh_temp_dir("checkpoint-list-empty");
    let output = paredit()
        .current_dir(&dir)
        .args(["refactor", "list-checkpoints"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: Value = serde_json::from_slice(&output).expect("list report is JSON");
    assert_eq!(report["checkpoint_count"], 0);
}

/// The positive path: nothing touched the file after the checkpoint, so
/// restoring it is a confirmed no-op that reproduces the recorded content.
#[test]
fn restore_succeeds_when_the_file_is_unchanged_since_the_checkpoint() {
    let dir = workspace_with_source("checkpoint-restore-unchanged");
    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "create-checkpoint",
            "--name",
            "cp1",
            "core.lisp",
        ])
        .assert()
        .success();

    paredit()
        .current_dir(&dir)
        .args(["refactor", "restore-checkpoint", "--name", "cp1", "--write"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"status\": \"restored\""));

    assert_eq!(read(&dir, "core.lisp"), ORIGINAL);
}

/// Without `--write`, restore only reports — nothing changes on disk, even
/// after the covered file has drifted from the checkpoint.
#[test]
fn restore_without_write_reports_and_changes_nothing() {
    let dir = workspace_with_source("checkpoint-restore-report-only");
    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "create-checkpoint",
            "--name",
            "cp1",
            "core.lisp",
        ])
        .assert()
        .success();

    let modified = format!("{ORIGINAL};; edited after the checkpoint\n");
    fs::write(dir.join("core.lisp"), &modified).expect("modify file");

    let output = paredit()
        .current_dir(&dir)
        .args(["refactor", "restore-checkpoint", "--name", "cp1"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: Value = serde_json::from_slice(&output).expect("restore report is JSON");

    assert_eq!(report["status"], "blocked");
    assert_eq!(report["summary"]["restored_file_count"], 0);
    assert_eq!(report["write_requested"], false);
    assert_eq!(read(&dir, "core.lisp"), modified);
}

/// The critical safety property: a file changed after the checkpoint was
/// taken — simulated here exactly as a hand edit would look, a plain
/// filesystem write the checkpoint has no way to know about — must refuse to
/// restore rather than silently clobber it.
#[test]
fn restore_refuses_a_file_that_changed_since_the_checkpoint() {
    let dir = workspace_with_source("checkpoint-restore-drift");
    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "create-checkpoint",
            "--name",
            "cp1",
            "core.lisp",
        ])
        .assert()
        .success();

    let hand_edited = format!("{ORIGINAL};; a later, untracked edit\n");
    fs::write(dir.join("core.lisp"), &hand_edited).expect("simulate a manual edit");

    paredit()
        .current_dir(&dir)
        .args(["refactor", "restore-checkpoint", "--name", "cp1", "--write"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "refactor restore-checkpoint refused",
        ));

    // The refusal must not have touched the file.
    assert_eq!(read(&dir, "core.lisp"), hand_edited);
}

#[test]
fn restore_of_an_unknown_checkpoint_names_the_problem() {
    let dir = workspace_with_source("checkpoint-restore-unknown");
    paredit()
        .current_dir(&dir)
        .args(["refactor", "restore-checkpoint", "--name", "does-not-exist"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("no checkpoint named"));
}

#[test]
fn delete_checkpoint_removes_it_from_the_registry() {
    let dir = workspace_with_source("checkpoint-delete");
    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "create-checkpoint",
            "--name",
            "cp1",
            "core.lisp",
        ])
        .assert()
        .success();

    paredit()
        .current_dir(&dir)
        .args(["refactor", "delete-checkpoint", "--name", "cp1"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"deleted\": true"));

    assert!(!dir.join(".paredit/checkpoints/cp1.json").exists());

    paredit()
        .current_dir(&dir)
        .args(["refactor", "delete-checkpoint", "--name", "cp1"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("no checkpoint named"));
}

#[test]
fn the_checkpoints_directory_can_be_overridden() {
    let dir = workspace_with_source("checkpoint-dir-override");
    paredit()
        .current_dir(&dir)
        .args([
            "refactor",
            "create-checkpoint",
            "--name",
            "cp1",
            "--checkpoints-dir",
            "custom-checkpoints",
            "core.lisp",
        ])
        .assert()
        .success();

    assert!(dir.join("custom-checkpoints/cp1.json").is_file());
    assert!(!dir.join(".paredit/checkpoints/cp1.json").exists());
}
