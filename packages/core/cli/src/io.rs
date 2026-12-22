#[cfg(unix)]
#[path = "io/commit.rs"]
mod commit;
#[path = "io/guard.rs"]
mod guard;
#[path = "io/read.rs"]
mod read;
#[cfg(unix)]
#[path = "io/stage.rs"]
mod stage;
#[path = "io/writability.rs"]
mod writability;
#[cfg(unix)]
use std::cell::Cell;
use std::collections::BTreeSet;
#[cfg(unix)]
use std::ffi::OsStr;
use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind, IsTerminal, Read, Seek, SeekFrom, Write};
use std::num::NonZeroUsize;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use crate::error::{ArgumentError, CliError, CliResult, IoRefusal, WriteTargetError};

use super::{DialectArg, SourceInput};
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{ParseError, SyntaxTree};
use paredit_core_workspace::fs_identity::FilesystemIdentity;

static STAGED_WRITE_COUNTER: AtomicU64 = AtomicU64::new(0);
const UNIQUE_SIBLING_ATTEMPTS: usize = 128;
#[cfg(unix)]
const CLEANUP_QUARANTINE_NAME: &str = ".paredit.cleanup";
#[cfg(unix)]
const CLEANUP_QUARANTINE_MODE: u32 = 0o700;
/// The compiled-in ceiling on one document read.
///
/// Still the default and no longer the only possible value: a run may lower it
/// with `--max-input-bytes` or `PAREDIT_MAX_INPUT_BYTES`, which is what
/// [`max_source_input_bytes`] resolves. Kept public and unchanged because it
/// is the documented default and several callers quote it as such.
pub const MAX_SOURCE_INPUT_BYTES: u64 = paredit_core_safety::limits::DEFAULT_MAX_INPUT_BYTES;

/// The ceiling on one document read that this invocation actually applies.
///
/// Every production read goes through here rather than through the constant,
/// so lowering the bound reaches stdin, a named file, and a manifest source
/// alike without each of them being told separately.
#[must_use]
pub fn max_source_input_bytes() -> u64 {
    paredit_core_safety::limits::effective().max_input_bytes
}

#[cfg(all(test, unix))]
type BeforeExistingFileOpenHook = (PathBuf, Box<dyn FnOnce()>);

#[cfg(all(test, unix))]
type BeforeExistingTargetReplaceHook = (PathBuf, Box<dyn FnOnce()>);

#[cfg(all(test, unix))]
type BeforeExchangeRestoreHook = (PathBuf, Box<dyn FnOnce()>);

#[cfg(all(test, unix))]
type BeforeArtifactCleanupHook = (PathBuf, Box<dyn FnOnce()>);

#[cfg(all(test, unix))]
type AfterArtifactValidationHook = (PathBuf, Box<dyn FnOnce()>);

#[cfg(all(test, unix))]
thread_local! {
    static BEFORE_EXISTING_FILE_OPEN_HOOK: std::cell::RefCell<Option<BeforeExistingFileOpenHook>> =
        const { std::cell::RefCell::new(None) };
    static BEFORE_EXISTING_TARGET_REPLACE_HOOK: std::cell::RefCell<Option<BeforeExistingTargetReplaceHook>> =
        const { std::cell::RefCell::new(None) };
    static BEFORE_EXCHANGE_RESTORE_HOOK: std::cell::RefCell<Option<BeforeExchangeRestoreHook>> =
        const { std::cell::RefCell::new(None) };
    static BEFORE_ARTIFACT_CLEANUP_HOOK: std::cell::RefCell<Option<BeforeArtifactCleanupHook>> =
        const { std::cell::RefCell::new(None) };
    static AFTER_ARTIFACT_VALIDATION_HOOK: std::cell::RefCell<Option<AfterArtifactValidationHook>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(all(test, unix))]
#[derive(Debug)]
struct BeforeExistingFileOpenHookGuard;

#[cfg(all(test, unix))]
impl Drop for BeforeExistingFileOpenHookGuard {
    fn drop(&mut self) {
        BEFORE_EXISTING_FILE_OPEN_HOOK.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(all(test, unix))]
#[derive(Debug)]
struct BeforeExistingTargetReplaceHookGuard;

#[cfg(all(test, unix))]
impl Drop for BeforeExistingTargetReplaceHookGuard {
    fn drop(&mut self) {
        BEFORE_EXISTING_TARGET_REPLACE_HOOK.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(all(test, unix))]
#[derive(Debug)]
struct BeforeExchangeRestoreHookGuard;

#[cfg(all(test, unix))]
#[derive(Debug)]
struct BeforeArtifactCleanupHookGuard;

#[cfg(all(test, unix))]
#[derive(Debug)]
struct AfterArtifactValidationHookGuard;

#[cfg(all(test, unix))]
impl Drop for BeforeExchangeRestoreHookGuard {
    fn drop(&mut self) {
        BEFORE_EXCHANGE_RESTORE_HOOK.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(all(test, unix))]
impl Drop for BeforeArtifactCleanupHookGuard {
    fn drop(&mut self) {
        BEFORE_ARTIFACT_CLEANUP_HOOK.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(all(test, unix))]
impl Drop for AfterArtifactValidationHookGuard {
    fn drop(&mut self) {
        AFTER_ARTIFACT_VALIDATION_HOOK.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(all(test, unix))]
fn install_before_existing_file_open_hook(
    path: PathBuf,
    action: impl FnOnce() + 'static,
) -> BeforeExistingFileOpenHookGuard {
    BEFORE_EXISTING_FILE_OPEN_HOOK.with(|slot| {
        assert!(
            slot.borrow_mut()
                .replace((path, Box::new(action)))
                .is_none(),
            "only one existing-file open hook may be installed per thread"
        );
    });
    BeforeExistingFileOpenHookGuard
}

#[cfg(all(test, unix))]
fn run_before_existing_file_open_hook(path: &FsPath) {
    let hook = BEFORE_EXISTING_FILE_OPEN_HOOK.with(|slot| slot.borrow_mut().take());
    let Some((expected_path, action)) = hook else {
        return;
    };
    if expected_path == path {
        action();
    } else {
        BEFORE_EXISTING_FILE_OPEN_HOOK.with(|slot| {
            assert!(slot.borrow_mut().replace((expected_path, action)).is_none());
        });
    }
}

#[cfg(all(test, unix))]
fn install_before_existing_target_replace_hook(
    path: PathBuf,
    action: impl FnOnce() + 'static,
) -> BeforeExistingTargetReplaceHookGuard {
    BEFORE_EXISTING_TARGET_REPLACE_HOOK.with(|slot| {
        assert!(
            slot.borrow_mut()
                .replace((path, Box::new(action)))
                .is_none(),
            "only one existing-target replace hook may be installed per thread"
        );
    });
    BeforeExistingTargetReplaceHookGuard
}

#[cfg(all(test, unix))]
fn run_before_existing_target_replace_hook(path: &FsPath) {
    let hook = BEFORE_EXISTING_TARGET_REPLACE_HOOK.with(|slot| slot.borrow_mut().take());
    let Some((expected_path, action)) = hook else {
        return;
    };
    if expected_path == path {
        action();
    } else {
        BEFORE_EXISTING_TARGET_REPLACE_HOOK.with(|slot| {
            assert!(slot.borrow_mut().replace((expected_path, action)).is_none());
        });
    }
}

#[cfg(all(test, unix))]
fn install_before_exchange_restore_hook(
    path: PathBuf,
    action: impl FnOnce() + 'static,
) -> BeforeExchangeRestoreHookGuard {
    BEFORE_EXCHANGE_RESTORE_HOOK.with(|slot| {
        assert!(
            slot.borrow_mut()
                .replace((path, Box::new(action)))
                .is_none(),
            "only one exchange-restore hook may be installed per thread"
        );
    });
    BeforeExchangeRestoreHookGuard
}

#[cfg(all(test, unix))]
fn run_before_exchange_restore_hook(path: &FsPath) {
    let hook = BEFORE_EXCHANGE_RESTORE_HOOK.with(|slot| slot.borrow_mut().take());
    let Some((expected_path, action)) = hook else {
        return;
    };
    if expected_path == path {
        action();
    } else {
        BEFORE_EXCHANGE_RESTORE_HOOK.with(|slot| {
            assert!(slot.borrow_mut().replace((expected_path, action)).is_none());
        });
    }
}

#[cfg(all(test, unix))]
fn install_before_artifact_cleanup_hook(
    path: PathBuf,
    action: impl FnOnce() + 'static,
) -> BeforeArtifactCleanupHookGuard {
    BEFORE_ARTIFACT_CLEANUP_HOOK.with(|slot| {
        assert!(
            slot.borrow_mut()
                .replace((path, Box::new(action)))
                .is_none(),
            "only one artifact cleanup hook may be installed per thread"
        );
    });
    BeforeArtifactCleanupHookGuard
}

#[cfg(all(test, unix))]
fn run_before_artifact_cleanup_hook(path: &FsPath) {
    let hook = BEFORE_ARTIFACT_CLEANUP_HOOK.with(|slot| slot.borrow_mut().take());
    let Some((expected_path, action)) = hook else {
        return;
    };
    if expected_path == path {
        action();
    } else {
        BEFORE_ARTIFACT_CLEANUP_HOOK.with(|slot| {
            assert!(slot.borrow_mut().replace((expected_path, action)).is_none());
        });
    }
}

#[cfg(all(test, unix))]
fn install_after_artifact_validation_hook(
    path: PathBuf,
    action: impl FnOnce() + 'static,
) -> AfterArtifactValidationHookGuard {
    AFTER_ARTIFACT_VALIDATION_HOOK.with(|slot| {
        assert!(
            slot.borrow_mut()
                .replace((path, Box::new(action)))
                .is_none(),
            "only one post-validation hook may be installed per thread"
        );
    });
    AfterArtifactValidationHookGuard
}

#[cfg(all(test, unix))]
fn run_after_artifact_validation_hook(path: &FsPath) {
    let hook = AFTER_ARTIFACT_VALIDATION_HOOK.with(|slot| slot.borrow_mut().take());
    let Some((expected_path, action)) = hook else {
        return;
    };
    if expected_path == path {
        action();
    } else {
        AFTER_ARTIFACT_VALIDATION_HOOK.with(|slot| {
            assert!(slot.borrow_mut().replace((expected_path, action)).is_none());
        });
    }
}

pub use read::read_text_with_limit;

/// The encoding-parameterized half of [`decode_source_bytes`], split out so a
/// test can exercise every branch without touching the process-wide runtime
/// setting.
#[cfg(test)]
use read::decode_source_bytes_as;

pub use read::read_text_file_with_limit;

pub use read::read_text_file_with_expected_target;

pub use read::open_regular_input_file;

/// Restates the `O_NOFOLLOW` refusal in terms of the policy that produced it.
///
/// Opening a symlinked path with `O_NOFOLLOW` fails as `ELOOP`, which surfaces
/// as "too many levels of symbolic links" and reads like a link cycle. The
/// real reason is that paredit only ever opens the regular file it was pointed
/// at, so the caller — not the tool — decides which file a link stands for.
pub use read::read_input_and_dialect;

/// Checks the process deadline before reading `file` (or stdin, when
/// `None`), and counts the read toward "how many inputs have been read" so a
/// timeout's message can say how far the run got.
///
/// Every multi-file report in this tool calls it once per file, so one check
/// here bounds all of them without each workflow having to remember a budget
/// it was never given. Checking *before* the read means an exhausted budget
/// stops work rather than paying for one more read to discover it has
/// already stopped.
///
/// Factored out of [`read_input_dialect_and_tree`] so a caller that needs the
/// raw text without a tree — a multi-error parse scan, for one — still
/// participates in the same budget every other read does, rather than
/// silently opting out of it by not calling that function.
pub use read::check_deadline_for_read;

/// Reads, resolves the dialect for, and parses one input.
pub use read::read_input_dialect_and_tree;

/// [`read_input_dialect_and_tree`], but also captures the [`ExpectedWriteTarget`]
/// needed to write this file back transactionally via
/// [`write_files_with_rollback_expected`]/[`write_files_with_rollback_expected_anchored`].
///
/// Requires a real file (not stdin): a transactional multi-file write is
/// meaningless for a stream with no path to write back to.
pub use read::read_input_dialect_tree_and_expected_target;

/// How many inputs this process has parsed, reported by a timeout so "timed
/// out" can be read as "timed out after 412 files".
static READS_COMPLETED: AtomicU64 = AtomicU64::new(0);

/// Parses a source document with its resolved dialect, naming the input and
/// the error's line/column in the context. The underlying [`ParseError`] keeps
/// the raw byte offset, which feeds directly into `--at`.
pub use read::parse_document;

pub use read::read_file_or_empty;

pub fn write_files_with_rollback<I>(files: I) -> CliResult<()>
where
    I: IntoIterator<Item = (PathBuf, String, Dialect)>,
{
    write_files_with_rollback_inner(
        files
            .into_iter()
            .map(|(path, content, dialect)| (path, content, None, dialect))
            .collect(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpectedWriteTarget {
    identity: FileIdentity,
    digest: [u8; 32],
}

impl ExpectedWriteTarget {
    pub fn from_metadata_and_content(metadata: &fs::Metadata, content: &str) -> io::Result<Self> {
        Self::from_metadata_and_bytes(metadata, content.as_bytes())
    }

    fn from_metadata_and_bytes(metadata: &fs::Metadata, content: &[u8]) -> io::Result<Self> {
        Ok(Self {
            identity: file_identity(metadata)?,
            digest: *blake3::hash(content).as_bytes(),
        })
    }
}

/// The general cross-file transaction primitive: any multi-file `refactor`/`edit`
/// command that reads several files, decides what to rewrite, and needs to
/// publish only the changed ones atomically can call this directly. It is not
/// specific to the `refactor-workflow` package, which is today's only caller.
/// [`read_input_dialect_tree_and_expected_target`] is its read-side counterpart,
/// capturing the `ExpectedWriteTarget` each triple here needs.
pub fn write_files_with_rollback_expected<I>(files: I) -> CliResult<()>
where
    I: IntoIterator<Item = (PathBuf, String, ExpectedWriteTarget, Dialect)>,
{
    write_files_with_rollback_inner(
        files
            .into_iter()
            .map(|(path, content, expected, dialect)| (path, content, Some(expected), dialect))
            .collect(),
    )
}

// Public since the extraction: this was crate-internal, a visibility that
// cannot cross a crate boundary, so the lint applies to it for the first time.
#[derive(Debug)]
pub struct AnchoredExpectedWrite {
    pub display_path: PathBuf,
    pub parent_dir: Arc<cap_std::fs::Dir>,
    pub file_name: OsString,
    pub content: String,
    pub expected: ExpectedWriteTarget,
    pub dialect: Dialect,
}

pub fn write_files_with_rollback_expected_anchored(
    files: Vec<AnchoredExpectedWrite>,
) -> CliResult<()> {
    #[cfg(unix)]
    {
        if let Some(root) = &paredit_core_safety::authority::current().root_guard {
            for file in &files {
                let parent = root
                    .open_directory(write_target_parent(&file.display_path))
                    .map_err(|error| {
                        crate::error::FeatureRefusal::message(
                            crate::diagnosis::ErrorCode::RefusalWriteTarget,
                            error.to_string(),
                        )
                    })?;
                let expected = parent
                    .dir_metadata()
                    .ok()
                    .and_then(|metadata| FilesystemIdentity::from_cap(&metadata));
                let actual = file
                    .parent_dir
                    .dir_metadata()
                    .ok()
                    .and_then(|metadata| FilesystemIdentity::from_cap(&metadata));
                if expected.is_none() || expected != actual {
                    return Err(crate::error::FeatureRefusal::message(
                        crate::diagnosis::ErrorCode::RefusalWriteTarget,
                        "retained parent is outside workspace",
                    )
                    .into());
                }
            }
        }
        validate_write_inputs(
            files
                .iter()
                .map(|file| (&file.display_path, &file.content, file.dialect)),
        )?;
        stage_and_apply(files, |file| {
            let parent = anchored_directory_from_retained(
                &file.display_path,
                &file.parent_dir,
                &file.file_name,
            )?;
            stage_write_target_expected_inner(
                file.display_path,
                file.content,
                Some(file.expected),
                false,
                parent,
                file.file_name,
                StagingIntent::Publish,
            )
        })
    }
    #[cfg(not(unix))]
    {
        // The capability handle (`parent_dir`/`file_name`) is how the unix path
        // re-opens the parent without re-walking a path that a symlink could
        // have redirected in between; cap-std's directory capabilities are not
        // wired up on this platform, so this falls back to plain path-based
        // staging with the same before/after digest guard, just without that
        // extra anchor.
        validate_write_inputs(
            files
                .iter()
                .map(|file| (&file.display_path, &file.content, file.dialect)),
        )?;
        stage_and_apply_portable(
            files
                .into_iter()
                .map(|file| (file.display_path, file.content, Some(file.expected)))
                .collect(),
            |(path, content, expected)| stage_write_target_portable(path, content, expected),
        )
    }
}

fn write_files_with_rollback_inner(
    files: Vec<(PathBuf, String, Option<ExpectedWriteTarget>, Dialect)>,
) -> CliResult<()> {
    validate_write_inputs(
        files
            .iter()
            .map(|(path, content, _, dialect)| (path, content, *dialect)),
    )?;
    write_files_transactionally(
        files
            .into_iter()
            .map(|(path, content, expected, _)| (path, content, expected))
            .collect(),
        StagingIntent::Publish,
    )
}

fn write_files_transactionally(
    files: Vec<(PathBuf, String, Option<ExpectedWriteTarget>)>,
    intent: StagingIntent,
) -> CliResult<()> {
    #[cfg(not(unix))]
    if paredit_core_safety::authority::current()
        .root_guard
        .is_some()
    {
        return Err(crate::error::FeatureRefusal::message(
            crate::diagnosis::ErrorCode::RefusalWriteTarget,
            "rooted writes are unavailable on this platform",
        )
        .into());
    }
    #[cfg(unix)]
    if let Some(root) = &paredit_core_safety::authority::current().root_guard {
        let mut anchored = Vec::with_capacity(files.len());
        for (path, content, expected) in files {
            let name = path
                .file_name()
                .ok_or_else(|| IoRefusal::WriteTargetHasNoFileName {
                    path: path.display().to_string(),
                })?
                .to_owned();
            let directory = root
                .open_directory(write_target_parent(&path))
                .map_err(|error| {
                    crate::error::FeatureRefusal::message(
                        crate::diagnosis::ErrorCode::RefusalWriteTarget,
                        format!("refusing write target {}: {error}", path.display()),
                    )
                })?;
            let parent = anchored_directory_from_retained(&path, &directory, &name)?;
            anchored.push((path, content, expected, parent, name));
        }
        return stage_and_apply(anchored, |(path, content, expected, parent, name)| {
            stage_write_target_expected_inner(path, content, expected, false, parent, name, intent)
        });
    }
    #[cfg(not(unix))]
    {
        stage_and_apply_portable(files, |(path, content, expected)| {
            stage_write_target_portable_with_intent(path, content, expected, intent)
        })
    }
    #[cfg(unix)]
    {
        stage_and_apply(files, |(path, content, expected)| {
            stage_write_target_with_intent(path, content, expected, intent)
        })
    }
}

fn validate_write_inputs<'a>(
    files: impl IntoIterator<Item = (&'a PathBuf, &'a String, Dialect)>,
) -> CliResult<()> {
    let files = files.into_iter().collect::<Vec<_>>();
    reject_duplicate_write_targets(files.iter().map(|(path, _, _)| *path))?;
    // Central invariant: paredit never persists an unbalanced document, no
    // matter which command produced the rewrite.
    let workers = super::worker_count(files.len());
    match first_unparsable_index(&files, workers) {
        None => Ok(()),
        Some(index) => Err(IoRefusal::NamedRewriteDoesNotReparse {
            path: files[index].0.display().to_string(),
        }
        .into()),
    }
}

/// The index of the first member of `files` whose content does not reparse
/// under the dialect it was read in.
///
/// "First" is by input order, never by which thread noticed first. Workers
/// publish failures through an atomic minimum, so a batch with two unparsable
/// members names the earlier one for every worker count, which is what the
/// serial `?` this replaces did.
///
/// A shared cursor dynamically assigns the longest remaining content, matching
/// [`super::analyze_files`]. This prevents a large member from pinning one
/// static chunk while the other workers go idle. Once a failure is known,
/// members after it in input order are skipped because they cannot change the
/// result; lower indices still run and can lower the atomic minimum.
fn first_unparsable_index(
    files: &[(&PathBuf, &String, Dialect)],
    workers: NonZeroUsize,
) -> Option<usize> {
    if workers.get() == 1 || files.is_empty() {
        return files.iter().position(|(_, content, dialect)| {
            SyntaxTree::parse_with_dialect(content, *dialect).is_err()
        });
    }

    let mut claim_order = (0..files.len()).collect::<Vec<_>>();
    claim_order.sort_unstable_by_key(|&index| (std::cmp::Reverse(files[index].1.len()), index));
    let cursor = AtomicUsize::new(0);
    let first_unparsable = AtomicUsize::new(files.len());
    let claim_order = &claim_order;
    let cursor = &cursor;
    let first_unparsable = &first_unparsable;
    std::thread::scope(|scope| {
        for _ in 0..workers.get().min(files.len()) {
            scope.spawn(move || {
                loop {
                    let position = cursor.fetch_add(1, Ordering::Relaxed);
                    let Some(&index) = claim_order.get(position) else {
                        break;
                    };
                    if index >= first_unparsable.load(Ordering::Relaxed) {
                        continue;
                    }
                    if SyntaxTree::parse_with_dialect(files[index].1, files[index].2).is_err() {
                        first_unparsable.fetch_min(index, Ordering::Relaxed);
                    }
                }
            });
        }
    });

    let index = first_unparsable.load(Ordering::Relaxed);
    (index < files.len()).then_some(index)
}

/// The non-unix write path.
///
/// Unix gets a capability-anchored writer that refuses a symlinked parent,
/// preserves ownership/xattrs/ACLs, and re-validates the target by identity at
/// every open (see [`AnchoredDirectory`] and its neighbours below). None of
/// that machinery — `O_NOFOLLOW`, `cap_std` directory handles, POSIX
/// permissions, xattr — has a portable equivalent, so this is deliberately a
/// smaller guarantee: stage every file's new content and (if the target
/// exists) a backup copy first, so a failure partway through never leaves a
/// mix of old and new content on disk, then publish every staged file with
/// [`fs::rename`], which replaces an existing destination on every platform
/// Rust supports. What it does not do: refuse a symlinked target via an
/// open-time flag (checked by `symlink_metadata` instead, which a
/// same-instant swap could still race), preserve extended attributes, or
/// detect a hard-linked target.
#[cfg(any(not(unix), test))]
#[derive(Debug)]
struct PortableStagedWrite {
    path: PathBuf,
    staged_path: PathBuf,
    backup_path: Option<PathBuf>,
    // Held for its `Drop` side effect only; never read.
    #[allow(dead_code)]
    lock: WriteLock,
}

#[cfg(any(not(unix), test))]
struct CreatedSiblingPortable {
    path: PathBuf,
    file: fs::File,
}

#[cfg(any(not(unix), test))]
fn open_exclusive_sibling_portable(
    path: &FsPath,
    suffix: &str,
) -> io::Result<CreatedSiblingPortable> {
    for _ in 0..UNIQUE_SIBLING_ATTEMPTS {
        let candidate = unique_sibling_path(path, suffix);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        match options.open(&candidate) {
            Ok(file) => {
                return Ok(CreatedSiblingPortable {
                    path: candidate,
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

#[cfg(any(not(unix), test))]
fn stage_write_target_portable(
    path: PathBuf,
    content: String,
    expected_original: Option<ExpectedWriteTarget>,
) -> CliResult<PortableStagedWrite> {
    stage_write_target_portable_with_intent(
        path,
        content,
        expected_original,
        StagingIntent::Publish,
    )
}

#[cfg(any(not(unix), test))]
fn stage_write_target_portable_with_intent(
    path: PathBuf,
    content: String,
    expected_original: Option<ExpectedWriteTarget>,
    intent: StagingIntent,
) -> CliResult<PortableStagedWrite> {
    let lock = acquire_portable_write_lock(&path)?;
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(IoRefusal::WriteSymlink {
                path: path.display().to_string(),
            }
            .into());
        }
        Ok(metadata) if !metadata.is_file() => {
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

    let mut original = if metadata.is_some() {
        let mut file = fs::File::open(&path).map_err(CliError::io(format!(
            "failed to open existing target {}",
            path.display()
        )))?;
        let opened_metadata = file.metadata().map_err(CliError::io(format!(
            "failed to inspect open target {}",
            path.display()
        )))?;
        if !opened_metadata.is_file() {
            return Err(IoRefusal::WriteNonRegularFile {
                path: path.display().to_string(),
            }
            .into());
        }
        if let Some(expected_original) = expected_original {
            let opened_identity = file_identity(&opened_metadata)?;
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

    let CreatedSiblingPortable {
        path: staged_path,
        file: mut staged_file,
    } = open_exclusive_sibling_portable(&path, "tmp").map_err(CliError::io(format!(
        "failed to create staging file for {}",
        path.display()
    )))?;
    if let Err(error) = staged_file.write_all(content.as_bytes()) {
        let _ = fs::remove_file(&staged_path);
        return Err(CliError::Io {
            context: format!("failed to stage {}", staged_path.display()),
            source: error,
        });
    }
    if let Some(permissions) = permissions.as_ref() {
        if let Err(error) = staged_file.set_permissions(permissions.clone()) {
            let _ = fs::remove_file(&staged_path);
            return Err(CliError::Io {
                context: format!("failed to copy permissions to {}", staged_path.display()),
                source: error,
            });
        }
    }
    if let Err(error) = staged_file.sync_all() {
        let _ = fs::remove_file(&staged_path);
        return Err(CliError::Io {
            context: format!("failed to sync {}", staged_path.display()),
            source: error,
        });
    }
    drop(staged_file);

    let backup_source = match intent {
        StagingIntent::Publish | StagingIntent::PublishPrivate => original.as_mut(),
        StagingIntent::Probe => None,
    };
    let backup_path = if let Some(original) = backup_source {
        let CreatedSiblingPortable {
            path: backup_path,
            file: mut backup_file,
        } = open_exclusive_sibling_portable(&path, "bak").map_err(CliError::io(format!(
            "failed to create backup for {}",
            path.display()
        )))?;
        // Three sequential steps rather than a combinator chain: each needs a
        // fresh mutable borrow of `original` and/or `backup_file`, and folding
        // them into one `.and_then` chain would ask the borrow checker to hold
        // more than one of those borrows open across the whole expression.
        let backed_up = (|| -> io::Result<()> {
            original.seek(SeekFrom::Start(0))?;
            io::copy(original, &mut backup_file)?;
            backup_file.sync_all()
        })();
        if let Err(error) = backed_up {
            let _ = fs::remove_file(&staged_path);
            let _ = fs::remove_file(&backup_path);
            return Err(CliError::Io {
                context: format!("failed to back up {}", path.display()),
                source: error,
            });
        }
        Some(backup_path)
    } else {
        None
    };

    Ok(PortableStagedWrite {
        path,
        staged_path,
        backup_path,
        lock,
    })
}

#[cfg(any(not(unix), test))]
fn stage_and_apply_portable<T>(
    files: Vec<T>,
    mut stage: impl FnMut(T) -> CliResult<PortableStagedWrite>,
) -> CliResult<()> {
    ensure_writes_are_permitted()?;

    let mut staged = Vec::with_capacity(files.len());
    for file in files {
        match stage(file) {
            Ok(target) => staged.push(target),
            Err(error) => {
                cleanup_unstaged_writes_portable(&staged);
                return Err(error);
            }
        }
    }
    apply_staged_writes_portable(staged)
}

#[cfg(any(not(unix), test))]
fn cleanup_unstaged_writes_portable(staged: &[PortableStagedWrite]) {
    for target in staged {
        let _ = fs::remove_file(&target.staged_path);
        if let Some(backup_path) = target.backup_path.as_ref() {
            let _ = fs::remove_file(backup_path);
        }
    }
}

#[cfg(any(not(unix), test))]
fn apply_staged_writes_portable(staged: Vec<PortableStagedWrite>) -> CliResult<()> {
    for (index, target) in staged.iter().enumerate() {
        if let Err(error) = fs::rename(&target.staged_path, &target.path) {
            restore_published_writes_portable(&staged, index);
            return Err(CliError::Io {
                context: format!("failed to publish {}", target.path.display()),
                source: error,
            });
        }
    }

    for target in &staged {
        if let Some(backup_path) = target.backup_path.as_ref() {
            let _ = fs::remove_file(backup_path);
        }
    }

    Ok(())
}

/// Restores every target already published before `failed_index`, and removes
/// the staged/backup siblings of every target from `failed_index` on (the
/// failed one included, since a failed `rename` may still have partially
/// consumed its source on some platforms).
///
/// Best effort like the rest of this path: a target that came from nothing
/// gets removed rather than restored, and a restore is a plain `rename` with
/// no identity re-check, because there is no portable equivalent of the
/// capability handle the unix path re-validates against.
#[cfg(any(not(unix), test))]
fn restore_published_writes_portable(staged: &[PortableStagedWrite], failed_index: usize) {
    for target in &staged[..failed_index] {
        match target.backup_path.as_ref() {
            Some(backup_path) => {
                let _ = fs::rename(backup_path, &target.path);
            }
            None => {
                let _ = fs::remove_file(&target.path);
            }
        }
    }
    for target in &staged[failed_index..] {
        let _ = fs::remove_file(&target.staged_path);
        if let Some(backup_path) = target.backup_path.as_ref() {
            let _ = fs::remove_file(backup_path);
        }
    }
}

/// The backstop shared by both write paths, checked once per batch before any
/// staging begins.
///
/// `--dry-run`: the argument layer already removes `--write`, which covers
/// the ~80 commands that spell writing that way and leaves them printing a
/// preview. It does *not* cover the ones that spell it differently —
/// `inspect lint --fix` and `--write-baseline` are the live examples — and
/// "nothing is written" has to be true for all of them or it is not a
/// guarantee anyone can rely on. Refusing here rather than silently
/// skipping: a command that reports success without doing what it said would
/// be a worse failure than an error naming the flag responsible.
///
/// `--encoding`: this tool works in UTF-8 internally regardless of what
/// `--encoding` declared, so writing that back out under a non-UTF-8 label
/// without re-encoding would silently change the file's on-disk bytes.
/// Refused for the same reason as dry-run — quietly doing something other
/// than what was asked is worse than naming the conflicting flag.
use guard::*;

#[cfg(unix)]
fn stage_and_apply<T>(
    files: Vec<T>,
    mut stage: impl FnMut(T) -> CliResult<StagedWriteTarget>,
) -> CliResult<()> {
    ensure_writes_are_permitted()?;

    let mut staged = Vec::with_capacity(files.len());
    for file in files {
        match stage(file) {
            Ok(target) => staged.push(target),
            Err(error) => {
                let cleanup_errors = cleanup_unapplied_writes(&staged);
                if cleanup_errors.is_empty() {
                    return Err(error);
                }
                return Err(error.with_cleanup_failure(format!(
                    "staging cleanup also failed: {}",
                    cleanup_errors.join("; ")
                )));
            }
        }
    }
    apply_staged_writes(staged)
}

#[cfg(unix)]
fn apply_staged_writes(staged: Vec<StagedWriteTarget>) -> CliResult<()> {
    for (index, target) in staged.iter().enumerate() {
        if let Err(error) = apply_staged_write(target) {
            let cleanup_errors = rollback_failed_write(&staged, index);
            let apply_error = CliError::Io {
                context: format!("failed to write {}", target.path.display()),
                source: error,
            };
            if cleanup_errors.is_empty() {
                return Err(apply_error);
            }
            return Err(apply_error.with_cleanup_failure(format!(
                "rollback/cleanup also failed: {}",
                cleanup_errors.join("; ")
            )));
        }
    }

    let mut cleanup_errors = Vec::new();
    for target in staged {
        if target.existed {
            remove_backup_for_cleanup(&target, &mut cleanup_errors);
        }
    }

    if !cleanup_errors.is_empty() {
        return Err(CliError::BackupCleanupAfterCommit {
            details: cleanup_errors.join("; "),
        });
    }

    Ok(())
}

pub fn write_file_with_rollback(path: PathBuf, content: String, dialect: Dialect) -> CliResult<()> {
    write_files_with_rollback([(path, content, dialect)])
}

pub(crate) struct ValidatedDocument(String);

impl ValidatedDocument {
    pub(crate) fn new(content: String, dialect: Dialect) -> CliResult<Self> {
        SyntaxTree::parse_with_dialect(&content, dialect)
            .map_err(|_| IoRefusal::RewriteDoesNotReparse)?;
        Ok(Self(content))
    }

    pub(crate) fn text(&self) -> &str {
        &self.0
    }
}

pub(crate) fn write_validated_document(
    path: PathBuf,
    document: ValidatedDocument,
) -> CliResult<()> {
    write_files_transactionally(vec![(path, document.0, None)], StagingIntent::Publish)
}

pub fn write_artifact_with_rollback(path: PathBuf, content: String) -> CliResult<()> {
    write_files_transactionally(vec![(path, content, None)], StagingIntent::PublishPrivate)
}

#[cfg(unix)]
pub fn write_artifact_anchored(
    path: PathBuf,
    parent_dir: Arc<cap_std::fs::Dir>,
    file_name: OsString,
    content: String,
    expected: Option<ExpectedWriteTarget>,
) -> CliResult<()> {
    if let Some(root) = &paredit_core_safety::authority::current().root_guard {
        let checked = root
            .open_directory(write_target_parent(&path))
            .map_err(CliError::io("artifact parent outside authority root"))?;
        let expected_parent = checked
            .dir_metadata()
            .ok()
            .and_then(|m| FilesystemIdentity::from_cap(&m));
        let actual_parent = parent_dir
            .dir_metadata()
            .ok()
            .and_then(|m| FilesystemIdentity::from_cap(&m));
        if expected_parent.is_none() || expected_parent != actual_parent {
            return Err(crate::error::FeatureRefusal::message(
                crate::diagnosis::ErrorCode::RefusalWriteTarget,
                "artifact parent outside authority root",
            )
            .into());
        }
    }
    stage_and_apply(
        vec![(path, parent_dir, file_name, content, expected)],
        |(path, directory, name, content, expected)| {
            let parent = anchored_directory_from_retained(&path, &directory, &name)?;
            stage_write_target_expected_inner(
                path,
                content,
                expected,
                expected.is_none(),
                parent,
                name,
                StagingIntent::PublishPrivate,
            )
        },
    )
}

#[cfg(unix)]
pub fn delete_artifact_anchored(
    path: PathBuf,
    parent_dir: Arc<cap_std::fs::Dir>,
    file_name: OsString,
    expected: ExpectedWriteTarget,
) -> CliResult<()> {
    crate::runtime::check_effect(paredit_core_safety::authority::CommandEffect::CheckpointDelete)?;
    if let Some(root) = &paredit_core_safety::authority::current().root_guard {
        let checked = root
            .open_directory(write_target_parent(&path))
            .map_err(CliError::io("artifact parent outside authority root"))?;
        let allowed = checked
            .dir_metadata()
            .ok()
            .and_then(|m| FilesystemIdentity::from_cap(&m));
        let actual = parent_dir
            .dir_metadata()
            .ok()
            .and_then(|m| FilesystemIdentity::from_cap(&m));
        if allowed.is_none() || allowed != actual {
            return Err(crate::error::FeatureRefusal::message(
                crate::diagnosis::ErrorCode::RefusalWriteTarget,
                "artifact parent outside authority root",
            )
            .into());
        }
    }
    let parent = anchored_directory_from_retained(&path, &parent_dir, &file_name)?;
    validate_file_snapshot(
        &parent,
        &file_name,
        &path,
        expected.identity,
        expected.digest,
        "artifact",
    )
    .map_err(CliError::io("artifact changed before deletion"))?;
    let mut errors = Vec::new();
    remove_file_snapshot_for_cleanup(
        &parent,
        &file_name,
        &path,
        expected.identity,
        expected.digest,
        "artifact",
        &mut errors,
    );
    if !errors.is_empty() {
        return Err(io::Error::other(errors.join("; ")).into());
    }
    Ok(())
}

/// The result of probing whether a write to a target would succeed.
#[derive(Debug, Clone)]
pub struct WritabilityCheck {
    pub target_existed: bool,
    pub writable: bool,
    /// Why the write would be refused. `None` exactly when `writable` is
    /// `true`.
    pub reason: Option<String>,
}

/// Checks whether `path` could be written to right now without changing its contents.
/// On Unix the probe may create a persistent sibling lock file.
///
/// Reuses the exact staging step a real write goes through — the same
/// batch-level refusals ([`ensure_writes_are_permitted`]), the same
/// symlink/regular-file refusals, the same parent-directory permission
/// check, the same write lock, and, because
/// staging writes a same-size placeholder into a sibling file on the same
/// filesystem before ever touching `path` itself, the same evidence of
/// whether there is room for a write of about this size — then discards the
/// staged sibling it created instead of publishing it.
///
/// The backup copy is the one staging step this deliberately skips, via
/// [`StagingIntent::Probe`]: it exists only to roll a publish back, and a
/// probe never publishes. See [`StagingIntent`] for what it used to cost.
///
/// `--dry-run` is checked *first*, before any lock or sibling file. The
/// guarantee that flag makes — nothing is written to disk — has to hold for
/// every path through this module, and a probe that took a lock and wrote a
/// 64 MiB placeholder was not honouring it. Under `--dry-run` (and likewise
/// under a non-UTF-8 `--encoding`) the honest answer is that the write would
/// be refused, which is exactly what a real write would report, so that is
/// what comes back rather than a guess obtained by writing.
pub use writability::check_writable;

#[cfg(unix)]
struct StagedWriteTarget {
    path: PathBuf,
    staged_path: PathBuf,
    backup_path: PathBuf,
    #[cfg(unix)]
    parent: AnchoredDirectory,
    #[cfg(unix)]
    target_name: OsString,
    #[cfg(unix)]
    staged_name: OsString,
    #[cfg(unix)]
    backup_name: OsString,
    existed: bool,
    original_identity: Option<FileIdentity>,
    original_digest: Option<[u8; 32]>,
    #[cfg(unix)]
    original_security: Option<SecurityMetadata>,
    staged_identity: FileIdentity,
    staged_digest: [u8; 32],
    backup_identity: Option<FileIdentity>,
    backup_digest: Option<[u8; 32]>,
    #[cfg(unix)]
    publication_state_uncertain: Cell<bool>,
    /// Held until this value drops, whichever way staging, applying, or
    /// rolling back this target ends. Never read; the `Drop` side effect is
    /// the whole point.
    #[allow(dead_code)]
    lock: WriteLock,
}

#[cfg(unix)]
impl StagedWriteTarget {
    /// Whether a backup copy of the original was actually made.
    ///
    /// True for every existing target staged with [`StagingIntent::Publish`],
    /// and false both for a new target and for a probe, which skips the copy.
    const fn has_backup(&self) -> bool {
        self.backup_identity.is_some()
    }
}

#[cfg(unix)]
#[derive(Clone, Copy)]
struct ExpectedFileSnapshot {
    identity: FileIdentity,
    digest: [u8; 32],
    description: &'static str,
}

#[cfg(unix)]
struct ReplaceFileRequest<'a> {
    parent: &'a AnchoredDirectory,
    source_name: &'a OsStr,
    target_name: &'a OsStr,
    source_path: &'a FsPath,
    target_path: &'a FsPath,
    publication_state_uncertain: Option<&'a Cell<bool>>,
}

#[cfg(unix)]
enum ReplaceTargetExpectation<'a> {
    Missing,
    Existing {
        snapshot: ExpectedFileSnapshot,
        security: &'a SecurityMetadata,
    },
}

#[cfg(unix)]
#[derive(Debug)]
struct AnchoredDirectory {
    handle: cap_std::fs::Dir,
    display_path: PathBuf,
    identity: FileIdentity,
}

#[cfg(unix)]
struct CreatedSibling {
    path: PathBuf,
    name: OsString,
    file: fs::File,
}

#[cfg(unix)]
struct QuarantinedFile {
    directory: AnchoredDirectory,
    name: OsString,
    path: PathBuf,
}

#[cfg(unix)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct SecurityMetadata {
    uid: u32,
    gid: u32,
    mode: u32,
    xattrs: Vec<(OsString, Vec<u8>)>,
    #[cfg(target_os = "macos")]
    acl: Option<crate::shared::macos_acl::SerializedAcl>,
}

type FileIdentity = FilesystemIdentity;

#[cfg(all(test, unix))]
fn stage_write_target(path: PathBuf, content: String) -> CliResult<StagedWriteTarget> {
    stage_write_target_expected(path, content, None)
}

/// Whether a staging run intends to publish what it stages.
///
/// A backup exists for exactly one purpose: restoring the original when a
/// publish fails partway through a batch. [`check_writable`] never publishes,
/// so for it the backup is pure cost — and not a small one, because copying
/// the original is the only step in staging with no size ceiling at all. A
/// 400 MB file measured 27.8 s and ~865 MB of peak disk to answer a question
/// advertised as changing nothing.
#[derive(Clone, Copy, Eq, PartialEq)]
enum StagingIntent {
    /// The staged content is meant to be published; back the original up.
    Publish,
    PublishPrivate,
    /// The staged content will be discarded unread; skip the backup.
    Probe,
}

#[cfg(all(unix, test))]
fn stage_write_target_expected(
    path: PathBuf,
    content: String,
    expected_original: Option<ExpectedWriteTarget>,
) -> CliResult<StagedWriteTarget> {
    stage_write_target_with_intent(path, content, expected_original, StagingIntent::Publish)
}

#[cfg(unix)]
fn stage_write_target_with_intent(
    path: PathBuf,
    content: String,
    expected_original: Option<ExpectedWriteTarget>,
    intent: StagingIntent,
) -> CliResult<StagedWriteTarget> {
    #[cfg(unix)]
    {
        let (parent, target_name) = open_anchored_parent(&path)?;
        stage_write_target_expected_inner(
            path,
            content,
            expected_original,
            false,
            parent,
            target_name,
            intent,
        )
    }
    #[cfg(not(unix))]
    {
        let _ = (path, content, expected_original, intent);
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "transactional writes are unsupported on this platform",
        )
        .into())
    }
}

#[cfg(unix)]
use stage::stage_write_target_expected_inner;

use commit::*;

fn reject_duplicate_write_targets<'a>(
    files: impl IntoIterator<Item = &'a PathBuf>,
) -> CliResult<()> {
    let mut seen = BTreeSet::new();
    for path in files {
        let identity = write_target_identity(path);
        if !seen.insert(identity) {
            return Err(IoRefusal::DuplicateWriteTarget {
                path: path.display().to_string(),
            }
            .into());
        }
    }
    Ok(())
}

/// Returns the directory that contains `path`.
///
/// `FsPath::parent` yields `Some("")` — not `None` — for a bare relative file
/// name such as `source.lisp`, and the empty path cannot be opened or
/// canonicalized. Both the empty and the absent parent denote the current
/// directory, so they collapse onto `.` here.
fn write_target_parent(path: &FsPath) -> &FsPath {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => FsPath::new("."),
    }
}

fn write_target_identity(path: &FsPath) -> PathBuf {
    if let Ok(identity) = fs::canonicalize(path) {
        return identity;
    }

    let Some(file_name) = path.file_name() else {
        return path.to_path_buf();
    };
    fs::canonicalize(write_target_parent(path))
        .ok()
        .map_or_else(|| path.to_path_buf(), |parent| parent.join(file_name))
}

#[cfg(unix)]
fn cleanup_unapplied_writes(targets: &[StagedWriteTarget]) -> Vec<String> {
    let mut errors = Vec::new();
    for target in targets {
        cleanup_unapplied_write(target, &mut errors);
    }
    errors
}

#[allow(unsafe_code)]
#[cfg(unix)]
fn open_cleanup_quarantine(parent: &AnchoredDirectory) -> io::Result<AnchoredDirectory> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd as _, FromRawFd as _};
    use std::os::unix::ffi::OsStrExt as _;

    validate_parent_anchor(parent)?;

    let name = CString::new(OsStr::new(CLEANUP_QUARANTINE_NAME).as_bytes()).map_err(|_| {
        io::Error::new(
            ErrorKind::InvalidInput,
            "cleanup quarantine name contains NUL",
        )
    })?;
    let parent_fd = parent.handle.as_raw_fd();
    let created = match unsafe {
        libc::mkdirat(
            parent_fd,
            name.as_ptr(),
            CLEANUP_QUARANTINE_MODE as libc::mode_t,
        )
    } {
        0 => true,
        _ => {
            let error = io::Error::last_os_error();
            if error.kind() == ErrorKind::AlreadyExists {
                false
            } else {
                return Err(io::Error::new(
                    error.kind(),
                    format!(
                        "failed to create cleanup quarantine under {}: {error}",
                        parent.display_path.display()
                    ),
                ));
            }
        }
    };

    let fd = unsafe {
        libc::openat(
            parent_fd,
            name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        let error = io::Error::last_os_error();
        return Err(io::Error::new(
            error.kind(),
            format!(
                "failed to open cleanup quarantine without following links under {}: {error}",
                parent.display_path.display()
            ),
        ));
    }
    let file = unsafe { fs::File::from_raw_fd(fd) };
    if created
        && unsafe { libc::fchmod(file.as_raw_fd(), CLEANUP_QUARANTINE_MODE as libc::mode_t) } != 0
    {
        let error = io::Error::last_os_error();
        return Err(io::Error::new(
            error.kind(),
            format!(
                "failed to set cleanup quarantine mode under {}: {error}",
                parent.display_path.display()
            ),
        ));
    }

    let handle = cap_std::fs::Dir::from_std_file(file);
    let metadata = handle.dir_metadata()?;
    let identity = FilesystemIdentity::from_cap(&metadata).ok_or_else(|| {
        io::Error::new(
            ErrorKind::Unsupported,
            "stable filesystem identity is unavailable for cleanup quarantine",
        )
    })?;
    let quarantine = AnchoredDirectory {
        handle,
        display_path: parent.display_path.join(CLEANUP_QUARANTINE_NAME),
        identity,
    };
    validate_cleanup_quarantine_anchor(parent, &quarantine)?;
    Ok(quarantine)
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn effective_user_id() -> u32 {
    // SAFETY: geteuid has no preconditions and does not dereference memory.
    unsafe { libc::geteuid() }
}

#[cfg(unix)]
fn validate_cleanup_quarantine_anchor(
    parent: &AnchoredDirectory,
    quarantine: &AnchoredDirectory,
) -> io::Result<()> {
    use cap_std::fs::{MetadataExt as _, PermissionsExt as _};

    validate_parent_anchor(parent)?;
    let entry_metadata = parent
        .handle
        .symlink_metadata(OsStr::new(CLEANUP_QUARANTINE_NAME))?;
    let retained_metadata = quarantine.handle.dir_metadata()?;
    let entry_identity = FilesystemIdentity::from_cap(&entry_metadata);
    let retained_identity = FilesystemIdentity::from_cap(&retained_metadata);
    let entry_is_valid = !entry_metadata.file_type().is_symlink()
        && entry_metadata.is_dir()
        && entry_metadata.permissions().mode() & 0o7777 == CLEANUP_QUARANTINE_MODE
        && entry_identity == Some(quarantine.identity);
    let retained_is_valid = retained_metadata.is_dir()
        && retained_metadata.permissions().mode() & 0o7777 == CLEANUP_QUARANTINE_MODE
        && retained_identity == Some(quarantine.identity);
    if !entry_is_valid || !retained_is_valid {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!(
                "refusing changed cleanup quarantine {}",
                quarantine.display_path.display()
            ),
        ));
    }

    let effective_owner = effective_user_id();
    if entry_metadata.uid() != effective_owner || retained_metadata.uid() != effective_owner {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            format!(
                "refusing cleanup quarantine {} not owned by the effective user",
                quarantine.display_path.display()
            ),
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn move_file_to_cleanup_quarantine(
    parent: &AnchoredDirectory,
    source_name: &OsStr,
    source_path: &FsPath,
    description: &str,
) -> io::Result<QuarantinedFile> {
    let quarantine = open_cleanup_quarantine(parent).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "could not open a trusted cleanup quarantine for {description} at public path {}; the public recovery entry was not moved or removed: {error}",
                source_path.display()
            ),
        )
    })?;

    for _ in 0..UNIQUE_SIBLING_ATTEMPTS {
        validate_cleanup_quarantine_anchor(parent, &quarantine)?;
        let sequence = STAGED_WRITE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let quarantine_name = OsString::from(format!("artifact-{}-{sequence}", std::process::id()));
        let quarantine_path = quarantine.display_path.join(&quarantine_name);
        match rename_directory_entry_between_directories_no_replace(
            parent,
            source_name,
            &quarantine,
            &quarantine_name,
        ) {
            Ok(()) => {
                if let Err(error) = validate_cleanup_quarantine_anchor(parent, &quarantine) {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        format!(
                            "moved {description} out of public path {} but cleanup quarantine {} changed; recovery location is uncertain and no file was removed: {error}",
                            source_path.display(),
                            quarantine_path.display()
                        ),
                    ));
                }
                if let Err(error) = sync_parent_directory(parent, source_path) {
                    return Err(io::Error::new(
                        error.kind(),
                        format!(
                            "moved {description} from public path {} to retained recovery path {} but failed to sync the public directory; no file was removed: {error}",
                            source_path.display(),
                            quarantine_path.display()
                        ),
                    ));
                }
                if let Err(error) = sync_parent_directory(&quarantine, &quarantine.display_path) {
                    return Err(io::Error::new(
                        error.kind(),
                        format!(
                            "moved {description} from public path {} to retained recovery path {} but failed to sync the cleanup quarantine; no file was removed: {error}",
                            source_path.display(),
                            quarantine_path.display()
                        ),
                    ));
                }
                return Ok(QuarantinedFile {
                    directory: quarantine,
                    name: quarantine_name,
                    path: quarantine_path,
                });
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!(
                        "failed to move {description} from public path {} into retained cleanup quarantine {}; public recovery entry was not removed: {error}",
                        source_path.display(),
                        quarantine.display_path.display()
                    ),
                ));
            }
        }
    }

    Err(io::Error::new(
        ErrorKind::AlreadyExists,
        format!(
            "cleanup quarantine collision limit reached for {description} {}; public recovery entry was not removed",
            source_path.display()
        ),
    ))
}

#[cfg(unix)]
fn remove_quarantined_file(
    parent: &AnchoredDirectory,
    quarantined: &QuarantinedFile,
) -> io::Result<()> {
    validate_cleanup_quarantine_anchor(parent, &quarantined.directory)?;
    // Unix has no expected-inode unlink; mode 0700 cannot exclude an active same-UID process.
    quarantined
        .directory
        .handle
        .remove_file(&quarantined.name)?;
    sync_parent_directory(&quarantined.directory, &quarantined.path)
}

#[cfg(unix)]
fn target_symlink_metadata(
    parent: &AnchoredDirectory,
    name: &OsStr,
    _path: &FsPath,
) -> io::Result<cap_std::fs::Metadata> {
    parent.handle.symlink_metadata(name)
}

#[cfg(unix)]
fn snapshot_identity(metadata: &cap_std::fs::Metadata) -> io::Result<FileIdentity> {
    FilesystemIdentity::from_cap(metadata).ok_or_else(stable_identity_unavailable)
}

#[cfg(unix)]
fn open_existing_file_at(
    #[cfg(unix)] parent: &AnchoredDirectory,
    #[cfg(unix)] name: &OsStr,
    _path: &FsPath,
) -> io::Result<fs::File> {
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;

        let mut options = cap_std::fs::OpenOptions::new();
        options
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC);
        parent
            .handle
            .open_with(name, &options)
            .map(cap_std::fs::File::into_std)
    }
    #[cfg(not(unix))]
    {
        let mut options = fs::OpenOptions::new();
        options.read(true);
        options.open(_path)
    }
}

#[cfg(all(test, unix))]
fn open_exclusive_file(path: &FsPath) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path)
}

#[cfg(all(test, unix))]
#[allow(dead_code)]
fn open_existing_file(path: &FsPath) -> io::Result<fs::File> {
    fs::File::open(path)
}

fn file_identity(metadata: &fs::Metadata) -> io::Result<FileIdentity> {
    FilesystemIdentity::from_std(metadata).ok_or_else(stable_identity_unavailable)
}

fn stable_identity_unavailable() -> io::Error {
    io::Error::new(
        ErrorKind::Unsupported,
        "stable filesystem identity is unavailable",
    )
}

#[cfg(unix)]
fn validate_target_unchanged(target: &StagedWriteTarget) -> io::Result<()> {
    match target.original_identity {
        Some(identity) => {
            let digest = target.original_digest.ok_or_else(|| {
                io::Error::new(ErrorKind::InvalidData, "missing original content digest")
            })?;
            let file = validate_file_snapshot(
                #[cfg(unix)]
                &target.parent,
                #[cfg(unix)]
                &target.target_name,
                &target.path,
                identity,
                digest,
                "target",
            )?;
            #[cfg(unix)]
            {
                let opened_metadata = file.metadata()?;
                use std::os::unix::fs::MetadataExt;
                if opened_metadata.nlink() != 1 {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        format!("refusing hard-linked target {}", target.path.display()),
                    ));
                }
                let current = read_security_metadata(&file)?;
                if target.original_security.as_ref() != Some(&current) {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        format!(
                            "refusing target with changed security metadata {}",
                            target.path.display()
                        ),
                    ));
                }
            }
            Ok(())
        }
        None => match target_symlink_metadata(
            #[cfg(unix)]
            &target.parent,
            #[cfg(unix)]
            &target.target_name,
            &target.path,
        ) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Ok(_) => Err(io::Error::new(
                ErrorKind::AlreadyExists,
                format!(
                    "refusing to overwrite target created after staging {}",
                    target.path.display()
                ),
            )),
            Err(error) => Err(error),
        },
    }
}

/// Extended-attribute support is filesystem-dependent: tmpfs without
/// `CONFIG_TMPFS_XATTR`, some network filesystems, and sandboxed build
/// environments reject `*listxattr`/`*getxattr` with `ENOTSUP`/`EOPNOTSUPP`
/// (or `ENOSYS`). Preserving security metadata is best-effort, so treat "this
/// filesystem has no xattr support" as "no extended attributes" instead of
/// failing every write.
#[cfg(unix)]
fn is_xattr_unsupported(error: &io::Error) -> bool {
    if error.kind() == ErrorKind::Unsupported {
        return true;
    }
    matches!(
        error.raw_os_error(),
        Some(code) if code == libc::ENOTSUP || code == libc::EOPNOTSUPP || code == libc::ENOSYS
    )
}

#[cfg(unix)]
fn list_xattr_names(file: &fs::File) -> io::Result<Vec<OsString>> {
    use xattr::FileExt;

    match file.list_xattr() {
        Ok(names) => Ok(names.collect()),
        Err(error) if is_xattr_unsupported(&error) => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn read_security_metadata(file: &fs::File) -> io::Result<SecurityMetadata> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use xattr::FileExt;

    let metadata = file.metadata()?;
    let mut names = list_xattr_names(file)?;
    names.sort_unstable();
    let mut xattrs = Vec::with_capacity(names.len());
    for name in names {
        let value = file.get_xattr(&name)?.ok_or_else(|| {
            io::Error::new(
                ErrorKind::InvalidData,
                format!("extended attribute {name:?} changed while being read"),
            )
        })?;
        xattrs.push((name, value));
    }
    Ok(SecurityMetadata {
        uid: metadata.uid(),
        gid: metadata.gid(),
        mode: metadata.permissions().mode() & 0o7777,
        xattrs,
        #[cfg(target_os = "macos")]
        acl: crate::shared::macos_acl::read_acl(file)?,
    })
}

#[cfg(unix)]
fn apply_security_metadata(
    destination: &fs::File,
    permissions: Option<&fs::Permissions>,
    expected: &SecurityMetadata,
) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    use xattr::FileExt;

    if let Some(permissions) = permissions {
        destination.set_permissions(permissions.clone())?;
    }
    let metadata = destination.metadata()?;
    if metadata.uid() != expected.uid || metadata.gid() != expected.gid {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            format!(
                "cannot preserve owner/group (expected {}:{}, got {}:{})",
                expected.uid,
                expected.gid,
                metadata.uid(),
                metadata.gid()
            ),
        ));
    }

    let expected_names = expected
        .xattrs
        .iter()
        .map(|(name, _)| name)
        .collect::<BTreeSet<_>>();
    for name in list_xattr_names(destination)? {
        if !expected_names.contains(&name) {
            destination.remove_xattr(&name)?;
        }
    }
    for (name, value) in &expected.xattrs {
        destination.set_xattr(name, value)?;
    }
    #[cfg(target_os = "macos")]
    crate::shared::macos_acl::write_acl(destination, expected.acl.as_ref())?;

    let actual = read_security_metadata(destination)?;
    if &actual != expected {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "security metadata did not round-trip exactly",
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn validate_path_identity(
    #[cfg(unix)] parent: &AnchoredDirectory,
    #[cfg(unix)] name: &OsStr,
    path: &FsPath,
    expected: FileIdentity,
    description: &str,
) -> io::Result<()> {
    let metadata = target_symlink_metadata(
        #[cfg(unix)]
        parent,
        #[cfg(unix)]
        name,
        path,
    )?;
    if metadata.file_type().is_symlink()
        || !metadata.file_type().is_file()
        || snapshot_identity(&metadata)? != expected
    {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("refusing replaced {description} {}", path.display()),
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn validate_file_snapshot(
    #[cfg(unix)] parent: &AnchoredDirectory,
    #[cfg(unix)] name: &OsStr,
    path: &FsPath,
    expected_identity: FileIdentity,
    expected_digest: [u8; 32],
    description: &str,
) -> io::Result<fs::File> {
    validate_path_identity(
        #[cfg(unix)]
        parent,
        #[cfg(unix)]
        name,
        path,
        expected_identity,
        description,
    )?;
    #[cfg(test)]
    run_before_existing_file_open_hook(path);
    let mut file = open_existing_file_at(
        #[cfg(unix)]
        parent,
        #[cfg(unix)]
        name,
        path,
    )?;
    let metadata = file.metadata()?;
    if !metadata.file_type().is_file() || file_identity(&metadata)? != expected_identity {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("refusing replaced {description} {}", path.display()),
        ));
    }
    let actual_digest = digest_reader(&mut file)?;
    if actual_digest != expected_digest {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!(
                "refusing {description} with changed content {}",
                path.display()
            ),
        ));
    }
    validate_path_identity(
        #[cfg(unix)]
        parent,
        #[cfg(unix)]
        name,
        path,
        expected_identity,
        description,
    )?;
    if file_identity(&file.metadata()?)? != expected_identity {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("refusing replaced {description} {}", path.display()),
        ));
    }
    Ok(file)
}

fn digest_reader(reader: &mut impl Read) -> io::Result<[u8; 32]> {
    let mut hasher = blake3::Hasher::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return Ok(*hasher.finalize().as_bytes()),
            Ok(read) => {
                hasher.update(&buffer[..read]);
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

#[cfg(unix)]
fn snapshot_open_artifact_for_cleanup(file: &mut fs::File) -> io::Result<(FileIdentity, [u8; 32])> {
    let identity = file_identity(&file.metadata()?)?;
    file.seek(SeekFrom::Start(0))?;
    let digest = digest_reader(file)?;
    Ok((identity, digest))
}

fn unique_sibling_path(path: &FsPath, suffix: &str) -> PathBuf {
    let counter = STAGED_WRITE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("paredit");
    path.with_file_name(format!(".{file_name}.paredit-{suffix}-{pid}-{counter}"))
}

#[cfg(test)]
#[path = "io/tests.rs"]
mod tests;
