use paredit_core_cli::ArgumentError;
use paredit_core_cli::CommandResult;
use paredit_core_cli::diagnosis::ErrorCode;
use paredit_core_cli::error::FeatureRefusal;

use paredit_core_safety::journal::{UndoJournal, UndoJournalFile};

use crate::error::RefactorContext;
use crate::refactor::cli::manifest::root::read_refactor_manifest_source;
use crate::refactor::cli::types::root::RefactorRootGuard;
use crate::refactor_checkpoint::domain::{Checkpoint, now_unix, validate_checkpoint_name};
#[cfg(not(unix))]
use crate::refactor_checkpoint::store::write_checkpoint;
use crate::refactor_checkpoint::store::{
    checkpoints_dir, delete_checkpoint_file, list_checkpoint_names, read_checkpoint,
};

use super::args::{
    CreateCheckpointArgs, DeleteCheckpointArgs, ListCheckpointsArgs, RestoreCheckpointArgs,
};
use super::render::{
    print_create_checkpoint_result, print_delete_checkpoint_result, print_list_checkpoints_result,
    print_restore_checkpoint_result,
};
use super::types::{
    CheckpointRestoreFileResult, CheckpointRestoreResult, CheckpointRestoreSummary,
    CheckpointSummary, CreateCheckpointResult, DeleteCheckpointResult, ListCheckpointsResult,
};

/// Checks a checkpoint name, converting the domain-level rejection into the
/// usage-error shape every other argument problem in this CLI reaches as.
fn require_valid_name(name: &str) -> Result<(), paredit_core_cli::CliError> {
    validate_checkpoint_name(name).map_err(|error| {
        ArgumentError::FlagCombination {
            message: error.to_string(),
        }
        .into()
    })
}

/// Records the current content of `--files` as a named checkpoint.
///
/// Each file has an identity journal entry and a content snapshot.
pub fn create_checkpoint(args: CreateCheckpointArgs) -> CommandResult {
    require_valid_name(&args.name)?;

    let root_guard = args
        .root
        .as_deref()
        .map(RefactorRootGuard::new)
        .transpose()?;
    let dir = checkpoints_dir(args.store.checkpoints_dir.clone());
    #[cfg(unix)]
    let rooted_store = {
        paredit_core_cli::runtime::check_effect(
            paredit_core_safety::authority::CommandEffect::ArtifactWrite,
        )?;
        let (path, directory) = if let Some(guard) = &root_guard {
            guard.artifact_directory(&dir, true)?
        } else {
            let directory =
                if let Some(authority) = &paredit_core_safety::authority::current().root_guard {
                    authority.cache_directory(&dir, true).map_err(
                        paredit_core_cli::CliError::io("failed to open checkpoint directory"),
                    )?
                } else {
                    std::fs::create_dir_all(&dir).map_err(paredit_core_cli::CliError::io(
                        "failed to create checkpoint directory",
                    ))?;
                    std::sync::Arc::new(
                        cap_std::fs::Dir::open_ambient_dir(&dir, cap_std::ambient_authority())
                            .map_err(paredit_core_cli::CliError::io(
                                "failed to open checkpoint directory",
                            ))?,
                    )
                };
            let path = std::fs::canonicalize(&dir).map_err(paredit_core_cli::CliError::io(
                "failed to resolve checkpoint directory",
            ))?;
            (path, directory)
        };
        let existing =
            super::super::store::read_checkpoint_anchored(&directory, &path, &args.name)?;
        (path, directory, existing)
    };
    #[cfg(not(unix))]
    if root_guard.is_some() {
        return Err(FeatureRefusal::message(
            ErrorCode::RefusalWriteTarget,
            "rooted checkpoint stores are unavailable on this platform",
        )
        .into());
    }
    #[cfg(unix)]
    let replaced_existing = rooted_store.2.is_some();
    #[cfg(not(unix))]
    let replaced_existing = read_checkpoint(&dir, &args.name)?.is_some();
    if replaced_existing && !args.force {
        return Err(FeatureRefusal::message(
            ErrorCode::RefusalWriteTarget,
            format!(
                "checkpoint {:?} already exists; pass --force to replace it",
                args.name
            ),
        )
        .into());
    }

    let mut entries = Vec::with_capacity(args.files.len());
    let mut snapshots = Vec::with_capacity(args.files.len());
    let mut resolved_paths = Vec::with_capacity(args.files.len());
    for path in &args.files {
        let (resolved_path, text, _expected) =
            read_refactor_manifest_source(path, root_guard.as_ref()).map_err(
                RefactorContext::new(format!("failed to read {}", path.display())),
            )?;
        let dialect = paredit_core_cli::shared::detect_dialect(
            &paredit_core_cli::args::SourceInput {
                text: text.clone(),
                file: Some(resolved_path.clone()),
            },
            None,
        );
        let entry = UndoJournalFile::record(resolved_path.clone(), &text, &[], dialect).map_err(
            RefactorContext::new(format!("failed to checkpoint {}", resolved_path.display())),
        )?;
        resolved_paths.push(resolved_path);
        entries.push(entry);
        snapshots.push(text);
    }

    let created_at_unix = now_unix();
    let checkpoint = Checkpoint {
        name: args.name.clone(),
        created_at_unix,
        journal: UndoJournal::new("refactor create-checkpoint", entries),
        snapshots: Some(snapshots),
    };
    #[cfg(unix)]
    {
        let (path, directory, existing) = rooted_store;
        super::super::store::write_checkpoint_anchored(
            &path,
            directory,
            &checkpoint,
            existing.map(|(_, expected)| expected),
        )?;
    }
    #[cfg(not(unix))]
    write_checkpoint(&dir, &checkpoint)?;

    print_create_checkpoint_result(
        &CreateCheckpointResult {
            name: args.name,
            created_at_unix,
            replaced_existing,
            files: resolved_paths,
        },
        args.output,
    )?;
    Ok(())
}

/// Lists every registered checkpoint.
pub fn list_checkpoints(args: ListCheckpointsArgs) -> CommandResult {
    let dir = checkpoints_dir(args.store.checkpoints_dir.clone());
    let names = list_checkpoint_names(&dir)?;

    let mut checkpoints = Vec::with_capacity(names.len());
    for name in names {
        let Some(checkpoint) = read_checkpoint(&dir, &name)? else {
            // Deleted between the directory listing and the read: not an
            // error, just not there any more.
            continue;
        };
        checkpoints.push(CheckpointSummary {
            name: checkpoint.name,
            created_at_unix: checkpoint.created_at_unix,
            files: checkpoint
                .journal
                .files
                .iter()
                .map(|file| file.path.clone())
                .collect(),
        });
    }

    print_list_checkpoints_result(
        &ListCheckpointsResult {
            checkpoints_dir: dir,
            checkpoints,
        },
        args.output,
    )?;
    Ok(())
}

/// Reports whether a checkpoint can be restored, and with `--write`, restores
/// it.
///
/// Without `--force`, files must still match their checkpoint journal entries.
pub fn restore_checkpoint(args: RestoreCheckpointArgs) -> CommandResult {
    require_valid_name(&args.name)?;

    let root_guard = args
        .root
        .as_deref()
        .map(RefactorRootGuard::new)
        .transpose()?;
    let dir = checkpoints_dir(args.store.checkpoints_dir.clone());
    #[cfg(unix)]
    let checkpoint = if let Some(guard) = &root_guard {
        let (path, directory) = guard.artifact_directory(&dir, false)?;
        super::super::store::read_checkpoint_anchored(&directory, &path, &args.name)?
            .map(|(checkpoint, _)| checkpoint)
    } else {
        read_checkpoint(&dir, &args.name)?
    };
    #[cfg(not(unix))]
    let checkpoint = {
        if root_guard.is_some() {
            return Err(FeatureRefusal::message(
                ErrorCode::RefusalWriteTarget,
                "rooted checkpoint stores are unavailable on this platform",
            )
            .into());
        }
        read_checkpoint(&dir, &args.name)?
    };
    let Some(checkpoint) = checkpoint else {
        return Err(unknown_checkpoint(&dir, &args.name)?.into());
    };

    if args.force && checkpoint.snapshots.is_none() {
        return Err(FeatureRefusal::message(
            ErrorCode::RefusalTargetChanged,
            "refactor restore-checkpoint refused: this checkpoint has no saved snapshots",
        )
        .into());
    }

    let mut files = Vec::with_capacity(checkpoint.journal.files.len());
    let mut restores = Vec::with_capacity(checkpoint.journal.files.len());
    for (index, entry) in checkpoint.journal.files.iter().enumerate() {
        let (matches_checkpoint, blocked_reason) =
            match read_refactor_manifest_source(&entry.path, root_guard.as_ref()) {
                Ok((path, current, expected)) => {
                    if args.force {
                        if let Some(snapshots) = &checkpoint.snapshots {
                            restores.push((
                                path,
                                snapshots[index].clone(),
                                expected,
                                entry.dialect,
                            ));
                        }
                        (true, None)
                    } else {
                        match entry.restore(&current) {
                            Ok(_) => (true, None),
                            Err(error) => (false, Some(error.to_string())),
                        }
                    }
                }
                Err(error) => (false, Some(format!("{error:#}"))),
            };
        files.push(CheckpointRestoreFileResult {
            path: entry.path.clone(),
            matches_checkpoint,
            restored: false,
            blocked_reason,
        });
    }

    let blocked_file_count = files.iter().filter(|file| !file.matches_checkpoint).count();
    let restorable_file_count = files.len() - blocked_file_count;
    let can_restore = blocked_file_count == 0 && !files.is_empty();

    let mut restored_file_count = 0;
    if args.write && can_restore {
        if args.force {
            match root_guard.as_ref() {
                Some(guard) => {
                    let anchored = restores
                        .into_iter()
                        .map(|(path, content, expected, dialect)| {
                            guard.anchored_manifest_write(path, content, expected, dialect)
                        })
                        .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;
                    paredit_core_cli::shared::write_files_with_rollback_expected_anchored(
                        anchored,
                    )?;
                }
                None => paredit_core_cli::shared::write_files_with_rollback_expected(restores)?,
            }
        }
        restored_file_count = files.len();
        for file in &mut files {
            file.restored = true;
        }
    }

    let result = CheckpointRestoreResult {
        name: checkpoint.name,
        created_at_unix: checkpoint.created_at_unix,
        write_requested: args.write,
        files,
        summary: CheckpointRestoreSummary {
            file_count: restorable_file_count + blocked_file_count,
            restorable_file_count,
            blocked_file_count,
            restored_file_count,
            applied: args.write && can_restore,
        },
    };

    print_restore_checkpoint_result(&result, args.output)?;

    if args.write && !result.can_restore() {
        return Err(FeatureRefusal::message(
            ErrorCode::RefusalTargetChanged,
            format!(
                "refactor restore-checkpoint refused: {}",
                if result.summary.file_count == 0 {
                    "the checkpoint covers no files".to_owned()
                } else {
                    result.blocked_summary()
                }
            ),
        )
        .into());
    }
    Ok(())
}

/// Removes a checkpoint from the registry.
///
/// Garbage collection of checkpoints nobody deletes is out of scope here —
/// this only removes the one named.
pub fn delete_checkpoint(args: DeleteCheckpointArgs) -> CommandResult {
    require_valid_name(&args.name)?;

    let dir = checkpoints_dir(args.store.checkpoints_dir.clone());
    let deleted = delete_checkpoint_file(&dir, &args.name)?;
    if !deleted {
        return Err(unknown_checkpoint(&dir, &args.name)?.into());
    }

    print_delete_checkpoint_result(
        &DeleteCheckpointResult {
            name: args.name,
            deleted,
        },
        args.output,
    )?;
    Ok(())
}

fn unknown_checkpoint(
    dir: &std::path::Path,
    name: &str,
) -> Result<paredit_core_cli::CliError, paredit_core_cli::CliError> {
    let available = list_checkpoint_names(dir)?.join(", ");
    Ok(ArgumentError::UnknownName {
        what: "checkpoint",
        name: name.to_owned(),
        available,
    }
    .into())
}
