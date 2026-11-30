use super::super::super::types::preview::RefactorPreview;
use crate::refactor::usecase::execute::RefactorWriteRefusal;
use paredit_core_cli::CliResult;
use paredit_core_cli::shared::write_files_with_rollback;

pub fn write_refactor_preview(preview: &mut RefactorPreview) -> CliResult<()> {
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

    let mut written_files = Vec::with_capacity(write_plan.writable_indexes().len());
    for index in write_plan.writable_indexes().iter().copied() {
        let file = &preview.files[index];
        written_files.push((file.path.clone(), file.rewritten.clone(), file.dialect));
    }
    write_files_with_rollback(written_files)?;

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
