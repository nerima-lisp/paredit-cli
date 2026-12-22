use super::*;

#[test]
fn cli_rejects_extract_function_write_without_file() {
    let mut cmd = paredit();
    cmd.args([
        "refactor",
        "extract-function",
        "--path",
        "0.3",
        "--name",
        "compute-sum",
        "--write",
    ])
    .write_stdin("(defun render () (+ 1 2))")
    .assert()
    .failure()
    .stderr(predicate::str::contains("--write requires --file"));
}

#[test]
fn cli_rejects_free_assignment_and_nonlocal_return() {
    for input in [
        "(setf x 3)",
        "(setf (car x) 3)",
        "(remf plist :a)",
        "(return-from outer x)",
    ] {
        paredit()
            .args([
                "refactor",
                "extract-function",
                "--dialect",
                "common-lisp",
                "--path",
                "0",
                "--name",
                "helper",
                "--infer-params",
            ])
            .write_stdin(input)
            .assert()
            .failure();
    }
}
