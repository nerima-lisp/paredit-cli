use super::*;

#[test]
fn cli_rename_at_macro_checks_value_bindings_before_writing() {
    for (input, offset) in [
        (
            "(defmacro foo (x) `(list ,x))\n(let ((foo 0)) (list foo (foo 1)))\n",
            10,
        ),
        (
            "(defun g () (macrolet ((foo (x) x)) (foo 1) (let ((foo 0)) (list foo (foo 2)))))\n",
            26,
        ),
    ] {
        let dir = fresh_temp_dir("rename-at-macro-value-binding");
        let file = dir.join("core.lisp");
        fs::write(&file, input).unwrap();
        let output = paredit()
            .args(["refactor", "rename-at", "--file"])
            .arg(&file)
            .args(["--at", &offset.to_string(), "--to", "bar", "--write"])
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.code(), Some(1), "{text}");
        assert!(text.contains("refusal.target-changed"), "{text}");
        assert_eq!(fs::read_to_string(&file).unwrap(), input);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn cli_rename_at_safe_macro_still_writes() {
    let dir = fresh_temp_dir("rename-at-safe-macro");
    let file = dir.join("core.lisp");
    fs::write(&file, "(defmacro foo (x) x)\n(foo 1)\n").unwrap();
    paredit()
        .args(["refactor", "rename-at", "--file"])
        .arg(&file)
        .args(["--at", "10", "--to", "bar", "--write"])
        .assert()
        .success();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "(defmacro bar (x) x)\n(bar 1)\n"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_rename_at_local_function_still_refuses_unsafe_other_uses() {
    for (suffix, code) in [
        (
            "(let ((foo 0)) (case y ((foo 1) (foo foo))))",
            "refusal.target-changed",
        ),
        ("(pkg:foo) #'pkg::foo", "input.shape-refused"),
    ] {
        let dir = fresh_temp_dir("rename-at-local-function-safety");
        let file = dir.join("source.lisp");
        let input = format!("(flet ((foo () 1)) (foo))\n{suffix}\n");
        fs::write(&file, &input).unwrap();
        let at = input.find("(foo))").unwrap() + 1;
        let output = paredit()
            .args(["refactor", "rename-at", "--file"])
            .arg(&file)
            .args(["--at", &at.to_string(), "--to", "bar", "--write"])
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.code(), Some(1), "{text}");
        assert!(text.contains(code), "{text}");
        assert_eq!(fs::read_to_string(&file).unwrap(), input);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn cli_function_write_paths_refuse_unsafe_inputs() {
    for (name, definition, other) in [
        (
            "total",
            "(defun total (x) x)\n",
            "(let ((total 0)) (case y ((total 1) (total total))))\n(total 1)\n",
        ),
        (
            "foo",
            "(in-package :ext-pkg)\n(defun foo (x) x)\n",
            "(let ((foo 10)) (list foo 'foo #:foo (ext-pkg:foo foo) #'ext-pkg::foo))\n",
        ),
    ] {
        let dir = fresh_temp_dir("function-write-path-safety");
        let def = dir.join("def.lisp");
        let source = dir.join("source.lisp");
        let combined = dir.join("combined.lisp");
        let manifest = dir.join("manifest.json");
        fs::write(&def, definition).unwrap();
        fs::write(&source, other).unwrap();
        let combined_text = format!("{definition}{other}");
        fs::write(&combined, &combined_text).unwrap();
        for operation in [
            "rename-function",
            "preview",
            "execute",
            "manifest",
            "rename-at",
        ] {
            let mut cmd = paredit();
            cmd.arg("refactor");
            if operation == "rename-at" {
                cmd.args(["rename-at", "--file"]).arg(&combined).args([
                    "--at",
                    &definition.find(name).unwrap().to_string(),
                    "--to",
                    "bar",
                    "--write",
                ]);
            } else {
                cmd.arg(if operation == "manifest" {
                    "preview"
                } else {
                    operation
                })
                .args(["--from", name, "--to", "bar"]);
                if operation == "preview" || operation == "manifest" {
                    cmd.args(["--mode", "function"]);
                }
                if operation == "manifest" {
                    cmd.arg("--manifest-out").arg(&manifest);
                } else {
                    cmd.arg("--write");
                }
                cmd.arg(&def).arg(&source);
            }
            let output = cmd.output().unwrap();
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(output.status.code(), Some(1), "{operation}: {text}");
            let code = if operation == "rename-at" && name == "foo" {
                "input.shape-refused"
            } else {
                "refusal.target-changed"
            };
            assert!(text.contains(code), "{operation}: {text}");
            assert_eq!(fs::read_to_string(&def).unwrap(), definition);
            assert_eq!(fs::read_to_string(&source).unwrap(), other);
            assert_eq!(fs::read_to_string(&combined).unwrap(), combined_text);
            assert!(!manifest.exists());
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn cli_apply_refuses_legacy_unsafe_function_manifest() {
    for input in [
        "(defun foo (x) x)\n(let ((foo 0)) (case y ((foo 1) (foo foo))))\n(foo 1)\n",
        "(defun foo (x) x)\n(let ((foo 10)) (list foo 'foo #:foo (ext-pkg:foo foo) #'ext-pkg::foo))\n",
    ] {
        let dir = fresh_temp_dir("legacy-unsafe-function-manifest");
        let source = dir.join("source.lisp");
        let manifest = dir.join("manifest.json");
        fs::write(&source, input).unwrap();
        let output = paredit()
            .args([
                "refactor",
                "preview",
                "--from",
                "foo",
                "--to",
                "bar",
                "--mode",
                "symbol",
                "--manifest-out",
            ])
            .arg(&manifest)
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        value["mode"] = serde_json::json!("function");
        fs::write(&manifest, serde_json::to_vec(&value).unwrap()).unwrap();
        for command in ["check", "apply"] {
            let mut cmd = paredit();
            cmd.args(["refactor", command, "--manifest"]).arg(&manifest);
            if command == "apply" {
                cmd.arg("--write");
            }
            let output = cmd.output().unwrap();
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(output.status.code(), Some(1), "{command}: {text}");
            assert!(text.contains("refusal.target-changed"), "{command}: {text}");
            assert_eq!(fs::read_to_string(&source).unwrap(), input);
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn cli_refuses_function_rename_of_default_struct_functions() {
    for (name, declaration) in [
        ("make-foo", "(defstruct foo x)"),
        ("foo-p", "(defstruct foo x)"),
        ("copy-foo", "(defstruct foo x)"),
        ("make-foo", "(defstruct (foo (:constructor)) x)"),
        ("foo-p", "(defstruct (foo (:predicate)) x)"),
        ("copy-foo", "(defstruct (foo (:copier)) x)"),
        ("s-x", "(defstruct s x)"),
        ("foox", "(defstruct (s (:conc-name foo)) x)"),
        ("foo", "(defstruct (s (:conc-name nil)) foo)"),
        ("x", "(defstruct (s (:conc-name)) x)"),
        ("foo-x", "(defstruct foo #:x)"),
        ("make-foo", "(defstruct pkg:foo x)"),
    ] {
        let dir = fresh_temp_dir("rename-struct-default");
        let file = dir.join("core.lisp");
        let input = format!("{declaration}\n(defun {name} () 1)\n({name})\n");
        fs::write(&file, &input).unwrap();
        for write in [false, true] {
            let mut command = paredit();
            command.args([
                "refactor",
                "rename-function",
                "--from",
                name,
                "--to",
                "bar",
                "--output",
                "json",
            ]);
            if write {
                command.arg("--write");
            }
            let output = command.arg(&file).output().unwrap();
            assert!(!output.status.success(), "{name}");
            let output_text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                output_text.contains("refusal.target-changed"),
                "{name}: {output_text}"
            );
            assert_eq!(fs::read_to_string(&file).unwrap(), input, "{name}");
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn cli_unsafe_function_rename_leaves_all_files_unchanged() {
    let dir = fresh_temp_dir("rename-type-multifile");
    let function = dir.join("function.lisp");
    let types = dir.join("types.lisp");
    let function_text = "(defun foo () 1)\n(foo)\n";
    let type_text = "(deftype foo () 'integer)\n(the (foo) x)\n";
    fs::write(&function, function_text).unwrap();
    fs::write(&types, type_text).unwrap();
    for write in [false, true] {
        let mut command = paredit();
        command.args([
            "refactor",
            "rename-function",
            "--from",
            "foo",
            "--to",
            "bar",
            "--output",
            "json",
        ]);
        if write {
            command.arg("--write");
        }
        let output = command.arg(&function).arg(&types).output().unwrap();
        assert!(!output.status.success());
        let output_text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output_text.contains("refusal.target-changed"),
            "{output_text}"
        );
        assert_eq!(fs::read_to_string(&function).unwrap(), function_text);
        assert_eq!(fs::read_to_string(&types).unwrap(), type_text);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_refuses_function_rename_in_type_clause_and_generated_name_positions() {
    for (name, input) in [
        (
            "check-type",
            "(deftype foo () 'integer)\n(defun foo () 1)\n(defun use (x) (check-type x (foo)) x)\n",
        ),
        (
            "handler-bind",
            "(define-condition foo (error) ())\n(defun foo () 1)\n(defun use () (handler-bind ((foo #'identity)) 1))\n",
        ),
        (
            "declare-values",
            "(deftype foo () 'integer)\n(defun foo () 1)\n(defun use (x) (declare (values (foo))) x)\n",
        ),
        (
            "condition-slot-type",
            "(deftype foo () 'integer)\n(define-condition c (error) ((x :type (foo))))\n(defun foo () 1)\n",
        ),
        (
            "loop-of-type",
            "(deftype foo () 'integer)\n(defun foo () 1)\n(loop for x of-type (foo) collect x)\n",
        ),
        (
            "superclass",
            "(defclass foo () ())\n(defun foo () 1)\n(defclass sub (foo) ())\n",
        ),
        (
            "quoted-function-definition",
            "(deftype foo () 'integer)\n'(defun foo () 1)\n(foo)\n",
        ),
        (
            "read-time-definition",
            "#.(progn (deftype foo () 'integer) nil)\n(defun foo () 1)\n(the (foo) x)\n",
        ),
        (
            "read-time-reference",
            "(deftype foo () 'integer)\n(defun foo () 1)\n#.(foo)\n(foo)\n",
        ),
        (
            "funcall-designator",
            "(deftype foo () 'integer)\n(defun foo () 1)\n(foo)\n(funcall 'foo)\n",
        ),
        (
            "apply-designator",
            "(deftype foo () 'integer)\n(defun foo () 1)\n(foo)\n(apply 'foo nil)\n",
        ),
        (
            "mapcar-designator",
            "(deftype foo () 'integer)\n(defun foo () 1)\n(foo)\n(mapcar 'foo '(1))\n",
        ),
        (
            "quasiquote-designator",
            "(deftype foo () 'integer)\n(defun foo (x) x)\n(foo 1)\n(mapcar `foo '(1))\n",
        ),
        (
            "long-quasiquote-designator",
            "(deftype foo () 'integer)\n(defun foo (x) x)\n(foo 1)\n(mapcar (quasiquote foo) '(1))\n",
        ),
        (
            "macro-quoted-designator",
            "(deftype foo () 'integer)\n(defun foo () 1)\n(foo)\n(use-function 'foo)\n",
        ),
        (
            "declaration",
            "(deftype foo () 'integer)\n(defun foo () 1)\n(defun use (x) (declare (type (foo) x)) x)\n",
        ),
        (
            "the",
            "(deftype foo () 'integer)\n(defun foo () 1)\n(the (foo) x)\n",
        ),
        (
            "typecase",
            "(deftype foo () 'integer)\n(defun foo () 1)\n(typecase x ((foo) 1))\n",
        ),
        (
            "etypecase",
            "(deftype foo () 'integer)\n(defun foo () 1)\n(etypecase x (foo 1))\n",
        ),
        (
            "handler",
            "(define-condition foo (error) ())\n(defun foo () 1)\n(handler-case 1 (foo (e) e))\n",
        ),
        (
            "restart",
            "(define-condition foo (error) ())\n(defun foo () 1)\n(restart-case 1 (foo () 1))\n",
        ),
        (
            "constructor",
            "(defstruct s (:constructor foo))\n(defun foo () 1)\n(foo)\n",
        ),
        (
            "nested-constructor",
            "(defstruct (s (:constructor foo)) x)\n(defun foo () 1)\n(foo)\n",
        ),
        (
            "qualified-constructor",
            "(in-package :pkg)\n(defstruct (s (:constructor pkg::foo)))\n(defun foo () 1)\n(foo)\n",
        ),
        (
            "predicate",
            "(defstruct s (:predicate foo))\n(defun foo () 1)\n(foo)\n",
        ),
        (
            "copier",
            "(defstruct s (:copier foo))\n(defun foo () 1)\n(foo)\n",
        ),
        (
            "accessor",
            "(defun foo () 1)\n(defclass c () ((x :accessor foo)))\n(foo c)\n",
        ),
        (
            "reader",
            "(defun foo () 1)\n(defclass c () ((x :reader foo)))\n(foo c)\n",
        ),
        (
            "qualified-reader",
            "(in-package :pkg)\n(defun foo () 1)\n(defclass c () ((x :reader pkg::foo)))\n(foo c)\n",
        ),
        (
            "writer",
            "(defun foo () 1)\n(defclass c () ((x :writer (setf foo))))\n(foo c)\n",
        ),
    ] {
        let dir = fresh_temp_dir(name);
        let file = dir.join("core.lisp");
        fs::write(&file, input).unwrap();
        for write in [false, true] {
            let mut command = paredit();
            command.args([
                "refactor",
                "rename-function",
                "--from",
                "foo",
                "--to",
                "bar",
                "--output",
                "json",
            ]);
            if write {
                command.arg("--write");
            }
            let output = command.arg(&file).output().unwrap();
            assert!(
                !output.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&output.stdout)
            );
            let output_text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                output_text.contains("refusal.target-changed"),
                "{name}: {output_text}"
            );
            assert_eq!(fs::read_to_string(&file).unwrap(), input, "{name}");
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn cli_refuses_function_rename_with_type_in_another_file() {
    for (type_text, use_text) in [
        (
            "(deftype foo () 'integer)\n",
            "(defun foo () 1)\n(defun use (x) (check-type x (foo)) x)\n",
        ),
        (
            "(define-condition foo (error) ())\n",
            "(defun foo () 1)\n(handler-bind ((foo #'identity)) 1)\n",
        ),
        ("(defclass foo () ())\n", "(defun foo () 1)\n(foo)\n"),
    ] {
        let dir = fresh_temp_dir("rename-split-type-definition");
        let types = dir.join("types.lisp");
        let usage = dir.join("use.lisp");
        fs::write(&types, type_text).unwrap();
        fs::write(&usage, use_text).unwrap();
        for write in [false, true] {
            let mut command = paredit();
            command.args([
                "refactor",
                "rename-function",
                "--from",
                "foo",
                "--to",
                "bar",
                "--output",
                "json",
            ]);
            if write {
                command.arg("--write");
            }
            let output = command.arg(&types).arg(&usage).output().unwrap();
            assert!(!output.status.success());
            let message = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(message.contains("refusal.target-changed"), "{message}");
            assert_eq!(fs::read_to_string(&types).unwrap(), type_text);
            assert_eq!(fs::read_to_string(&usage).unwrap(), use_text);
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn cli_function_rename_updates_defstruct_print_function_calls() {
    for declaration in [
        "(defstruct s (:print-function (lambda (x s d) (declare (ignore s d)) (foo x))))",
        "(defstruct (s (:print-function (lambda (x s d) (declare (ignore s d)) (foo x)))))",
    ] {
        let dir = fresh_temp_dir("rename-struct-print");
        let file = dir.join("core.lisp");
        let input = format!("{declaration}\n(defun foo (x) x)\n");
        let expected = input
            .replace("(foo x)", "(bar x)")
            .replace("(defun foo", "(defun bar");
        fs::write(&file, &input).unwrap();
        for write in [false, true] {
            let mut command = paredit();
            command.args([
                "refactor",
                "rename-function",
                "--from",
                "foo",
                "--to",
                "bar",
                "--output",
                "json",
            ]);
            if write {
                command.arg("--write");
            }
            let output = command.arg(&file).output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(report["files"][0]["rewritten"], expected);
            assert_eq!(
                fs::read_to_string(&file).unwrap(),
                if write {
                    expected.as_str()
                } else {
                    input.as_str()
                }
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn cli_refuses_unsafe_function_renames_without_writing() {
    for (name, input) in [
        (
            "qualified",
            "(in-package :ext-pkg)\n(defun foo (x) x)\n(ext-pkg:foo 1)\n",
        ),
        (
            "binding",
            "(defun foo (x) x)\n(let ((foo 10)) (list foo (foo foo)))\n",
        ),
        (
            "slot",
            "(defun foo () 1)\n(defclass c () ((foo :initform 2)))\n(foo)\n",
        ),
        (
            "nested-slot",
            "(defun foo () 1)\n(progn (defstruct point (foo 1)))\n(foo)\n",
        ),
        (
            "slot-type",
            "(defun foo () 1)\n(defstruct item (slot nil :type (foo)))\n(foo)\n",
        ),
    ] {
        let dir = fresh_temp_dir(name);
        let file = dir.join("core.lisp");
        fs::write(&file, input).unwrap();
        for write in [false, true] {
            let mut cmd = paredit();
            cmd.args([
                "refactor",
                "rename-function",
                "--from",
                "foo",
                "--to",
                "bar",
                "--output",
                "json",
            ]);
            if write {
                cmd.arg("--write");
            }
            let output = cmd.arg(&file).output().unwrap();
            assert!(!output.status.success());
            let error = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(error.contains("refusal.target-changed"), "{error}");
            assert_eq!(fs::read_to_string(&file).unwrap(), input);
        }
    }
}

#[test]
fn cli_function_rename_preserves_other_namespaces_and_uninterned_symbols() {
    for declaration in [
        "(defvar foo 1)",
        "(defparameter foo 1)",
        "(defclass foo () ())",
        "(defstruct foo a b)",
    ] {
        let dir = fresh_temp_dir("rename-function-other-namespaces");
        let file = dir.join("core.lisp");
        let input = format!("{declaration}\n(defun foo () foo)\n(foo)\n(#:foo 1)\n");
        let expected = format!("{declaration}\n(defun bar () foo)\n(bar)\n(#:foo 1)\n");
        fs::write(&file, &input).unwrap();
        for write in [false, true] {
            let mut cmd = paredit();
            cmd.args([
                "refactor",
                "rename-function",
                "--from",
                "foo",
                "--to",
                "bar",
                "--output",
                "json",
            ]);
            if write {
                cmd.arg("--write");
            }
            let output = cmd.arg(&file).output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(report["files"][0]["rewritten"], expected);
            assert_eq!(
                fs::read_to_string(&file).unwrap(),
                if write {
                    expected.as_str()
                } else {
                    input.as_str()
                }
            );
        }
    }
}

#[test]
fn cli_function_rename_updates_non_callable_initializers() {
    let dir = fresh_temp_dir("rename-function-initializer");
    let file = dir.join("core.lisp");
    fs::write(&file, "(defun foo () 1)\n(defvar x (foo))\n").unwrap();
    let output = paredit()
        .args([
            "refactor",
            "rename-function",
            "--from",
            "foo",
            "--to",
            "bar",
            "--output",
            "json",
        ])
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report["files"][0]["rewritten"],
        "(defun bar () 1)\n(defvar x (bar))\n"
    );
}

#[test]
fn cli_function_rename_ignores_quoted_definitions_and_ordinary_type_calls() {
    for input in [
        "(defun foo () 1)\n'(defstruct s (:constructor foo))\n(foo)\n",
        "(defun foo () 1)\n(quote (defclass c () ((x :accessor foo))))\n(foo)\n",
        "(defun foo () 1)\n(defun type (x) x)\n(defun use () (type (foo)))\n",
    ] {
        let dir = fresh_temp_dir("rename-quoted-type-data");
        let file = dir.join("case.lisp");
        fs::write(&file, input).unwrap();
        for write in [false, true] {
            let mut command = paredit();
            command.args([
                "refactor",
                "rename-function",
                "--from",
                "foo",
                "--to",
                "bar",
                "--output",
                "json",
            ]);
            if write {
                command.arg("--write");
            }
            let output = command.arg(&file).output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            let rewritten = report["files"][0]["rewritten"].as_str().unwrap();
            assert!(rewritten.contains("(defun bar () 1)"));
            if input.contains("defstruct") {
                assert!(rewritten.contains("'(defstruct s (:constructor foo))"));
            }
            if input.contains("defclass") {
                assert!(rewritten.contains("(quote (defclass c () ((x :accessor foo))))"));
            }
            if input.contains("(type (foo))") {
                assert!(rewritten.contains("(type (bar))"));
            }
            assert_eq!(
                fs::read_to_string(&file).unwrap(),
                if write { rewritten } else { input }
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn cli_rolls_back_function_rename_when_later_file_write_fails() {
    assert_rollback_on_write_failure();
}

#[test]
fn cli_rejects_function_rename_without_matching_definition() {
    let dir = fresh_temp_dir("rename-function-missing-definition");
    let lisp_file = dir.join("core.lisp");
    fs::write(&lisp_file, "(old-name 1)\n").expect("write lisp fixture");

    let output = run_rename_function(
        "old-name",
        "new-name",
        None,
        true,
        std::slice::from_ref(&lisp_file),
    );
    assert!(
        !output.status.success(),
        "rename-function unexpectedly succeeded"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("rename-function requires at least one matching callable definition")
    );

    assert_eq!(
        fs::read_to_string(&lisp_file).expect("read unchanged missing-definition fixture"),
        "(old-name 1)\n"
    );
}

#[test]
fn cli_help_describes_rename_function_contract() {
    let mut cmd = paredit();
    cmd.arg("refactor").arg("rename-function")
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Plan or apply a Common Lisp callable definition and callable-designator rename across explicit files",
        ))
        .stdout(predicate::str::contains(
            "including function, macro-function, compiler-macro-function, symbol-function, fdefinition, setf names, and definition forms such as define-method-combination",
        ))
        .stdout(predicate::str::contains("Usage:"))
        .stdout(predicate::str::contains("--from <FROM>"))
        .stdout(predicate::str::contains("--to <TO>"))
        .stdout(predicate::str::contains("--write"))
        .stdout(predicate::str::contains("--output <OUTPUT>"))
        .stdout(predicate::str::contains("<FILES>..."));
}
