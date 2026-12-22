use std::path::PathBuf;

use proptest::prelude::*;

use super::*;
use paredit_core_syntax::definition::DefinitionCategory;
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{ByteOffset, ByteSpan, SyntaxTree};
use paredit_feature_package::package_report::domain::PackageDefinitionReport;

mod basic;
mod policy;
mod property;
mod shadowing;
mod validation;

#[test]
fn candidate_construction_reuses_parsed_trees() {
    let (result, calls) = paredit_core_syntax::sexpr::measure_parse_calls(|| {
        let files: Vec<_> = (0..8)
            .map(|index| {
                file_with_text(
                    PathBuf::from(format!("{index}.lisp")),
                    "(defun f () nil)",
                    Vec::new(),
                )
            })
            .collect();
        super::candidates::collect_unused_definition_candidates(&files)
    });
    result.expect("candidates");
    let (_, broken_calls) = paredit_core_syntax::sexpr::measure_parse_calls(|| {
        for _ in 0..8 {
            for _ in 0..2 {
                SyntaxTree::parse_with_dialect("(defun f () nil)", Dialect::CommonLisp)
                    .expect("parse fixture");
            }
        }
    });
    let once_per_file = |count| count == 8;
    assert!(once_per_file(calls));
    assert!(!once_per_file(broken_calls));
    assert_eq!(broken_calls, 16);
}

fn file_with_definitions(
    text: &str,
    definitions: Vec<UnusedDefinitionDefinition>,
) -> RemoveUnusedDefinitionInputFile {
    file_with_text(PathBuf::from("core.lisp"), text, definitions)
}

fn file_with_text(
    path: PathBuf,
    text: &str,
    definitions: Vec<UnusedDefinitionDefinition>,
) -> RemoveUnusedDefinitionInputFile {
    file_with_dialect(path, Dialect::CommonLisp, Some("app"), text, definitions)
}

fn file_with_dialect(
    path: PathBuf,
    dialect: Dialect,
    package: Option<&str>,
    text: &str,
    definitions: Vec<UnusedDefinitionDefinition>,
) -> RemoveUnusedDefinitionInputFile {
    let tree = SyntaxTree::parse_with_dialect(text, dialect).expect("fixture must parse");
    RemoveUnusedDefinitionInputFile {
        path,
        dialect,
        package: package.map(str::to_owned),
        definitions,
        text: text.to_owned(),
        parsed: paredit_core_syntax::sexpr::ParsedSnapshot::from_tree(tree),
    }
}

fn definition(
    text: &str,
    form: &str,
    name: &str,
    category: DefinitionCategory,
) -> UnusedDefinitionDefinition {
    let start = text.find(form).expect("form must exist");
    UnusedDefinitionDefinition {
        path: "0".to_owned(),
        span: ByteSpan::new(ByteOffset::new(start), ByteOffset::new(start + form.len())),
        head: match category {
            DefinitionCategory::Test => "deftest",
            _ => "defun",
        }
        .to_owned(),
        name: Some(name.to_owned()),
        category,
        parameter_count: Some(0),
        body_form_count: Some(1),
        package: Some("app".to_owned()),
    }
}

fn request_for(
    text: &str,
    definitions: Vec<UnusedDefinitionDefinition>,
) -> RemoveUnusedDefinitionsRequest {
    RemoveUnusedDefinitionsRequest {
        files: vec![file_with_definitions(text, definitions)],
        package_definitions: Vec::new(),
        include_protected: false,
        include_exported: false,
    }
}

fn lisp_symbol_strategy() -> impl Strategy<Value = String> {
    "[a-z][a-z0-9-]{0,12}".prop_filter("avoid obvious generated edge names", |name| {
        !matches!(
            name.as_str(),
            "defun" | "in-package" | "lambda" | "nil" | "t"
        )
    })
}
