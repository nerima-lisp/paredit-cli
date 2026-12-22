use paredit_core_cli::CliResult;

use super::args::RemoveUnusedDefinitionsArgs;
use super::render::print_remove_unused_definitions_plan;
use crate::definition_report::usecase::{DefinitionReportItem, collect_definition_forms};
use crate::remove_unused_definition::domain::{
    RemoveUnusedDefinitionInputFile, RemoveUnusedDefinitionsRequest, UnusedDefinitionDefinition,
    plan_remove_unused_definitions,
};
use paredit_core_cli::shared::{analyze_files_ordered_bounded, write_files_with_rollback};
use paredit_feature_package::package_report::usecase::build_package_report;

pub fn remove_unused_definitions(args: RemoveUnusedDefinitionsArgs) -> CliResult<()> {
    let parsed =
        analyze_files_ordered_bounded(&args.files, args.dialect, |file, dialect, tree, input| {
            let (package, definitions) = collect_definition_forms(tree, dialect)?;
            let package_report = build_package_report(tree, dialect).map_err(|source| {
                paredit_feature_package::error::PackageCommandError::Inspect {
                    path: file.display().to_string(),
                    source,
                }
            })?;
            let input_file = RemoveUnusedDefinitionInputFile {
                path: file.to_path_buf(),
                dialect,
                package,
                definitions: definitions
                    .iter()
                    .map(to_unused_definition_definition)
                    .collect(),
                text: input.text.clone(),
                parsed: paredit_core_syntax::sexpr::ParsedSnapshot::from_tree(tree.clone()),
            };
            Ok::<_, paredit_core_cli::error::CliError>((input_file, package_report.defpackages))
        });
    let mut input_files = Vec::with_capacity(parsed.len());
    let mut package_definitions = Vec::new();
    for result in parsed {
        let (file, packages) = result?;
        input_files.push(file);
        package_definitions.extend(packages);
    }

    let plan = plan_remove_unused_definitions(RemoveUnusedDefinitionsRequest {
        files: input_files,
        package_definitions,
        include_protected: args.include_protected,
        include_exported: args.include_exported,
    })?;

    let written = args.write && plan.changed;
    if written {
        let mut written_files = Vec::new();
        for file in &plan.files {
            if file.changed {
                written_files.push((file.path.clone(), file.rewritten.clone(), file.dialect));
            }
        }
        write_files_with_rollback(written_files)?;
    }

    print_remove_unused_definitions_plan(&plan, written, args.output)
}

fn to_unused_definition_definition(
    definition: &DefinitionReportItem,
) -> UnusedDefinitionDefinition {
    UnusedDefinitionDefinition {
        path: definition.path.clone(),
        span: definition.span,
        head: definition.head.clone(),
        name: definition.name.clone(),
        category: definition.category,
        parameter_count: definition.parameter_count,
        body_form_count: definition.body_form_count,
        package: definition.package.clone(),
    }
}

#[cfg(test)]
mod parse_count_tests {
    use super::*;
    use paredit_core_syntax::{
        dialect::Dialect,
        sexpr::{SyntaxTree, measure_matching_parse_calls},
    };

    #[test]
    fn remove_unused_parses_each_input_once_across_workers() {
        let marker = "s4_02_remove_unused_parse_marker";
        let dir = std::env::temp_dir().join(format!("{marker}_{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let source = format!("; {marker}\n(print 1)\n");
        let files: Vec<_> = (0..8)
            .map(|i| {
                let path = dir.join(format!("{i}.lisp"));
                std::fs::write(&path, &source).unwrap();
                path
            })
            .collect();
        let run = |broken: bool| {
            measure_matching_parse_calls(marker, || {
                remove_unused_definitions(RemoveUnusedDefinitionsArgs {
                    files: files.clone(),
                    dialect: None,
                    include_protected: false,
                    include_exported: false,
                    write: false,
                    output: paredit_core_cli::args::OutputFormat::Json,
                })
                .unwrap();
                if broken {
                    for _ in &files {
                        SyntaxTree::parse_with_dialect(&source, Dialect::CommonLisp).unwrap();
                    }
                }
            })
            .1
        };
        let once = |count| count == files.len();
        assert!(once(run(false)));
        assert!(!once(run(true)));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
