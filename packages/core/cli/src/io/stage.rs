use super::*;

pub(super) fn stage_write_target_expected_inner(
    path: PathBuf,
    content: String,
    expected_original: Option<ExpectedWriteTarget>,
    require_missing: bool,
    #[cfg(unix)] parent: AnchoredDirectory,
    #[cfg(unix)] target_name: OsString,
    intent: StagingIntent,
) -> CliResult<StagedWriteTarget> {
    let lock = acquire_write_lock_anchored(&parent, &path)?;
    let staged_digest = *blake3::hash(content.as_bytes()).as_bytes();
    let metadata = match target_symlink_metadata(
        #[cfg(unix)]
        &parent,
        #[cfg(unix)]
        &target_name,
        &path,
    ) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(IoRefusal::WriteSymlink {
                path: path.display().to_string(),
            }
            .into());
        }
        Ok(metadata) if !metadata.file_type().is_file() => {
            return Err(IoRefusal::WriteNonRegularFile {
                path: path.display().to_string(),
            }
            .into());
        }
        Ok(metadata) => Some(metadata),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => {
            return Err(error).map_err(CliError::io(format!("failed to stat {}", path.display())));
        }
    };
    let existed = metadata.is_some();
    if require_missing && existed {
        return Err(io::Error::new(
            ErrorKind::AlreadyExists,
            format!("artifact already exists: {}", path.display()),
        )
        .into());
    }
    let mut original = if let Some(expected) = metadata.as_ref() {
        #[cfg(test)]
        run_before_existing_file_open_hook(&path);
        let mut file = open_existing_file_at(
            #[cfg(unix)]
            &parent,
            #[cfg(unix)]
            &target_name,
            &path,
        )
        .map_err(CliError::io(format!(
            "failed to open existing target {}",
            path.display()
        )))?;
        let opened_metadata = file.metadata().map_err(CliError::io(format!(
            "failed to inspect open target {}",
            path.display()
        )))?;
        if !opened_metadata.file_type().is_file() {
            return Err(IoRefusal::WriteNonRegularFile {
                path: path.display().to_string(),
            }
            .into());
        }
        let path_identity = snapshot_identity(expected)?;
        let opened_identity = file_identity(&opened_metadata)?;
        if path_identity != opened_identity {
            return Err(IoRefusal::ReplacedTarget {
                path: path.display().to_string(),
            }
            .into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if opened_metadata.nlink() != 1 {
                return Err(IoRefusal::HardLinkedTarget {
                    path: path.display().to_string(),
                }
                .into());
            }
        }
        if let Some(expected_original) = expected_original {
            if opened_identity != expected_original.identity {
                return Err(IoRefusal::TargetReplacedSinceParsing {
                    path: path.display().to_string(),
                }
                .into());
            }
            let digest = digest_reader(&mut file).map_err(CliError::io(format!(
                "failed to verify parsed target {}",
                path.display()
            )))?;
            if digest != expected_original.digest {
                return Err(IoRefusal::TargetChangedSinceParsing {
                    path: path.display().to_string(),
                }
                .into());
            }
            file.seek(SeekFrom::Start(0)).map_err(CliError::io(format!(
                "failed to rewind parsed target {}",
                path.display()
            )))?;
        }
        Some(file)
    } else {
        if expected_original.is_some() {
            return Err(IoRefusal::TargetRemovedSinceParsing {
                path: path.display().to_string(),
            }
            .into());
        }
        None
    };
    let permissions = original
        .as_ref()
        .map(|file| file.metadata().map(|metadata| metadata.permissions()))
        .transpose()
        .map_err(CliError::io(format!(
            "failed to inspect open target {}",
            path.display()
        )))?;
    #[cfg(unix)]
    let original_security = original
        .as_ref()
        .map(read_security_metadata)
        .transpose()
        .map_err(CliError::io(format!(
            "failed to read security metadata for {}",
            path.display()
        )))?;

    let CreatedSibling {
        path: staged_path,
        name: staged_name,
        file: mut staged_file,
    } = create_unique_sibling_file(
        #[cfg(unix)]
        &parent,
        &path,
        "tmp",
        if existed || intent == StagingIntent::PublishPrivate {
            0o600
        } else {
            crate::runtime::current().new_file_mode.unwrap_or(0o666)
        },
    )
    .map_err(CliError::io(format!(
        "failed to create staging file for {}",
        path.display()
    )))?;
    if let Err(error) = staged_file.write_all(content.as_bytes()) {
        let error = CliError::Io {
            context: format!("failed to stage {}", staged_path.display()),
            source: error,
        };
        return Err(with_open_artifact_cleanup(
            error,
            &parent,
            &staged_name,
            &staged_path,
            "staging file",
            staged_file,
        ));
    }

    if let Some(permissions) = permissions.as_ref() {
        if let Err(error) = staged_file.set_permissions(permissions.clone()) {
            let error = CliError::Io {
                context: format!("failed to copy permissions to {}", staged_path.display()),
                source: error,
            };
            return Err(with_open_artifact_cleanup(
                error,
                &parent,
                &staged_name,
                &staged_path,
                "staging file",
                staged_file,
            ));
        }
    }
    #[cfg(unix)]
    if let Some(security) = original_security.as_ref() {
        if let Err(error) = apply_security_metadata(&staged_file, permissions.as_ref(), security) {
            let error = CliError::Io {
                context: format!(
                    "failed to preserve security metadata on {}",
                    staged_path.display()
                ),
                source: error,
            };
            return Err(with_open_artifact_cleanup(
                error,
                &parent,
                &staged_name,
                &staged_path,
                "staging file",
                staged_file,
            ));
        }
    }
    if let Err(error) = staged_file.sync_all() {
        let error = CliError::Io {
            context: format!("failed to sync {}", staged_path.display()),
            source: error,
        };
        return Err(with_open_artifact_cleanup(
            error,
            &parent,
            &staged_name,
            &staged_path,
            "staging file",
            staged_file,
        ));
    }
    let staged_identity = match staged_file.metadata() {
        Ok(metadata) => match file_identity(&metadata) {
            Ok(identity) => identity,
            Err(error) => {
                let error = CliError::Io {
                    context: format!(
                        "stable filesystem identity is unavailable for {}",
                        staged_path.display()
                    ),
                    source: error,
                };
                return Err(with_open_artifact_cleanup(
                    error,
                    &parent,
                    &staged_name,
                    &staged_path,
                    "staging file",
                    staged_file,
                ));
            }
        },
        Err(error) => {
            let error = CliError::Io {
                context: format!("failed to inspect staging file {}", staged_path.display()),
                source: error,
            };
            return Err(with_open_artifact_cleanup(
                error,
                &parent,
                &staged_name,
                &staged_path,
                "staging file",
                staged_file,
            ));
        }
    };
    drop(staged_file);

    let backup_source = match intent {
        StagingIntent::Publish | StagingIntent::PublishPrivate => original.as_mut(),
        StagingIntent::Probe => None,
    };
    let (backup_path, backup_name, backup_identity, original_digest, backup_digest) =
        if let Some(original) = backup_source {
            match create_unique_backup_copy(
                #[cfg(unix)]
                &parent,
                &path,
                original,
                permissions.as_ref(),
                #[cfg(unix)]
                original_security.as_ref(),
            ) {
                Ok((backup_path, backup_name, identity, digest)) => (
                    backup_path,
                    backup_name,
                    Some(identity),
                    Some(digest),
                    Some(digest),
                ),
                Err(error) => {
                    let error = CliError::Io {
                        context: format!("failed to create backup for {}", path.display()),
                        source: error,
                    };
                    return Err(with_snapshot_cleanup(
                        error,
                        &parent,
                        &staged_name,
                        &staged_path,
                        staged_identity,
                        staged_digest,
                        "staging file",
                    ));
                }
            }
        } else {
            let backup_path = unique_sibling_path(&path, "bak");
            let backup_name = backup_path
                .file_name()
                .expect("sibling path always has a file name")
                .to_os_string();
            (backup_path, backup_name, None, None, None)
        };

    #[cfg(not(unix))]
    let _ = backup_name;

    let target = StagedWriteTarget {
        path,
        staged_path,
        backup_path,
        #[cfg(unix)]
        parent,
        #[cfg(unix)]
        target_name,
        #[cfg(unix)]
        staged_name,
        #[cfg(unix)]
        backup_name,
        existed,
        original_identity: metadata.as_ref().map(snapshot_identity).transpose()?,
        original_digest,
        #[cfg(unix)]
        original_security,
        staged_identity,
        staged_digest,
        backup_identity,
        backup_digest,
        #[cfg(unix)]
        publication_state_uncertain: Cell::new(false),
        lock,
    };
    if let Err(error) = sync_parent_directory(
        #[cfg(unix)]
        &target.parent,
        &target.path,
    ) {
        let mut cleanup_errors = Vec::new();
        cleanup_unapplied_write(&target, &mut cleanup_errors);
        let sync_error = CliError::Io {
            context: format!("failed to sync staged write for {}", target.path.display()),
            source: error,
        };
        if cleanup_errors.is_empty() {
            return Err(sync_error);
        }
        return Err(sync_error.with_cleanup_failure(format!(
            "staging cleanup also failed: {}",
            cleanup_errors.join("; ")
        )));
    }

    Ok(target)
}
#[cfg(unix)]
fn create_unique_sibling_file(
    #[cfg(unix)] parent: &AnchoredDirectory,
    path: &FsPath,
    suffix: &str,
    mode: u32,
) -> io::Result<CreatedSibling> {
    for _ in 0..UNIQUE_SIBLING_ATTEMPTS {
        let candidate = unique_sibling_path(path, suffix);
        let name = candidate
            .file_name()
            .expect("sibling path always has a file name")
            .to_os_string();
        match open_exclusive_file_at(
            #[cfg(unix)]
            parent,
            #[cfg(unix)]
            &name,
            &candidate,
            mode,
        ) {
            Ok(file) => {
                return Ok(CreatedSibling {
                    path: candidate,
                    name,
                    file,
                });
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        ErrorKind::AlreadyExists,
        format!("could not allocate a unique sibling for {}", path.display()),
    ))
}

#[cfg(unix)]
fn open_exclusive_file_at(
    #[cfg(unix)] parent: &AnchoredDirectory,
    #[cfg(unix)] name: &OsStr,
    _path: &FsPath,
    mode: u32,
) -> io::Result<fs::File> {
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;

        let mut options = cap_std::fs::OpenOptions::new();
        options.read(true).write(true).create_new(true).mode(mode);
        parent
            .handle
            .open_with(name, &options)
            .map(cap_std::fs::File::into_std)
    }
    #[cfg(not(unix))]
    {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        options.open(_path)
    }
}

#[cfg(unix)]
fn create_unique_backup_copy(
    #[cfg(unix)] parent: &AnchoredDirectory,
    path: &FsPath,
    original: &mut fs::File,
    permissions: Option<&fs::Permissions>,
    #[cfg(unix)] security: Option<&SecurityMetadata>,
) -> io::Result<(PathBuf, OsString, FileIdentity, [u8; 32])> {
    for _ in 0..UNIQUE_SIBLING_ATTEMPTS {
        let candidate = unique_sibling_path(path, "bak");
        let name = candidate
            .file_name()
            .expect("sibling path always has a file name")
            .to_os_string();
        match open_exclusive_file_at(
            #[cfg(unix)]
            parent,
            #[cfg(unix)]
            &name,
            &candidate,
            0o600,
        ) {
            Ok(mut backup) => {
                let result = (|| -> io::Result<[u8; 32]> {
                    original.seek(SeekFrom::Start(0))?;
                    let mut hasher = blake3::Hasher::new();
                    let mut buffer = [0_u8; 64 * 1024];
                    loop {
                        let read = original.read(&mut buffer)?;
                        if read == 0 {
                            break;
                        }
                        hasher.update(&buffer[..read]);
                        backup.write_all(&buffer[..read])?;
                    }
                    if let Some(permissions) = permissions {
                        backup.set_permissions(permissions.clone())?;
                    }
                    #[cfg(unix)]
                    if let Some(security) = security {
                        apply_security_metadata(&backup, permissions, security)?;
                    }
                    backup.sync_all()?;
                    Ok(*hasher.finalize().as_bytes())
                })();
                let digest = match result {
                    Ok(digest) => digest,
                    Err(error) => {
                        let snapshot = snapshot_open_artifact_for_cleanup(&mut backup);
                        drop(backup);
                        return match snapshot {
                            Ok((identity, digest)) => {
                                let mut cleanup_errors = Vec::new();
                                remove_file_snapshot_for_cleanup(
                                    parent,
                                    &name,
                                    &candidate,
                                    identity,
                                    digest,
                                    "partial backup",
                                    &mut cleanup_errors,
                                );
                                if cleanup_errors.is_empty() {
                                    Err(error)
                                } else {
                                    Err(io::Error::new(
                                        error.kind(),
                                        format!(
                                            "{error}; staging cleanup also failed: {}",
                                            cleanup_errors.join("; ")
                                        ),
                                    ))
                                }
                            }
                            Err(snapshot_error) => Err(io::Error::new(
                                error.kind(),
                                format!(
                                    "{error}; retained partial backup {} because stable cleanup identity could not be established: {snapshot_error}",
                                    candidate.display()
                                ),
                            )),
                        };
                    }
                };
                let identity = match backup
                    .metadata()
                    .and_then(|metadata| file_identity(&metadata))
                {
                    Ok(identity) => identity,
                    Err(error) => {
                        drop(backup);
                        return Err(io::Error::new(
                            error.kind(),
                            format!(
                                "{error}; retained backup {} because stable cleanup identity could not be established",
                                candidate.display()
                            ),
                        ));
                    }
                };
                return Ok((candidate, name, identity, digest));
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        ErrorKind::AlreadyExists,
        format!("could not allocate a unique backup for {}", path.display()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_staging_file_can_be_snapshotted_for_cleanup() {
        let directory = super::super::tests::test_directory("partial-snapshot");
        let target = directory.join("target.lisp");
        let (parent, _) = open_anchored_parent(&target).expect("parent");
        let mut created = create_unique_sibling_file(&parent, &target, "tmp", 0o600)
            .expect("create staging file");
        created
            .file
            .write_all(b"partial")
            .expect("write partial content");
        let snapshot = snapshot_open_artifact_for_cleanup(&mut created.file);
        drop(created);
        fs::remove_dir_all(directory).expect("cleanup");
        snapshot.expect("snapshot partial artifact");
    }
}
