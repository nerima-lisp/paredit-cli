use std::fs;
use std::path::Path as FsPath;

use paredit_core_cli::CliResult;

use paredit_feature_form_transform::split_file::usecase::{
    SplitFileDestination, SplitFileRequest, plan_split_file,
};

use super::args::SplitFileArgs;
use super::render::split_file::print_split_file_plan;
use super::shared::same_file_path;
use paredit_core_cli::shared::{
    detect_dialect, read_file_or_empty, read_input_and_dialect, write_files_with_rollback,
};

pub fn split_file(args: SplitFileArgs) -> CliResult<()> {
    if same_file_path(&args.from_file, &args.to_file) {
        return Err(paredit_core_cli::error::FeatureRefusal::message(
            paredit_core_cli::diagnosis::ErrorCode::ArgumentFlagCombination,
            "--from-file and --to-file must refer to different files",
        )
        .into());
    }

    let (from_input, from_dialect) =
        read_input_and_dialect(Some(args.from_file.clone()), args.dialect)?;
    let (to_input, to_file_existed) = read_file_or_empty(&args.to_file)?;
    let to_parent_existed = args
        .to_file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(FsPath::exists)
        .unwrap_or(true);
    let to_dialect = detect_dialect(&to_input, args.dialect);

    let plan = plan_split_file(SplitFileRequest {
        from_file: args.from_file.clone(),
        to_file: args.to_file.clone(),
        from_input: &from_input.text,
        to_input: &to_input.text,
        from_dialect,
        to_dialect,
        paths: args.paths,
        names: args.names,
        categories: args.categories,
        destination: SplitFileDestination::observe(to_file_existed, to_parent_existed),
        write: args.write,
    })?;

    if plan.written {
        if let Some(parent) = args
            .to_file
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent).map_err(|source| {
                crate::error::DefinitionMovementError::CreateDirectory {
                    path: parent.display().to_string(),
                    source,
                }
            })?;
        }
        write_files_with_rollback([
            (
                args.from_file.clone(),
                plan.from_rewritten.clone(),
                from_dialect,
            ),
            (args.to_file.clone(), plan.to_rewritten.clone(), to_dialect),
        ])?;
    }

    print_split_file_plan(&plan, args.output)
}
