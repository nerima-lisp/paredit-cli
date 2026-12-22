use super::*;

/// Unlike [`unique_sibling_path`], this name is deterministic rather than
/// counter-suffixed: a second process racing for the same target has to be
/// able to find the exact same path a first process created.
pub(super) fn write_lock_path(path: &FsPath) -> PathBuf {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("paredit");
    path.with_file_name(format!(".{file_name}.paredit-lock"))
}

#[cfg(any(not(unix), test))]
const WRITE_LOCK_ATTEMPTS: usize = 8;

#[derive(Debug)]
pub(super) enum WriteLock {
    #[cfg(any(not(unix), test))]
    Portable(PathBuf),
    #[cfg(unix)]
    Anchored {
        file: fs::File,
        parent: AnchoredDirectory,
        name: OsString,
        identity: FileIdentity,
    },
}

impl Drop for WriteLock {
    fn drop(&mut self) {
        match self {
            #[cfg(any(not(unix), test))]
            Self::Portable(path) => {
                let _ = fs::remove_file(path);
            }
            #[cfg(unix)]
            Self::Anchored { .. } => {}
        }
    }
}

#[cfg(any(not(unix), test))]
pub(super) fn acquire_portable_write_lock(path: &FsPath) -> CliResult<WriteLock> {
    let lock_path = write_lock_path(path);
    for _ in 0..WRITE_LOCK_ATTEMPTS {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        match options.open(&lock_path) {
            Ok(mut file) => {
                let _ = writeln!(file, "{}", std::process::id());
                return Ok(WriteLock::Portable(lock_path));
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                if !lock_holder_is_stale(&lock_path) {
                    return Err(IoRefusal::WriteTargetLocked {
                        path: path.display().to_string(),
                    }
                    .into());
                }
                let _ = fs::remove_file(&lock_path);
            }
            Err(error) if error.kind() == ErrorKind::PermissionDenied => {
                return Err(error).map_err(CliError::io(format!(
                    "cannot create files in {}: the write lock for {} could not be created",
                    write_target_parent(path).display(),
                    path.display()
                )));
            }
            Err(error) => {
                return Err(error).map_err(CliError::io(format!(
                    "failed to acquire write lock for {}",
                    path.display()
                )));
            }
        }
    }
    Err(IoRefusal::WriteTargetLocked {
        path: path.display().to_string(),
    }
    .into())
}

#[cfg(any(not(unix), test))]
const fn lock_holder_is_stale(_lock_path: &FsPath) -> bool {
    false
}

#[cfg(all(unix, test))]
pub(super) fn acquire_write_lock(path: &FsPath) -> CliResult<WriteLock> {
    let (parent, _) = open_anchored_parent(path)?;
    acquire_write_lock_anchored(&parent, path)
}

#[cfg(unix)]
impl WriteLock {
    pub(super) fn validate(&self) -> io::Result<()> {
        use std::os::unix::fs::MetadataExt;
        let (file, parent, name, identity) = match self {
            Self::Anchored {
                file,
                parent,
                name,
                identity,
            } => (file, parent, name, identity),
            #[cfg(test)]
            Self::Portable(_) => return Ok(()),
        };
        validate_parent_anchor(parent)?;
        let opened = file.metadata()?;
        let named = parent.handle.symlink_metadata(name)?;
        if !opened.is_file()
            || opened.nlink() != 1
            || named.file_type().is_symlink()
            || snapshot_identity(&named)? != *identity
            || file_identity(&opened)? != *identity
        {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "write lock was replaced",
            ));
        }
        Ok(())
    }
}

#[cfg(unix)]
#[allow(unsafe_code)]
pub(super) fn acquire_write_lock_anchored(
    parent: &AnchoredDirectory,
    path: &FsPath,
) -> CliResult<WriteLock> {
    use cap_std::fs::OpenOptionsExt;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::MetadataExt;
    let lock_path = write_lock_path(path);
    let name = lock_path
        .file_name()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "lock has no name"))?
        .to_os_string();
    validate_parent_anchor(parent).map_err(CliError::io("write lock parent changed"))?;
    let mut options = cap_std::fs::OpenOptions::new();
    options
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    let file = parent
        .handle
        .open_with(&name, &options)
        .map_err(|error| {
            let context = if error.kind() == ErrorKind::PermissionDenied {
                format!(
                    "cannot create files in {}: the write lock for {} could not be created",
                    write_target_parent(path).display(),
                    path.display()
                )
            } else {
                format!("failed to open write lock for {}", path.display())
            };
            CliError::io(context)(error)
        })?
        .into_std();
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.nlink() != 1 {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "write lock is not a regular single-link file",
        )
        .into());
    }
    let identity = file_identity(&metadata)?;
    // SAFETY: file owns a valid descriptor for the duration of the call.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let error = io::Error::last_os_error();
        if error.kind() == ErrorKind::WouldBlock {
            return Err(IoRefusal::WriteTargetLocked {
                path: path.display().to_string(),
            }
            .into());
        }
        return Err(CliError::io(format!("failed to lock {}", path.display()))(
            error,
        ));
    }
    let retained = AnchoredDirectory {
        handle: parent.handle.try_clone()?,
        display_path: parent.display_path.clone(),
        identity: parent.identity,
    };
    let lock = WriteLock::Anchored {
        file,
        parent: retained,
        name,
        identity,
    };
    lock.validate()
        .map_err(CliError::io("write lock changed during acquisition"))?;
    Ok(lock)
}
pub(super) fn ensure_writes_are_permitted() -> CliResult<()> {
    crate::runtime::check_effect(paredit_core_safety::authority::CommandEffect::SourceWrite)?;
    if crate::runtime::current().dry_run {
        return Err(IoRefusal::DryRun.into());
    }
    if !crate::runtime::current().writes_are_supported() {
        let encoding = crate::runtime::current()
            .source_encoding
            .expect("writes_are_supported already confirmed a non-UTF-8 encoding is set")
            .name();
        return Err(IoRefusal::WriteRequiresUtf8Encoding { encoding }.into());
    }
    Ok(())
}
#[cfg(unix)]
pub(super) fn open_anchored_parent(path: &FsPath) -> CliResult<(AnchoredDirectory, OsString)> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let target_name = path
        .file_name()
        .ok_or_else(|| IoRefusal::WriteTargetHasNoFileName {
            path: path.display().to_string(),
        })?
        .to_os_string();
    let display_path = write_target_parent(path).to_path_buf();
    if crate::runtime::current().refuse_symlinked_ancestors {
        refuse_symlinked_ancestors(&display_path)?;
    }
    let handle = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&display_path)
        .map_err(CliError::io(format!(
            "failed to open parent directory {}",
            display_path.display()
        )))?;
    let metadata = handle.metadata().map_err(CliError::io(format!(
        "failed to inspect parent directory {}",
        display_path.display()
    )))?;
    if !metadata.is_dir() {
        return Err(WriteTargetError::ParentNotADirectory {
            path: display_path.display().to_string(),
        }
        .into());
    }
    if metadata.permissions().mode() & 0o022 != 0 {
        return Err(IoRefusal::WritableParentDirectory {
            path: display_path.display().to_string(),
        }
        .into());
    }
    let identity = file_identity(&metadata)?;
    Ok((
        AnchoredDirectory {
            handle: cap_std::fs::Dir::from_std_file(handle),
            display_path,
            identity,
        },
        target_name,
    ))
}

/// Refuses every *ancestor* of `parent_path` — everything above it, not
/// `parent_path` itself — that is a symlink.
///
/// `open_anchored_parent` opens `parent_path` with `O_NOFOLLOW`, which
/// refuses a symlinked immediate parent; a symlinked target file is refused
/// the same way elsewhere. `O_NOFOLLOW` only constrains the *last* path
/// component the kernel resolves, though, so a symlinked grandparent (or
/// higher) in a path like `a/b/c` — where `b` is a symlink and `parent_path`
/// is `a/b/c` — is still followed by ordinary lookup. This walks that chain
/// itself, one capability-relative hop at a time from a trusted anchor (`/`
/// for an absolute path, `.` for a relative one), so each hop can refuse a
/// symlink instead of following it.
#[cfg(unix)]
pub(super) fn refuse_symlinked_ancestors(parent_path: &FsPath) -> CliResult<()> {
    use cap_std::fs::OpenOptionsExt;
    let absolute = if parent_path.is_absolute() {
        parent_path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(CliError::io("failed to resolve current directory"))?
            .join(parent_path)
    };
    let root = cap_std::fs::Dir::open_ambient_dir("/", cap_std::ambient_authority())
        .map_err(CliError::io("failed to open filesystem root"))?;
    let mut directories = vec![root];
    for component in absolute.components() {
        let name = match component {
            std::path::Component::RootDir | std::path::Component::CurDir => continue,
            std::path::Component::ParentDir => {
                if directories.len() > 1 {
                    directories.pop();
                }
                continue;
            }
            std::path::Component::Normal(name) => name,
            std::path::Component::Prefix(_) => {
                return Err(
                    io::Error::new(ErrorKind::InvalidInput, "invalid Unix path prefix").into(),
                );
            }
        };
        let current = directories.last().expect("root directory remains on stack");
        let metadata = current
            .symlink_metadata(name)
            .map_err(CliError::io(format!(
                "failed to inspect an ancestor directory of {}",
                parent_path.display()
            )))?;
        if metadata.file_type().is_symlink() {
            return Err(IoRefusal::SymlinkedAncestorDirectory {
                path: parent_path.display().to_string(),
            }
            .into());
        }
        let mut options = cap_std::fs::OpenOptions::new();
        options
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
        let opened = current
            .open_with(name, &options)
            .map_err(CliError::io(format!(
                "failed to open an ancestor directory of {}",
                parent_path.display()
            )))?;
        directories.push(cap_std::fs::Dir::from_std_file(opened.into_std()));
    }

    Ok(())
}

#[cfg(unix)]
pub(super) fn anchored_directory_from_retained(
    display_path: &FsPath,
    parent_dir: &Arc<cap_std::fs::Dir>,
    file_name: &OsStr,
) -> CliResult<AnchoredDirectory> {
    use cap_std::fs::PermissionsExt;

    let expected_name =
        display_path
            .file_name()
            .ok_or_else(|| IoRefusal::WriteTargetHasNoFileName {
                path: display_path.display().to_string(),
            })?;
    if expected_name != file_name {
        return Err(WriteTargetError::AnchoredNameMismatch {
            path: display_path.display().to_string(),
        }
        .into());
    }
    let parent_display_path = write_target_parent(display_path).to_path_buf();
    let metadata = parent_dir.dir_metadata().map_err(CliError::io(format!(
        "failed to inspect retained parent directory {}",
        parent_display_path.display()
    )))?;
    if !metadata.is_dir() {
        return Err(WriteTargetError::ParentNotADirectory {
            path: parent_display_path.display().to_string(),
        }
        .into());
    }
    if metadata.permissions().mode() & 0o022 != 0 {
        return Err(IoRefusal::WritableParentDirectory {
            path: parent_display_path.display().to_string(),
        }
        .into());
    }
    let identity = FilesystemIdentity::from_cap(&metadata).ok_or_else(|| {
        WriteTargetError::ParentIdentityUnavailable {
            path: parent_display_path.display().to_string(),
        }
    })?;
    let parent = AnchoredDirectory {
        handle: parent_dir.try_clone().map_err(CliError::io(format!(
            "failed to retain parent directory {}",
            parent_display_path.display()
        )))?,
        display_path: parent_display_path,
        identity,
    };
    validate_parent_anchor(&parent).map_err(CliError::io(format!(
        "retained parent no longer matches {}",
        parent.display_path.display()
    )))?;
    Ok(parent)
}

#[cfg(unix)]
pub(super) fn validate_parent_anchor(parent: &AnchoredDirectory) -> io::Result<()> {
    let metadata = fs::symlink_metadata(&parent.display_path)?;
    if metadata.file_type().is_symlink()
        || !metadata.is_dir()
        || file_identity(&metadata)? != parent.identity
    {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!(
                "refusing replaced parent directory {}",
                parent.display_path.display()
            ),
        ));
    }
    Ok(())
}
