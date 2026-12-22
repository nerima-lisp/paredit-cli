use super::*;

#[cfg(unix)]
pub(super) fn replace_file(
    request: ReplaceFileRequest<'_>,
    expectation: ReplaceTargetExpectation<'_>,
) -> io::Result<()> {
    let ReplaceFileRequest {
        parent,
        source_name,
        target_name,
        source_path,
        target_path,
        publication_state_uncertain,
    } = request;
    if let ReplaceTargetExpectation::Existing { snapshot, security } = expectation {
        exchange_directory_entries(parent, source_name, target_name)?;
        if let Err(validation_error) =
            validate_displaced_target(parent, source_name, source_path, snapshot, security)
        {
            #[cfg(test)]
            run_before_exchange_restore_hook(target_path);
            return match exchange_directory_entries(parent, source_name, target_name) {
                Ok(()) => Err(io::Error::new(
                    ErrorKind::InvalidData,
                    format!(
                        "target changed during atomic publication {}: {validation_error}",
                        target_path.display()
                    ),
                )),
                Err(restore_error) => {
                    if let Some(state) = publication_state_uncertain {
                        state.set(true);
                    }
                    Err(io::Error::other(format!(
                        "target changed during atomic publication {}; failed to restore exchange: {restore_error}; validation error: {validation_error}",
                        target_path.display()
                    )))
                }
            };
        }
        #[cfg(test)]
        run_before_artifact_cleanup_hook(source_path);
        if let Err(validation_error) =
            validate_displaced_target(parent, source_name, source_path, snapshot, security)
        {
            if let Some(state) = publication_state_uncertain {
                state.set(true);
            }
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                format!(
                    "published target {} retained and recovery artifact {} retained after the recovery artifact changed before cleanup: {validation_error}",
                    target_path.display(),
                    source_path.display()
                ),
            ));
        }
        #[cfg(test)]
        run_after_artifact_validation_hook(source_path);

        let quarantined = match move_file_to_cleanup_quarantine(
            parent,
            source_name,
            source_path,
            "recovery artifact",
        ) {
            Ok(quarantined) => quarantined,
            Err(error) => {
                if let Some(state) = publication_state_uncertain {
                    state.set(true);
                }
                return Err(io::Error::new(
                    error.kind(),
                    format!(
                        "published target {} retained but recovery artifact cleanup could not be secured: {error}",
                        target_path.display()
                    ),
                ));
            }
        };
        if let Err(validation_error) = validate_displaced_target(
            &quarantined.directory,
            &quarantined.name,
            &quarantined.path,
            snapshot,
            security,
        ) {
            if let Some(state) = publication_state_uncertain {
                state.set(true);
            }
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                format!(
                    "published target {} retained; public recovery artifact {} moved to retained quarantine path {} but was not removed because it changed at the final cleanup boundary: {validation_error}",
                    target_path.display(),
                    source_path.display(),
                    quarantined.path.display()
                ),
            ));
        }
        if let Err(error) = remove_quarantined_file(parent, &quarantined) {
            if let Some(state) = publication_state_uncertain {
                state.set(true);
            }
            return Err(io::Error::new(
                error.kind(),
                format!(
                    "published target {} retained; recovery artifact moved from public path {} to quarantine path {} but cleanup failed: {error}",
                    target_path.display(),
                    source_path.display(),
                    quarantined.path.display()
                ),
            ));
        }
        return Ok(());
    }

    rename_directory_entry_no_replace(parent, source_name, target_name)
}

#[cfg(unix)]
pub(super) fn validate_displaced_target(
    parent: &AnchoredDirectory,
    name: &OsStr,
    path: &FsPath,
    expected: ExpectedFileSnapshot,
    expected_security: &SecurityMetadata,
) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt as _;

    let file = validate_file_snapshot(
        parent,
        name,
        path,
        expected.identity,
        expected.digest,
        expected.description,
    )?;
    if file.metadata()?.nlink() != 1 {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!(
                "refusing multiply-linked {} {}",
                expected.description,
                path.display()
            ),
        ));
    }
    if read_security_metadata(&file)? != *expected_security {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!(
                "refusing {} with changed security metadata {}",
                expected.description,
                path.display()
            ),
        ));
    }
    Ok(())
}

#[allow(unsafe_code)]
#[cfg(unix)]
pub(super) fn exchange_directory_entries(
    parent: &AnchoredDirectory,
    source_name: &OsStr,
    target_name: &OsStr,
) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::ffi::CString;
        use std::os::fd::AsRawFd as _;
        use std::os::unix::ffi::OsStrExt as _;

        let source_name = CString::new(source_name.as_bytes()).map_err(|_| {
            io::Error::new(ErrorKind::InvalidInput, "source file name contains NUL")
        })?;
        let target_name = CString::new(target_name.as_bytes()).map_err(|_| {
            io::Error::new(ErrorKind::InvalidInput, "target file name contains NUL")
        })?;
        let directory_fd = parent.handle.as_raw_fd();
        #[cfg(target_os = "linux")]
        let result = unsafe {
            libc::renameat2(
                directory_fd,
                source_name.as_ptr(),
                directory_fd,
                target_name.as_ptr(),
                libc::RENAME_EXCHANGE,
            )
        };
        #[cfg(target_os = "macos")]
        let result = unsafe {
            libc::renameatx_np(
                directory_fd,
                source_name.as_ptr(),
                directory_fd,
                target_name.as_ptr(),
                libc::RENAME_SWAP,
            )
        };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (parent, source_name, target_name);
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "atomic exchange is unsupported on this Unix platform",
        ))
    }
}

#[cfg(unix)]
pub(super) fn rename_directory_entry_no_replace(
    parent: &AnchoredDirectory,
    source_name: &OsStr,
    target_name: &OsStr,
) -> io::Result<()> {
    rename_directory_entry_between_directories_no_replace(parent, source_name, parent, target_name)
}

#[allow(unsafe_code)]
#[cfg(unix)]
pub(super) fn rename_directory_entry_between_directories_no_replace(
    source_parent: &AnchoredDirectory,
    source_name: &OsStr,
    target_parent: &AnchoredDirectory,
    target_name: &OsStr,
) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::ffi::CString;
        use std::os::fd::AsRawFd as _;
        use std::os::unix::ffi::OsStrExt as _;

        let source_name = CString::new(source_name.as_bytes()).map_err(|_| {
            io::Error::new(ErrorKind::InvalidInput, "source file name contains NUL")
        })?;
        let target_name = CString::new(target_name.as_bytes()).map_err(|_| {
            io::Error::new(ErrorKind::InvalidInput, "target file name contains NUL")
        })?;
        let source_directory_fd = source_parent.handle.as_raw_fd();
        let target_directory_fd = target_parent.handle.as_raw_fd();
        #[cfg(target_os = "linux")]
        let result = unsafe {
            libc::renameat2(
                source_directory_fd,
                source_name.as_ptr(),
                target_directory_fd,
                target_name.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        #[cfg(target_os = "macos")]
        let result = unsafe {
            libc::renameatx_np(
                source_directory_fd,
                source_name.as_ptr(),
                target_directory_fd,
                target_name.as_ptr(),
                libc::RENAME_EXCL,
            )
        };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (source_parent, source_name, target_parent, target_name);
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "atomic no-replace rename is unsupported on this Unix platform",
        ))
    }
}

/// Syncing a directory is a best-effort durability step, not a correctness
/// requirement: the rename it follows has already taken effect. Some
/// filesystems and directory descriptors reject `fsync` outright — Linux
/// `O_PATH` handles and sandboxed tmpfs return EBADF/EINVAL, and filesystems
/// without durable metadata return ENOTSUP/ENOSYS. Treat that class as success
/// so an otherwise-complete write is not aborted for lack of a durability hint.
#[cfg(unix)]
pub(super) fn is_dir_sync_unsupported(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(code)
            if code == libc::EBADF
                || code == libc::EINVAL
                || code == libc::ENOTSUP
                || code == libc::EOPNOTSUPP
                || code == libc::ENOSYS
    )
}

#[cfg(unix)]
pub(super) fn sync_parent_directory(parent: &AnchoredDirectory, _path: &FsPath) -> io::Result<()> {
    match parent.handle.try_clone()?.into_std_file().sync_all() {
        Ok(()) => Ok(()),
        Err(error) if is_dir_sync_unsupported(&error) => Ok(()),
        Err(error) => Err(error),
    }
}

pub(super) fn apply_staged_write(target: &StagedWriteTarget) -> io::Result<()> {
    target.lock.validate()?;
    #[cfg(unix)]
    validate_parent_anchor(&target.parent)?;
    validate_target_unchanged(target)?;
    validate_file_snapshot(
        #[cfg(unix)]
        &target.parent,
        #[cfg(unix)]
        &target.staged_name,
        &target.staged_path,
        target.staged_identity,
        target.staged_digest,
        "staging file",
    )?;
    if let (Some(identity), Some(digest)) = (target.backup_identity, target.backup_digest) {
        validate_file_snapshot(
            #[cfg(unix)]
            &target.parent,
            #[cfg(unix)]
            &target.backup_name,
            &target.backup_path,
            identity,
            digest,
            "backup",
        )?;
    }
    #[cfg(test)]
    if target.existed {
        run_before_existing_target_replace_hook(&target.path);
    }
    #[cfg(unix)]
    {
        let expectation = match original_target_snapshot(target)? {
            Some(snapshot) => ReplaceTargetExpectation::Existing {
                snapshot,
                security: target.original_security.as_ref().ok_or_else(|| {
                    io::Error::new(
                        ErrorKind::InvalidData,
                        format!("missing original security for {}", target.path.display()),
                    )
                })?,
            },
            None => ReplaceTargetExpectation::Missing,
        };
        replace_file(
            ReplaceFileRequest {
                parent: &target.parent,
                source_name: &target.staged_name,
                target_name: &target.target_name,
                source_path: &target.staged_path,
                target_path: &target.path,
                publication_state_uncertain: Some(&target.publication_state_uncertain),
            },
            expectation,
        )?;
    }
    #[cfg(not(unix))]
    replace_file(&target.staged_path, &target.path)?;
    finish_applied_write(target)
}
#[cfg(unix)]
pub(super) fn original_target_snapshot(
    target: &StagedWriteTarget,
) -> io::Result<Option<ExpectedFileSnapshot>> {
    if !target.existed {
        return Ok(None);
    }
    let identity = target.original_identity.ok_or_else(|| {
        io::Error::new(
            ErrorKind::InvalidData,
            format!("missing original identity for {}", target.path.display()),
        )
    })?;
    let digest = target.original_digest.ok_or_else(|| {
        io::Error::new(
            ErrorKind::InvalidData,
            format!("missing original digest for {}", target.path.display()),
        )
    })?;
    Ok(Some(ExpectedFileSnapshot {
        identity,
        digest,
        description: "target",
    }))
}

#[cfg(unix)]
pub(super) fn finish_applied_write(target: &StagedWriteTarget) -> io::Result<()> {
    let sync_result = sync_parent_directory(
        #[cfg(unix)]
        &target.parent,
        &target.path,
    );
    // Check the user-visible pathname after the anchored mutation as well as
    // before it. The held dirfd remains authoritative for any rollback.
    #[cfg(unix)]
    let parent_result = validate_parent_anchor(&target.parent);

    sync_result?;
    #[cfg(unix)]
    parent_result?;
    Ok(())
}

#[cfg(unix)]
pub(super) fn rollback_failed_write(
    targets: &[StagedWriteTarget],
    failed_index: usize,
) -> Vec<String> {
    let mut errors = Vec::new();

    for target in targets[..failed_index].iter().rev() {
        rollback_applied_write(target, &mut errors);
    }
    rollback_failed_target(&targets[failed_index], &mut errors);
    for target in &targets[failed_index + 1..] {
        cleanup_unapplied_write(target, &mut errors);
    }

    errors
}

#[cfg(unix)]
pub(super) fn rollback_applied_write(target: &StagedWriteTarget, errors: &mut Vec<String>) {
    if target.existed {
        if let Err(error) = validate_file_snapshot(
            #[cfg(unix)]
            &target.parent,
            #[cfg(unix)]
            &target.target_name,
            &target.path,
            target.staged_identity,
            target.staged_digest,
            "applied target",
        ) {
            errors.push(error.to_string());
            return;
        }
        let Some(backup_identity) = target.backup_identity else {
            errors.push(format!(
                "missing backup identity for {}",
                target.path.display()
            ));
            return;
        };
        let Some(backup_digest) = target.backup_digest else {
            errors.push(format!(
                "missing backup digest for {}",
                target.path.display()
            ));
            return;
        };
        if let Err(error) = validate_file_snapshot(
            #[cfg(unix)]
            &target.parent,
            #[cfg(unix)]
            &target.backup_name,
            &target.backup_path,
            backup_identity,
            backup_digest,
            "backup",
        ) {
            errors.push(error.to_string());
            return;
        }
        match target_symlink_metadata(
            #[cfg(unix)]
            &target.parent,
            #[cfg(unix)]
            &target.backup_name,
            &target.backup_path,
        ) {
            Ok(_) => {
                #[cfg(unix)]
                let original_security = match target.original_security.as_ref() {
                    Some(security) => security,
                    None => {
                        errors.push(format!(
                            "missing original security for {}",
                            target.path.display()
                        ));
                        return;
                    }
                };
                #[cfg(unix)]
                let replace_result = replace_file(
                    ReplaceFileRequest {
                        parent: &target.parent,
                        source_name: &target.backup_name,
                        target_name: &target.target_name,
                        source_path: &target.backup_path,
                        target_path: &target.path,
                        publication_state_uncertain: None,
                    },
                    ReplaceTargetExpectation::Existing {
                        snapshot: ExpectedFileSnapshot {
                            identity: target.staged_identity,
                            digest: target.staged_digest,
                            description: "applied target",
                        },
                        security: original_security,
                    },
                );
                #[cfg(not(unix))]
                let replace_result = replace_file(&target.backup_path, &target.path);
                if let Err(error) = replace_result {
                    errors.push(format!(
                        "failed to restore backup {} to {}: {error}",
                        target.backup_path.display(),
                        target.path.display()
                    ));
                } else if let Err(error) = sync_parent_directory(
                    #[cfg(unix)]
                    &target.parent,
                    &target.path,
                ) {
                    errors.push(format!(
                        "failed to sync restored target {}: {error}",
                        target.path.display()
                    ));
                }
            }
            Err(error) => errors.push(format!(
                "failed to inspect backup {}: {error}",
                target.backup_path.display()
            )),
        }
    } else {
        remove_applied_new_target(target, errors);
    }
}

#[cfg(unix)]
pub(super) fn remove_applied_new_target(target: &StagedWriteTarget, errors: &mut Vec<String>) {
    remove_file_snapshot_for_cleanup(
        #[cfg(unix)]
        &target.parent,
        #[cfg(unix)]
        &target.target_name,
        &target.path,
        target.staged_identity,
        target.staged_digest,
        "newly published target",
        errors,
    );
}

#[cfg(unix)]
pub(super) fn rollback_failed_target(target: &StagedWriteTarget, errors: &mut Vec<String>) {
    #[cfg(unix)]
    if target.publication_state_uncertain.get() {
        errors.push(format!(
            "rollback skipped for {} because publication or recovery-artifact state is uncertain; target and transaction artifacts were preserved",
            target.path.display()
        ));
        return;
    }

    remove_file_snapshot_for_cleanup(
        #[cfg(unix)]
        &target.parent,
        #[cfg(unix)]
        &target.staged_name,
        &target.staged_path,
        target.staged_identity,
        target.staged_digest,
        "staging file",
        errors,
    );

    if !target.existed {
        remove_applied_new_target(target, errors);
        return;
    }
    let target_exists_for_restore = match target_symlink_metadata(
        #[cfg(unix)]
        &target.parent,
        #[cfg(unix)]
        &target.target_name,
        &target.path,
    ) {
        Ok(metadata)
            if target.original_identity.is_some_and(|identity| {
                snapshot_identity(&metadata).is_ok_and(|actual| actual == identity)
            }) =>
        {
            remove_backup_for_cleanup(target, errors);
            return;
        }
        Ok(metadata)
            if metadata.file_type().is_file()
                && snapshot_identity(&metadata)
                    .is_ok_and(|actual| actual == target.staged_identity) =>
        {
            if let Err(error) = validate_file_snapshot(
                #[cfg(unix)]
                &target.parent,
                #[cfg(unix)]
                &target.target_name,
                &target.path,
                target.staged_identity,
                target.staged_digest,
                "applied target",
            ) {
                errors.push(error.to_string());
                return;
            }
            true
        }
        Ok(_) => {
            errors.push(format!(
                "refusing to overwrite concurrently replaced target {} during rollback",
                target.path.display()
            ));
            return;
        }
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(error) => {
            errors.push(format!(
                "failed to inspect target {} during rollback: {error}",
                target.path.display()
            ));
            return;
        }
    };
    let Some(backup_identity) = target.backup_identity else {
        errors.push(format!(
            "missing backup identity for {}",
            target.path.display()
        ));
        return;
    };
    let Some(backup_digest) = target.backup_digest else {
        errors.push(format!(
            "missing backup digest for {}",
            target.path.display()
        ));
        return;
    };
    if let Err(error) = validate_file_snapshot(
        #[cfg(unix)]
        &target.parent,
        #[cfg(unix)]
        &target.backup_name,
        &target.backup_path,
        backup_identity,
        backup_digest,
        "backup",
    ) {
        errors.push(error.to_string());
        return;
    }
    match target_symlink_metadata(
        #[cfg(unix)]
        &target.parent,
        #[cfg(unix)]
        &target.backup_name,
        &target.backup_path,
    ) {
        Ok(_) => {
            #[cfg(unix)]
            let expectation = if target_exists_for_restore {
                ReplaceTargetExpectation::Existing {
                    snapshot: ExpectedFileSnapshot {
                        identity: target.staged_identity,
                        digest: target.staged_digest,
                        description: "applied target",
                    },
                    security: match target.original_security.as_ref() {
                        Some(security) => security,
                        None => {
                            errors.push(format!(
                                "missing original security for {}",
                                target.path.display()
                            ));
                            return;
                        }
                    },
                }
            } else {
                ReplaceTargetExpectation::Missing
            };
            #[cfg(unix)]
            let replace_result = replace_file(
                ReplaceFileRequest {
                    parent: &target.parent,
                    source_name: &target.backup_name,
                    target_name: &target.target_name,
                    source_path: &target.backup_path,
                    target_path: &target.path,
                    publication_state_uncertain: None,
                },
                expectation,
            );
            #[cfg(not(unix))]
            let replace_result = replace_file(&target.backup_path, &target.path);
            if let Err(error) = replace_result {
                errors.push(format!(
                    "failed to restore backup {} to {}: {error}",
                    target.backup_path.display(),
                    target.path.display()
                ));
            } else if let Err(error) = sync_parent_directory(
                #[cfg(unix)]
                &target.parent,
                &target.path,
            ) {
                errors.push(format!(
                    "failed to sync restored target {}: {error}",
                    target.path.display()
                ));
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => errors.push(format!(
            "failed to inspect backup {}: {error}",
            target.backup_path.display()
        )),
    }
}

#[cfg(unix)]
pub(super) fn cleanup_unapplied_write(target: &StagedWriteTarget, errors: &mut Vec<String>) {
    remove_file_snapshot_for_cleanup(
        #[cfg(unix)]
        &target.parent,
        #[cfg(unix)]
        &target.staged_name,
        &target.staged_path,
        target.staged_identity,
        target.staged_digest,
        "staging file",
        errors,
    );
    // Not `target.existed`: a [`StagingIntent::Probe`] skips the backup even
    // for a target that does exist, and asking for one that was never created
    // would report a missing-snapshot error for work deliberately not done.
    if target.has_backup() {
        remove_backup_for_cleanup(target, errors);
    }
}

#[cfg(unix)]
pub(super) fn remove_backup_for_cleanup(target: &StagedWriteTarget, errors: &mut Vec<String>) {
    let (Some(identity), Some(digest)) = (target.backup_identity, target.backup_digest) else {
        errors.push(format!(
            "missing backup snapshot for {}",
            target.backup_path.display()
        ));
        return;
    };
    remove_file_snapshot_for_cleanup(
        #[cfg(unix)]
        &target.parent,
        #[cfg(unix)]
        &target.backup_name,
        &target.backup_path,
        identity,
        digest,
        "backup",
        errors,
    );
}

#[cfg(unix)]
pub(super) fn remove_file_snapshot_for_cleanup(
    #[cfg(unix)] parent: &AnchoredDirectory,
    #[cfg(unix)] name: &OsStr,
    path: &FsPath,
    expected_identity: FileIdentity,
    expected_digest: [u8; 32],
    description: &str,
    errors: &mut Vec<String>,
) {
    match target_symlink_metadata(
        #[cfg(unix)]
        parent,
        #[cfg(unix)]
        name,
        path,
    ) {
        Err(error) if error.kind() == ErrorKind::NotFound => return,
        Err(error) => {
            errors.push(format!(
                "failed to inspect {description} {} before cleanup: {error}",
                path.display()
            ));
            return;
        }
        Ok(_) => {}
    }
    if let Err(error) = validate_file_snapshot(
        #[cfg(unix)]
        parent,
        #[cfg(unix)]
        name,
        path,
        expected_identity,
        expected_digest,
        description,
    ) {
        errors.push(error.to_string());
        return;
    }
    #[cfg(test)]
    run_before_artifact_cleanup_hook(path);
    if let Err(error) = validate_file_snapshot(
        #[cfg(unix)]
        parent,
        #[cfg(unix)]
        name,
        path,
        expected_identity,
        expected_digest,
        description,
    ) {
        errors.push(format!(
            "refusing to remove {description} {} after it changed before cleanup: {error}",
            path.display()
        ));
        return;
    }
    #[cfg(test)]
    run_after_artifact_validation_hook(path);

    let quarantined = match move_file_to_cleanup_quarantine(parent, name, path, description) {
        Ok(quarantined) => quarantined,
        Err(error) => {
            errors.push(error.to_string());
            return;
        }
    };
    if let Err(error) = validate_file_snapshot(
        &quarantined.directory,
        &quarantined.name,
        &quarantined.path,
        expected_identity,
        expected_digest,
        description,
    ) {
        errors.push(format!(
            "refusing to remove quarantined {description}; the public entry {} was moved to retained recovery path {} but no longer matches the validated snapshot: {error}",
            path.display(),
            quarantined.path.display()
        ));
        return;
    }
    remove_file_for_cleanup(parent, &quarantined, description, errors);
}

#[cfg(unix)]
pub(super) fn remove_file_for_cleanup(
    parent: &AnchoredDirectory,
    quarantined: &QuarantinedFile,
    description: &str,
    errors: &mut Vec<String>,
) {
    match remove_quarantined_file(parent, quarantined) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => errors.push(format!(
            "quarantined {description} disappeared before cleanup {}; no replacement was removed",
            quarantined.path.display()
        )),
        Err(error) => errors.push(format!(
            "failed to remove quarantined {description} {}; recovery artifact was retained when possible: {error}",
            quarantined.path.display()
        )),
    }
}

#[cfg(unix)]
pub(super) fn with_snapshot_cleanup(
    error: CliError,
    parent: &AnchoredDirectory,
    name: &OsStr,
    path: &FsPath,
    expected_identity: FileIdentity,
    expected_digest: [u8; 32],
    description: &str,
) -> CliError {
    let mut cleanup_errors = Vec::new();
    remove_file_snapshot_for_cleanup(
        parent,
        name,
        path,
        expected_identity,
        expected_digest,
        description,
        &mut cleanup_errors,
    );
    if cleanup_errors.is_empty() {
        error
    } else {
        error.with_cleanup_failure(format!(
            "staging cleanup also failed: {}",
            cleanup_errors.join("; ")
        ))
    }
}

#[cfg(unix)]
pub(super) fn with_open_artifact_cleanup(
    error: CliError,
    parent: &AnchoredDirectory,
    name: &OsStr,
    path: &FsPath,
    description: &str,
    mut file: fs::File,
) -> CliError {
    let snapshot = snapshot_open_artifact_for_cleanup(&mut file);
    drop(file);
    match snapshot {
        Ok((identity, digest)) => {
            with_snapshot_cleanup(error, parent, name, path, identity, digest, description)
        }
        Err(snapshot_error) => with_partial_cleanup(error, path, description, &snapshot_error),
    }
}

#[cfg(unix)]
pub(super) fn with_partial_cleanup(
    error: CliError,
    path: &FsPath,
    description: &str,
    snapshot_error: &io::Error,
) -> CliError {
    error.with_cleanup_failure(format!(
        "retained partial {description} {} because stable cleanup identity could not be established: {snapshot_error}",
        path.display()
    ))
}
