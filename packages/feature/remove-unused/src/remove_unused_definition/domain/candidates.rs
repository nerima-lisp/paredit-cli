use crate::error::{AnalysisWorkerError, RemoveUnusedError, RemoveUnusedResult};

use crate::remove_unused_definition::domain::types::{
    RemoveUnusedDefinitionInputFile, UnusedDefinitionDefinition,
};
use paredit_core_semantics::definition_reference::{
    CallableReferenceIndex, QuotedReferenceIndex, ValueReferenceIndex, ValueReferenceTargets,
    WorkspaceReferenceIndex, collect_package_form_spans,
};
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::SymbolName;

#[derive(Debug)]
pub struct UnusedDefinitionItem {
    pub definition: UnusedDefinitionDefinition,
    pub references: Vec<DefinitionReference>,
}

#[derive(Debug)]
pub struct UnusedDefinitionFile {
    pub definitions: Vec<UnusedDefinitionItem>,
}

#[derive(Debug)]
pub struct DefinitionReference;

pub fn collect_unused_definition_candidates(
    files: &[RemoveUnusedDefinitionInputFile],
) -> RemoveUnusedResult<Vec<UnusedDefinitionFile>> {
    for file in files {
        if file.dialect == Dialect::Unknown {
            return Err(RemoveUnusedError::UnsupportedDialect {
                operation: "remove-unused-definition",
                dialect: format!("unknown: {}", file.path.display()),
            });
        }
    }

    let symbols: Vec<SymbolName> = files
        .iter()
        .flat_map(|file| &file.definitions)
        .filter_map(|definition| definition.name.as_ref())
        .filter_map(|name| SymbolName::new(name.clone()).ok())
        .collect();
    let targets =
        ValueReferenceTargets::for_dialects(files.iter().map(|file| file.dialect), &symbols);
    let mut references = WorkspaceReferenceIndex::default();
    for (index, file) in files.iter().enumerate() {
        if !file.parsed.matches(&file.text, file.dialect) {
            return Err(RemoveUnusedError::SnapshotMismatch {
                path: file.path.display().to_string(),
            });
        }
        let tree = file
            .parsed
            .tree()
            .map_err(|source| RemoveUnusedError::ParseFailed {
                path: file.path.display().to_string(),
                source: source.clone(),
            })?;
        let view = tree.root_view();
        let mut package_form_spans = Vec::new();
        collect_package_form_spans(file.dialect, &view, &mut package_form_spans);
        let targets = targets
            .iter()
            .find(|targets| targets.dialect() == file.dialect)
            .expect("targets exist for every input dialect");
        let values = ValueReferenceIndex::new(&view, &file.text, targets);
        let callable = CallableReferenceIndex::new(file.dialect, &view);
        let quoted = QuotedReferenceIndex::new(file.dialect, &view);
        references.add_file(index, &values, &callable, &quoted, &package_form_spans);
    }

    // `--jobs` governs this fan-out.
    let worker_count = paredit_core_safety::limits::effective_jobs_or_available()
        .get()
        .clamp(1, files.len().max(1));
    let mut ordered: Vec<Option<RemoveUnusedResult<UnusedDefinitionFile>>> =
        (0..files.len()).map(|_| None).collect();
    std::thread::scope(|scope| -> RemoveUnusedResult<()> {
        let references = &references;
        let handles: Vec<_> = (0..worker_count)
            .map(|worker| {
                scope.spawn(move || {
                    files
                        .iter()
                        .enumerate()
                        .skip(worker)
                        .step_by(worker_count)
                        .map(|(file_index, file)| {
                            (
                                file_index,
                                file_unused_definition_candidates(references, file_index, file),
                            )
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for handle in handles {
            for (file_index, report) in handle
                .join()
                .map_err(|_| AnalysisWorkerError::CandidateWorkerPanicked)?
            {
                ordered[file_index] = Some(report);
            }
        }
        Ok(())
    })?;
    ordered.into_iter().flatten().collect()
}

fn file_unused_definition_candidates(
    references: &WorkspaceReferenceIndex,
    file_index: usize,
    file: &RemoveUnusedDefinitionInputFile,
) -> RemoveUnusedResult<UnusedDefinitionFile> {
    let named_definitions = file
        .definitions
        .iter()
        .filter_map(|definition| {
            let name = definition.name.as_ref()?;
            Some((definition, name))
        })
        .filter_map(|(definition, name)| match SymbolName::new(name.clone()) {
            Ok(symbol) => Some(Ok((definition, symbol))),
            Err(_) if !definition.category.is_bulk_removable() => None,
            Err(source) => Some(Err(RemoveUnusedError::InvalidSymbol {
                operation: "remove-unused-definition",
                name: name.clone(),
                path: file.path.display().to_string(),
                source,
            })),
        })
        .collect::<RemoveUnusedResult<Vec<_>>>()?;

    let definitions = named_definitions
        .into_iter()
        .map(|(definition, symbol)| {
            let references = references
                .references(&symbol)
                .filter(|reference| {
                    !(reference.file_index == file_index
                        && definition.span.contains_span(reference.span))
                })
                .map(|_| DefinitionReference)
                .collect();

            UnusedDefinitionItem {
                definition: definition.clone(),
                references,
            }
        })
        .collect();

    Ok(UnusedDefinitionFile { definitions })
}
