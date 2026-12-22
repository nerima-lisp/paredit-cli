use super::assert_extract_function_inference;

#[test]
fn cli_infers_extract_function_params() {
    assert_extract_function_inference(
        &[
            "--dialect",
            "common-lisp",
            "--path",
            "0.3",
            "--name",
            "area-with-margin",
            "--infer-params",
            "--output",
            "json",
        ],
        "(defun render (width height margin) (+ (* width height) margin))",
        &["width", "height", "margin"],
        &["width", "height", "margin"],
        "(area-with-margin width height margin)",
        Some("(defun area-with-margin (width height margin) (+ (* width height) margin))"),
    );
}

#[test]
fn cli_infers_extract_function_params_without_call_heads_or_literals() {
    assert_extract_function_inference(
        &[
            "--dialect",
            "common-lisp",
            "--path",
            "0.3",
            "--name",
            "measure",
            "--infer-params",
            "--output",
            "json",
        ],
        "(defun render (width) (+ width 1 :px nil))",
        &["width"],
        &["width"],
        "(measure width)",
        Some("(defun measure (width) (+ width 1 :px nil))"),
    );
}

#[test]
fn cli_excludes_quoted_literals_from_inferred_parameters() {
    assert_extract_function_inference(
        &[
            "--dialect",
            "common-lisp",
            "--path",
            "0",
            "--name",
            "helper",
            "--infer-params",
            "--output",
            "json",
        ],
        "(+ x 42 'foo \"text\")",
        &["x"],
        &["x"],
        "(helper x)",
        Some("(defun helper (x) (+ x 42 'foo \\\"text\\\"))"),
    );
}

#[test]
fn cli_allows_quoted_assignment_as_data() {
    assert_extract_function_inference(
        &[
            "--dialect",
            "common-lisp",
            "--path",
            "0",
            "--name",
            "helper",
            "--infer-params",
            "--output",
            "json",
        ],
        "(list x '(setf x 3))",
        &["x"],
        &["x"],
        "(helper x)",
        Some("(defun helper (x) (list x '(setf x 3)))"),
    );
}

#[test]
fn cli_infers_a_scheme_function_parameter() {
    assert_extract_function_inference(
        &[
            "--dialect",
            "scheme",
            "--path",
            "0",
            "--name",
            "helper",
            "--infer-params",
            "--output",
            "json",
        ],
        "(f x 42)",
        &["f", "x"],
        &["f", "x"],
        "(helper f x)",
        Some("(define (helper f x) (f x 42))"),
    );
}

#[test]
fn cli_does_not_infer_common_lisp_function_literals() {
    assert_extract_function_inference(
        &[
            "--dialect",
            "common-lisp",
            "--path",
            "0.3",
            "--name",
            "deduplicate",
            "--infer-params",
            "--output",
            "json",
        ],
        "(defun render (values) (remove-duplicates values :test #'eq))",
        &["values"],
        &["values"],
        "(deduplicate values)",
        Some("(defun deduplicate (values) (remove-duplicates values :test #'eq))"),
    );
}

#[test]
fn cli_infers_extract_function_params_without_local_let_bindings() {
    assert_extract_function_inference(
        &[
            "--dialect",
            "common-lisp",
            "--path",
            "0.3",
            "--name",
            "compute",
            "--infer-params",
            "--output",
            "json",
        ],
        "(defun render (y z) (let ((x y)) (+ x z)))",
        &["y", "z"],
        &["y", "z"],
        "(compute y z)",
        Some("(defun compute (y z) (let ((x y)) (+ x z)))"),
    );
}

#[test]
fn cli_infers_extract_function_params_without_emacs_lisp_local_let_bindings() {
    assert_extract_function_inference(
        &[
            "--dialect",
            "emacs-lisp",
            "--path",
            "0.3",
            "--name",
            "compute",
            "--infer-params",
            "--output",
            "json",
        ],
        "(defun render (y z) (let ((x y)) (+ x z)))",
        &["y", "z"],
        &["y", "z"],
        "(compute y z)",
        None,
    );
}

#[test]
fn cli_infers_extract_function_params_without_sequential_let_bindings() {
    assert_extract_function_inference(
        &[
            "--dialect",
            "common-lisp",
            "--path",
            "0.3",
            "--name",
            "compute",
            "--infer-params",
            "--output",
            "json",
        ],
        "(defun render (y) (let* ((x y) (z (+ x 1))) (+ z y)))",
        &["y"],
        &["y"],
        "(compute y)",
        Some("(defun compute (y) (let* ((x y) (z (+ x 1))) (+ z y)))"),
    );
}
