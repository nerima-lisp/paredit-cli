use super::*;
use paredit_core_syntax::definition::DefinitionCategory;
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::ByteOffset;
use paredit_core_syntax::sexpr::ByteSpan;
use std::path::PathBuf;

#[test]
fn rejects_source_changed_after_parsing() {
    let mut file = file_with_text(
        PathBuf::from("changed.lisp"),
        "(defun f () nil)",
        Vec::new(),
    );
    file.text = "(defun g () nil)".to_owned();
    assert!(matches!(
        super::super::candidates::collect_unused_definition_candidates(&[file]),
        Err(RemoveUnusedError::SnapshotMismatch { .. })
    ));
}

#[test]
fn rejects_parse_error_from_another_source() {
    let mut file = file_with_text(
        PathBuf::from("changed.lisp"),
        "(defun f () nil)",
        Vec::new(),
    );
    file.parsed = paredit_core_syntax::sexpr::ParsedSnapshot::parse("(broken", file.dialect);
    assert!(matches!(
        super::super::candidates::collect_unused_definition_candidates(&[file]),
        Err(RemoveUnusedError::SnapshotMismatch { .. })
    ));
}

#[test]
fn rejects_unparseable_input_files_instead_of_panicking() {
    let request = RemoveUnusedDefinitionsRequest {
        files: vec![RemoveUnusedDefinitionInputFile {
            path: PathBuf::from("broken.lisp"),
            dialect: Dialect::CommonLisp,
            package: Some("app".to_owned()),
            definitions: Vec::new(),
            text: "(defun broken ()".to_owned(),
            parsed: paredit_core_syntax::sexpr::ParsedSnapshot::parse(
                "(defun broken ()",
                Dialect::CommonLisp,
            ),
        }],
        package_definitions: Vec::new(),
        include_protected: false,
        include_exported: false,
    };

    let error = plan_remove_unused_definitions(request).expect_err("invalid input must fail");

    assert!(
        error.to_string().contains("failed to parse broken.lisp"),
        "unexpected error: {error:#}"
    );
}

#[test]
fn rejects_unknown_dialect_before_parsing_any_file() {
    let request = RemoveUnusedDefinitionsRequest {
        files: vec![
            RemoveUnusedDefinitionInputFile {
                path: PathBuf::from("broken.lisp"),
                dialect: Dialect::CommonLisp,
                package: Some("app".to_owned()),
                definitions: Vec::new(),
                text: "(defun broken ()".to_owned(),
                parsed: paredit_core_syntax::sexpr::ParsedSnapshot::parse(
                    "(defun broken ()",
                    Dialect::CommonLisp,
                ),
            },
            RemoveUnusedDefinitionInputFile {
                path: PathBuf::from("unknown.lisp"),
                dialect: Dialect::Unknown,
                package: None,
                definitions: Vec::new(),
                text: "()".to_owned(),
                parsed: paredit_core_syntax::sexpr::ParsedSnapshot::parse("()", Dialect::Unknown),
            },
        ],
        package_definitions: Vec::new(),
        include_protected: false,
        include_exported: false,
    };

    let error = plan_remove_unused_definitions(request).expect_err("invalid input must fail");

    assert_eq!(
        error.to_string(),
        "remove-unused-definition does not support dialect unknown: unknown.lisp"
    );
}

#[test]
fn rejects_invalid_definition_symbols_instead_of_panicking() {
    let text = "(in-package #:app)\n(defun still-valid () 1)\n";
    let request = RemoveUnusedDefinitionsRequest {
        files: vec![RemoveUnusedDefinitionInputFile {
            path: PathBuf::from("core.lisp"),
            dialect: Dialect::CommonLisp,
            package: Some("app".to_owned()),
            definitions: vec![UnusedDefinitionDefinition {
                path: "0".to_owned(),
                span: ByteSpan::new(ByteOffset::new(19), ByteOffset::new(41)),
                head: "defun".to_owned(),
                name: Some("not a symbol".to_owned()),
                category: DefinitionCategory::Function,
                parameter_count: Some(0),
                body_form_count: Some(1),
                package: Some("app".to_owned()),
            }],
            text: text.to_owned(),
            parsed: paredit_core_syntax::sexpr::ParsedSnapshot::parse(text, Dialect::CommonLisp),
        }],
        package_definitions: Vec::new(),
        include_protected: false,
        include_exported: false,
    };

    let error = plan_remove_unused_definitions(request).expect_err("invalid metadata must fail");

    assert!(
        error
            .to_string()
            .contains("remove-unused-definition found invalid symbol 'not a symbol' in core.lisp"),
        "unexpected error: {error:#}"
    );
}
