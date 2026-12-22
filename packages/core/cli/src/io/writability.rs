use super::*;

#[must_use]
pub fn check_writable(path: PathBuf) -> WritabilityCheck {
    let target_existed = fs::symlink_metadata(&path).is_ok();
    if let Err(refusal) = ensure_writes_are_permitted() {
        return WritabilityCheck {
            target_existed,
            writable: false,
            reason: Some(refusal.chain()),
        };
    }

    // Bounded rather than the file's exact size: a giant existing file would
    // otherwise turn a permission probe into copying gigabytes.
    const PLACEHOLDER_CEILING: u64 = 64 * 1024 * 1024;
    let placeholder_len = fs::metadata(&path)
        .map(|metadata| metadata.len())
        .unwrap_or(0)
        .min(PLACEHOLDER_CEILING);
    let placeholder = "x".repeat(placeholder_len as usize);

    #[cfg(unix)]
    let staged = stage_write_target_with_intent(path, placeholder, None, StagingIntent::Probe);
    #[cfg(not(unix))]
    let staged =
        stage_write_target_portable_with_intent(path, placeholder, None, StagingIntent::Probe);

    match staged {
        Ok(target) => {
            #[cfg(unix)]
            {
                let mut errors = Vec::new();
                cleanup_unapplied_write(&target, &mut errors);
            }
            #[cfg(not(unix))]
            {
                cleanup_unstaged_writes_portable(std::slice::from_ref(&target));
            }
            WritabilityCheck {
                target_existed,
                writable: true,
                reason: None,
            }
        }
        Err(error) => WritabilityCheck {
            target_existed,
            writable: false,
            reason: Some(error.chain()),
        },
    }
}
