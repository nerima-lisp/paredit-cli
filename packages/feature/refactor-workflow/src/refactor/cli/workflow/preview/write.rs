use super::super::super::types::preview::RefactorPreview;
use crate::refactor::usecase::execute::RefactorWriteRefusal;
use paredit_core_cli::CliResult;
use paredit_core_cli::shared::{
    ExpectedWriteTarget, write_files_with_rollback, write_files_with_rollback_expected,
};

pub fn write_refactor_preview(
    preview: &mut RefactorPreview,
    expected: Option<&[ExpectedWriteTarget]>,
) -> CliResult<()> {
    let write_plan = preview.write_plan();

    if !write_plan.write_requested() {
        return Ok(());
    }

    if let Some(refusal) = write_plan.refusal() {
        match refusal {
            RefactorWriteRefusal::UnparsableOutputs { count } => return Err(paredit_core_cli::error::FeatureRefusal::message(
    paredit_core_cli::diagnosis::ErrorCode::RefusalRewriteDoesNotReparse,
    format!("refactor write refused because {count} rewritten output file(s) failed to parse"),
)
.into()),
        }
    }

    if let Some(expected) = expected {
        if expected.len() != preview.files.len() {
            return Err(paredit_core_cli::error::FeatureRefusal::message(
                paredit_core_cli::diagnosis::ErrorCode::GateFailed,
                "refactor snapshot does not match preview",
            )
            .into());
        }
        let written_files = write_plan
            .writable_indexes()
            .iter()
            .map(|&index| {
                let file = &preview.files[index];
                (
                    file.path.clone(),
                    file.rewritten.clone(),
                    expected[index],
                    file.dialect,
                )
            })
            .collect::<Vec<_>>();
        write_files_with_rollback_expected(written_files)?;
    } else {
        let written_files = write_plan
            .writable_indexes()
            .iter()
            .map(|&index| {
                let file = &preview.files[index];
                (file.path.clone(), file.rewritten.clone(), file.dialect)
            })
            .collect::<Vec<_>>();
        write_files_with_rollback(written_files)?;
    }

    for index in write_plan.writable_indexes().iter().copied() {
        if let Some(file) = preview.files.get_mut(index) {
            file.written = true;
        }
    }
    preview
        .summary
        .set_written_file_count(preview.files.iter().filter(|file| file.written).count())
        .map_err(|message| paredit_core_cli::ArgumentError::FlagCombination { message })?;

    Ok(())
}
