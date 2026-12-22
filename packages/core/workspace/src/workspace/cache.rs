//! An opt-in cache for the *result* of discovery.
//!
//! Discovery is not the expensive part of a lint run — parsing is — so this is
//! not a general speed-up and is deliberately not on by default. It exists for
//! the case where the walk genuinely dominates: a tree with tens of thousands
//! of entries, scanned repeatedly by an editor or an agent that runs several
//! commands in a row over the same roots.
//!
//! The design constraint is that a stale hit is far worse than a miss. A tool
//! whose entire value is not silently doing the wrong thing must not report a
//! clean result over a file set that no longer exists. So:
//!
//! * the key covers every option that can change the answer, and a format
//!   version that is bumped whenever the entry shape changes;
//! * validation re-stats every directory the walk listed, comparing both its
//!   mtime and its entry count — a coarse filesystem timestamp can hide a
//!   same-second rename, and the count catches it;
//! * every ignore file that contributed patterns is stamped by mtime and
//!   length, because editing a `.gitignore` changes the result without
//!   changing any directory's mtime;
//! * anything unexpected — a missing directory, an unparsable entry, a version
//!   mismatch, an I/O error — is a miss, never an error.
//!
//! Writes go through a temporary file and a rename, so two concurrent runs
//! cannot leave a half-written entry behind.
//!
//! One consequence of validating by directory identity is worth knowing: a
//! cache directory placed *inside* a scanned root invalidates its own first
//! entry, because creating it changes the root's mtime and entry count after
//! the walk recorded them. It converges on the next run — the directory then
//! already exists and only the entry file inside it changes — but a cache kept
//! outside the roots avoids the wasted run entirely.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

use serde::Deserialize;
use serde_json::{Value, json};

use super::error::WorkspaceError;
use super::types::{WorkspaceDiscovery, WorkspaceDiscoveryOptions};

/// Bumped whenever a cached entry's shape or the meaning of a field changes.
///
/// An older paredit must not read a newer entry and vice versa; the version is
/// part of both the file contents and the key, so a mismatch is a plain miss.
const CACHE_FORMAT_VERSION: u32 = 1;

/// The largest cache entry that will be read back.
const MAX_CACHE_ENTRY_BYTES: u64 = 64 * 1024 * 1024;

/// A directory holding cached discovery results.
#[derive(Clone, Debug)]
pub struct DiscoveryCache {
    directory: PathBuf,
    capability: Option<Arc<cap_std::fs::Dir>>,
}

/// Whether a lookup hit, and why it missed if it did not.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CacheOutcome {
    /// The entry was reused.
    Hit,
    /// No entry existed for this key.
    Missing,
    /// An entry existed but the tree had changed under it.
    Stale,
    /// An entry existed but could not be read or understood.
    Unusable,
}

impl CacheOutcome {
    /// A stable identifier for JSON output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hit => "hit",
            Self::Missing => "missing",
            Self::Stale => "stale",
            Self::Unusable => "unusable",
        }
    }

    /// Whether the cached answer was used.
    #[must_use]
    pub const fn is_hit(self) -> bool {
        matches!(self, Self::Hit)
    }
}

/// What a cache hit restores.
#[derive(Clone, Debug)]
pub struct CachedDiscovery {
    /// The selected files, in the order discovery produced them.
    pub files: Vec<PathBuf>,
    /// Their canonical paths, so a hit need not re-canonicalise every file.
    pub canonical_files: Vec<PathBuf>,
    /// Files grouped by the repository containing them.
    pub repositories: BTreeMap<PathBuf, Vec<PathBuf>>,
    /// Files no repository contains.
    pub files_outside_repositories: Vec<PathBuf>,
    /// The ignore files that governed the result.
    pub ignore_files_read: Vec<PathBuf>,
    /// The skip counters, in the order [`skip_counter_names`] gives.
    pub skipped: [usize; 9],
    /// How many directory entries the recorded walk looked at.
    pub visited_entry_count: usize,
}

impl CachedDiscovery {
    /// One skip counter by name, or `0` for a name this entry does not carry.
    ///
    /// By name rather than by index so a counter added to the middle of
    /// [`skip_counter_names`] cannot silently shift every later reading.
    #[must_use]
    pub fn skipped_count(&self, name: &str) -> usize {
        skip_counter_names()
            .iter()
            .position(|counter| *counter == name)
            .and_then(|index| self.skipped.get(index).copied())
            .unwrap_or(0)
    }
}

/// The skip counters a cache entry carries, in a fixed order.
///
/// Named rather than positional in the stored JSON: a counter added in the
/// middle of the list would otherwise silently shift every later value, and the
/// format version alone would not catch a shift that still parses.
#[must_use]
pub const fn skip_counter_names() -> [&'static str; 9] {
    [
        "unknown",
        "hidden",
        "generated",
        "symlink",
        "excluded",
        "ignored",
        "glob",
        "symlink_escaped",
        "symlink_cycle",
    ]
}

impl DiscoveryCache {
    /// Opens (without creating) a cache rooted at `directory`.
    #[must_use]
    pub const fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            capability: None,
        }
    }

    #[must_use]
    pub const fn rooted(directory: PathBuf, capability: Arc<cap_std::fs::Dir>) -> Self {
        Self {
            directory,
            capability: Some(capability),
        }
    }

    /// The directory entries are stored in.
    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// The content-addressed file name for one set of options.
    ///
    /// Everything that can change which files are selected goes into the hash.
    /// Anything left out would let two different requests share one entry,
    /// which is the failure this whole module exists to avoid.
    #[must_use]
    pub fn key(&self, options: &WorkspaceDiscoveryOptions) -> String {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&CACHE_FORMAT_VERSION.to_le_bytes());
        for root in &options.roots {
            // Canonical where possible: `.` and an absolute path to the same
            // directory must not be two entries with two different answers.
            let canonical = fs::canonicalize(root).unwrap_or_else(|_| root.clone());
            hasher.update(canonical.as_os_str().as_encoded_bytes());
            hasher.update(b"\0");
        }
        hasher.update(b"|flags|");
        for flag in [
            options.include_unknown,
            options.include_hidden,
            options.include_generated,
            options.ignore.respect_gitignore,
            options.ignore.respect_pareditignore,
            options.symlinks.follows(),
        ] {
            hasher.update(&[u8::from(flag)]);
        }
        hasher.update(b"|depth|");
        hasher.update(&options.max_depth.unwrap_or(usize::MAX).to_le_bytes());
        hasher.update(b"|exclude|");
        for exclude in &options.exclude {
            hasher.update(exclude.as_os_str().as_encoded_bytes());
            hasher.update(b"\0");
        }
        hasher.update(b"|include-globs|");
        for pattern in options.include_globs.patterns() {
            hasher.update(pattern.source().as_bytes());
            hasher.update(b"\0");
        }
        hasher.update(b"|exclude-globs|");
        for pattern in options.exclude_globs.patterns() {
            hasher.update(pattern.source().as_bytes());
            hasher.update(b"\0");
        }
        format!("{}.json", hasher.finalize().to_hex())
    }

    fn entry_path(&self, options: &WorkspaceDiscoveryOptions) -> PathBuf {
        self.directory.join(self.key(options))
    }

    /// Returns the cached result for `options`, if it is still valid.
    ///
    /// Never fails: every problem is reported as a miss, because falling back
    /// to a fresh walk is always correct and erroring out never is.
    #[must_use]
    pub fn lookup(
        &self,
        options: &WorkspaceDiscoveryOptions,
    ) -> (CacheOutcome, Option<CachedDiscovery>) {
        if let Some(dir) = &self.capability {
            let name = self.key(options);
            let Ok(mut file) = paredit_core_safety::authority::strict_open(dir, Path::new(&name))
            else {
                return (CacheOutcome::Missing, None);
            };
            if file
                .metadata()
                .map_or(true, |metadata| metadata.len() > MAX_CACHE_ENTRY_BYTES)
            {
                return (CacheOutcome::Unusable, None);
            }
            let mut contents = String::new();
            use std::io::Read as _;
            if std::io::Read::by_ref(&mut file)
                .take(MAX_CACHE_ENTRY_BYTES + 1)
                .read_to_string(&mut contents)
                .is_err()
                || contents.len() as u64 > MAX_CACHE_ENTRY_BYTES
            {
                return (CacheOutcome::Unusable, None);
            }
            return self.decode_authenticated(options, &contents);
        }
        let path = self.entry_path(options);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(_) => return (CacheOutcome::Missing, None),
        };
        if !metadata.is_file() || metadata.len() > MAX_CACHE_ENTRY_BYTES {
            return (CacheOutcome::Unusable, None);
        }
        let Ok(contents) = fs::read_to_string(&path) else {
            return (CacheOutcome::Unusable, None);
        };
        self.decode_authenticated(options, &contents)
    }

    fn authenticator(
        &self,
    ) -> std::io::Result<paredit_core_safety::cache_auth::CacheAuthenticator> {
        let dir = if let Some(dir) = &self.capability {
            dir.try_clone()?
        } else {
            cap_std::fs::Dir::open_ambient_dir(&self.directory, cap_std::ambient_authority())?
        };
        paredit_core_safety::cache_auth::CacheAuthenticator::open(
            &dir,
            &self.directory,
            self.capability.is_some(),
        )
    }

    fn decode_authenticated(
        &self,
        options: &WorkspaceDiscoveryOptions,
        contents: &str,
    ) -> (CacheOutcome, Option<CachedDiscovery>) {
        let Some((tag, payload)) = contents.split_once('\n') else {
            return (CacheOutcome::Unusable, None);
        };
        let Ok(authenticator) = self.authenticator() else {
            return (CacheOutcome::Unusable, None);
        };
        if !authenticator.verify(&self.key(options), payload.as_bytes(), tag) {
            return (CacheOutcome::Unusable, None);
        }
        decode_lookup(payload)
    }

    /// Stores `discovery` under the key for `options`.
    ///
    /// Writes to a sibling temporary file and renames it into place, so a
    /// concurrent reader sees either the old entry or the new one.
    pub fn store(
        &self,
        options: &WorkspaceDiscoveryOptions,
        discovery: &WorkspaceDiscovery,
    ) -> Result<(), WorkspaceError> {
        if self.capability.is_none() {
            fs::create_dir_all(&self.directory).map_err(|source| WorkspaceError::Io {
                context: format!("failed to create {}", self.directory.display()),
                source,
            })?;
        }

        let entry = write_entry(discovery);
        let payload = serde_json::to_string(&entry).map_err(|error| WorkspaceError::Io {
            context: "failed to encode the discovery cache entry".to_owned(),
            source: std::io::Error::other(error.to_string()),
        })?;
        let authenticator = self.authenticator().map_err(|source| WorkspaceError::Io {
            context: "failed to initialize discovery cache authentication".to_owned(),
            source,
        })?;
        let rendered = format!(
            "{}\n{payload}",
            authenticator.sign(&self.key(options), payload.as_bytes())
        );

        if let Some(dir) = &self.capability {
            let name = self.key(options);
            let mut options = cap_std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            let mut staged = None;
            for _ in 0..128 {
                let counter = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
                let temporary = format!(".{name}.{}.{counter}.tmp", std::process::id());
                match dir.open_with(&temporary, &options) {
                    Ok(file) => {
                        staged = Some((temporary, file));
                        break;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(source) => {
                        return Err(WorkspaceError::Io {
                            context: "failed to write discovery cache".to_owned(),
                            source,
                        });
                    }
                }
            }
            let (temporary, mut file) = staged.ok_or_else(|| WorkspaceError::Io {
                context: "failed to write discovery cache".to_owned(),
                source: std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "staging names exhausted",
                ),
            })?;
            file.write_all(rendered.as_bytes()).map_err(|source| {
                let _ = dir.remove_file(&temporary);
                WorkspaceError::Io {
                    context: "failed to write discovery cache".to_owned(),
                    source,
                }
            })?;
            return dir.rename(&temporary, dir, &name).map_err(|source| {
                let _ = dir.remove_file(&temporary);
                WorkspaceError::Io {
                    context: "failed to install discovery cache".to_owned(),
                    source,
                }
            });
        }

        let final_path = self.entry_path(options);
        // The temporary name carries the process id so two concurrent runs
        // never write the same scratch file.
        let temporary =
            self.directory
                .join(format!(".{}.{}.tmp", self.key(options), std::process::id()));
        fs::write(&temporary, rendered).map_err(|source| WorkspaceError::Io {
            context: format!("failed to write {}", temporary.display()),
            source,
        })?;
        fs::rename(&temporary, &final_path).map_err(|source| {
            let _ = fs::remove_file(&temporary);
            WorkspaceError::Io {
                context: format!("failed to install {}", final_path.display()),
                source,
            }
        })?;
        Ok(())
    }

    /// Removes every entry, returning how many were deleted.
    pub fn clear(&self) -> Result<usize, WorkspaceError> {
        if let Some(dir) = &self.capability {
            let mut removed = 0;
            let entries = dir.entries().map_err(|source| WorkspaceError::Io {
                context: "failed to list discovery cache".to_owned(),
                source,
            })?;
            for entry in entries {
                let entry = entry.map_err(|source| WorkspaceError::Io {
                    context: "failed to list discovery cache".to_owned(),
                    source,
                })?;
                let name = entry.file_name();
                if Path::new(&name)
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s == "json" || s == "tmp")
                {
                    dir.remove_file(&name)
                        .map_err(|source| WorkspaceError::Io {
                            context: "failed to clear discovery cache".to_owned(),
                            source,
                        })?;
                    removed += 1;
                }
            }
            return Ok(removed);
        }
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(source) => {
                return Err(WorkspaceError::Io {
                    context: format!("failed to list {}", self.directory.display()),
                    source,
                });
            }
        };
        let mut removed = 0;
        for entry in entries {
            let entry = entry.map_err(|source| WorkspaceError::Io {
                context: format!("failed to list {}", self.directory.display()),
                source,
            })?;
            let path = entry.path();
            let is_entry = path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension == "json" || extension == "tmp");
            if is_entry && fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum CacheField<T> {
    Valid(T),
    Invalid(serde::de::IgnoredAny),
}

impl<T> CacheField<T> {
    const fn value(&self) -> Option<&T> {
        match self {
            Self::Valid(value) => Some(value),
            Self::Invalid(_) => None,
        }
    }
}

struct CacheEntry {
    format_version: Option<CacheField<u64>>,
    directories: Option<CacheField<Vec<CachedDirectory>>>,
    ignore_files: Option<CacheField<Vec<CachedIgnoreFile>>>,
    files: Option<CacheField<Vec<PathBuf>>>,
    canonical_files: Option<CacheField<Vec<PathBuf>>>,
    repositories: Option<CacheField<Vec<CachedRepository>>>,
    files_outside_repositories: Option<CacheField<Vec<PathBuf>>>,
    skipped: Option<CacheField<BTreeMap<String, CacheField<u64>>>>,
    visited_entry_count: Option<CacheField<u64>>,
}

struct CachedDirectory {
    path: Option<CacheField<String>>,
    modified_nanos: Option<CacheField<String>>,
    entry_count: Option<CacheField<u64>>,
}

struct CachedIgnoreFile {
    path: Option<CacheField<PathBuf>>,
    stamp: Option<CacheField<String>>,
}

struct CachedRepository {
    path: Option<CacheField<PathBuf>>,
    files: Option<CacheField<Vec<PathBuf>>>,
}

macro_rules! deserialize_cache_record {
    ($record:ident { $($field:ident),+ $(,)? }) => {
        impl<'de> Deserialize<'de> for $record {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                #[cfg(test)]
                if stringify!($record) == "CacheEntry" {
                    CACHE_DECODE_CALLS.with(|calls| calls.set(calls.get() + 1));
                }
                struct RecordVisitor;
                impl<'de> serde::de::Visitor<'de> for RecordVisitor {
                    type Value = $record;

                    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        formatter.write_str("a cache record")
                    }

                    fn visit_map<M>(self, mut map: M) -> Result<Self::Value, M::Error>
                    where
                        M: serde::de::MapAccess<'de>,
                    {
                        $(let mut $field = None;)+
                        while let Some(key) = map.next_key::<String>()? {
                            match key.as_str() {
                                $(stringify!($field) => $field = map.next_value()?,)+
                                _ => { let _: serde::de::IgnoredAny = map.next_value()?; }
                            }
                        }
                        Ok($record { $($field),+ })
                    }
                }
                deserializer.deserialize_map(RecordVisitor)
            }
        }
    };
}

deserialize_cache_record!(CacheEntry {
    format_version,
    directories,
    ignore_files,
    files,
    canonical_files,
    repositories,
    files_outside_repositories,
    skipped,
    visited_entry_count,
});
deserialize_cache_record!(CachedDirectory {
    path,
    modified_nanos,
    entry_count
});
deserialize_cache_record!(CachedIgnoreFile { path, stamp });
deserialize_cache_record!(CachedRepository { path, files });

#[cfg(test)]
thread_local! {
    static CACHE_DECODE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn deserialize_cache_entry(contents: &str) -> Result<CacheEntry, serde_json::Error> {
    serde_json::from_str(contents)
}

fn decode_lookup(contents: &str) -> (CacheOutcome, Option<CachedDiscovery>) {
    let Ok(entry) = deserialize_cache_entry(contents) else {
        return (CacheOutcome::Unusable, None);
    };
    if entry
        .format_version
        .as_ref()
        .and_then(CacheField::value)
        .copied()
        != Some(u64::from(CACHE_FORMAT_VERSION))
    {
        return (CacheOutcome::Unusable, None);
    }
    if !directories_are_unchanged(&entry) || !ignore_files_are_unchanged(&entry) {
        return (CacheOutcome::Stale, None);
    }
    match read_entry(&entry) {
        Some(cached) if cached_paths_in_root(&cached) => (CacheOutcome::Hit, Some(cached)),
        _ => (CacheOutcome::Unusable, None),
    }
}

fn cached_paths_in_root(cached: &CachedDiscovery) -> bool {
    let Some(root) = &paredit_core_safety::authority::current().root_guard else {
        return true;
    };
    cached
        .files
        .iter()
        .chain(&cached.canonical_files)
        .chain(&cached.files_outside_repositories)
        .chain(&cached.ignore_files_read)
        .chain(cached.repositories.values().flatten())
        .all(|path| root.cache_open(path).is_ok())
        && cached
            .repositories
            .keys()
            .all(|path| root.cache_directory(path, false).is_ok())
}

fn write_entry(discovery: &WorkspaceDiscovery) -> Value {
    let mut skipped = serde_json::Map::new();
    for (name, value) in skip_counter_names()
        .into_iter()
        .zip(discovery.skip_counters())
    {
        skipped.insert(name.to_owned(), json!(value));
    }

    json!({
        "format_version": CACHE_FORMAT_VERSION,
        "files": paths(discovery.files()),
        "canonical_files": discovery.canonical_file_paths(),
        "repositories": discovery
            .repositories()
            .iter()
            .map(|(repository, files)| json!({
                "path": repository.display().to_string(),
                "files": paths(files),
            }))
            .collect::<Vec<_>>(),
        "files_outside_repositories": paths(discovery.files_outside_repositories()),
        "ignore_files": discovery
            .ignore_files_read()
            .iter()
            .map(|path| json!({
                "path": path.display().to_string(),
                "stamp": file_stamp(path),
            }))
            .collect::<Vec<_>>(),
        "directories": discovery
            .directory_fingerprints()
            .iter()
            .map(|fingerprint| json!({
                "path": fingerprint.path.display().to_string(),
                "modified_nanos": fingerprint.modified_nanos.map(|nanos| nanos.to_string()),
                "entry_count": fingerprint.entry_count,
            }))
            .collect::<Vec<_>>(),
        "visited_entry_count": discovery.visited_entry_count(),
        "skipped": Value::Object(skipped),
    })
}

fn read_entry(entry: &CacheEntry) -> Option<CachedDiscovery> {
    let mut repositories = BTreeMap::new();
    for repository in entry.repositories.as_ref()?.value()? {
        repositories.insert(
            repository.path.as_ref()?.value()?.clone(),
            repository.files.as_ref()?.value()?.clone(),
        );
    }
    let mut skipped = [0_usize; 9];
    for (index, name) in skip_counter_names().into_iter().enumerate() {
        skipped[index] =
            usize::try_from(*entry.skipped.as_ref()?.value()?.get(name)?.value()?).ok()?;
    }
    Some(CachedDiscovery {
        files: entry.files.as_ref()?.value()?.clone(),
        canonical_files: entry.canonical_files.as_ref()?.value()?.clone(),
        repositories,
        files_outside_repositories: entry.files_outside_repositories.as_ref()?.value()?.clone(),
        ignore_files_read: entry
            .ignore_files
            .as_ref()?
            .value()?
            .iter()
            .map(|ignore| ignore.path.as_ref()?.value().cloned())
            .collect::<Option<Vec<_>>>()?,
        skipped,
        visited_entry_count: usize::try_from(*entry.visited_entry_count.as_ref()?.value()?).ok()?,
    })
}

fn directories_are_unchanged(entry: &CacheEntry) -> bool {
    let Some(directories) = entry.directories.as_ref().and_then(CacheField::value) else {
        return false;
    };
    if directories.is_empty() {
        return false;
    }
    directories.iter().all(|directory| {
        let Some(path) = directory.path.as_ref().and_then(CacheField::value) else {
            return false;
        };
        let path = Path::new(path);
        let metadata = if let Some(root) = &paredit_core_safety::authority::current().root_guard {
            root.cache_directory(path, false)
                .and_then(|dir| dir.try_clone()?.into_std_file().metadata())
        } else {
            fs::metadata(path)
        };
        let Ok(metadata) = metadata else {
            return false;
        };
        if !metadata.is_dir() {
            return false;
        }
        let recorded = directory
            .modified_nanos
            .as_ref()
            .and_then(CacheField::value)
            .map(String::as_str);
        let current = metadata
            .modified()
            .ok()
            .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|elapsed| elapsed.as_nanos().to_string());
        if recorded.map(str::to_owned) != current {
            return false;
        }
        // The entry count is not redundant with the mtime. Many filesystems
        // record it at one-second granularity, so a file created and another
        // deleted within the same second leaves the timestamp untouched.
        let Some(&recorded_count) = directory.entry_count.as_ref().and_then(CacheField::value)
        else {
            return false;
        };
        if let Some(root) = &paredit_core_safety::authority::current().root_guard {
            root.cache_directory(path, false)
                .and_then(|dir| dir.entries())
                .is_ok_and(|entries| entries.count() as u64 == recorded_count)
        } else {
            fs::read_dir(path).is_ok_and(|entries| entries.count() as u64 == recorded_count)
        }
    })
}

fn ignore_files_are_unchanged(entry: &CacheEntry) -> bool {
    let Some(ignore_files) = entry.ignore_files.as_ref().and_then(CacheField::value) else {
        return false;
    };
    ignore_files.iter().all(|ignore| {
        let Some(path) = ignore.path.as_ref().and_then(CacheField::value) else {
            return false;
        };
        ignore
            .stamp
            .as_ref()
            .and_then(CacheField::value)
            .map(String::as_str)
            == file_stamp(path).as_deref()
    })
}

/// A file's identity as `mtime:len`, or `None` when it is not there.
///
/// Used for ignore files, whose contents change the selected set without
/// changing any directory's mtime.
fn file_stamp(path: &Path) -> Option<String> {
    let metadata = if let Some(root) = &paredit_core_safety::authority::current().root_guard {
        root.cache_open(path)
            .and_then(|file| file.metadata())
            .ok()?
    } else {
        fs::metadata(path).ok()?
    };
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(format!("{}:{}", modified.as_nanos(), metadata.len()))
}

fn paths(values: &[PathBuf]) -> Vec<String> {
    values
        .iter()
        .map(|path| path.display().to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{CacheOutcome, DiscoveryCache};
    use crate::workspace::{WorkspaceDiscoveryOptions, discover_workspace_files, glob::GlobSet};

    #[test]
    fn lookup_deserializes_json_once() {
        let payload = r#"{"format_version":1,"directories":[]}"#;
        let measure = |run: &dyn Fn()| {
            super::CACHE_DECODE_CALLS.with(|calls| calls.set(0));
            run();
            super::CACHE_DECODE_CALLS.with(std::cell::Cell::get)
        };
        let actual = measure(&|| {
            let _ = super::decode_lookup(payload);
        });
        let broken = measure(&|| {
            let _ = serde_json::from_str::<super::CacheEntry>(payload);
            let _ = super::decode_lookup(payload);
        });
        let once = |calls| calls == 1;
        assert!(once(actual));
        assert!(!once(broken));
        assert_eq!(broken, 2);
    }

    #[test]
    fn rooted_store_retries_staging_collision_without_overwrite() {
        let root = temporary_directory("staging-collision");
        std::fs::create_dir_all(&root).unwrap();
        let dir = cap_std::fs::Dir::open_ambient_dir(&root, cap_std::ambient_authority()).unwrap();
        let cache = DiscoveryCache::rooted(root.clone(), std::sync::Arc::new(dir));
        let options = WorkspaceDiscoveryOptions {
            roots: vec![root.clone()],
            ..Default::default()
        };
        let discovery = discover_workspace_files(&options).unwrap();
        let counter = super::STAGING_COUNTER.load(std::sync::atomic::Ordering::Relaxed);
        let existing = root.join(format!(
            ".{}.{}.{counter}.tmp",
            cache.key(&options),
            std::process::id()
        ));
        std::fs::write(&existing, "preserve").unwrap();
        cache.store(&options, &discovery).unwrap();
        assert_eq!(std::fs::read_to_string(existing).unwrap(), "preserve");
        assert!(root.join(cache.key(&options)).is_file());
    }

    fn temporary_directory(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time is after the epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "paredit-cache-{name}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn forged_empty_discovery_is_not_a_hit() {
        let root = tempfile::tempdir().unwrap();
        let cache_dir = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("a.lisp"), "(defun a () nil)").unwrap();
        let cache = DiscoveryCache::new(cache_dir.path().to_path_buf());
        let options = WorkspaceDiscoveryOptions {
            roots: vec![root.path().to_path_buf()],
            ..WorkspaceDiscoveryOptions::default()
        };
        let discovery = discover_workspace_files(&options).unwrap();
        cache.store(&options, &discovery).unwrap();
        let path = cache_dir.path().join(cache.key(&options));
        let stored = std::fs::read_to_string(&path).unwrap();
        let (tag, payload) = stored.split_once('\n').unwrap();
        let mut entry: serde_json::Value = serde_json::from_str(payload).unwrap();
        entry["directories"] = serde_json::json!([]);
        std::fs::write(path, format!("{tag}\n{entry}")).unwrap();
        assert_ne!(cache.lookup(&options).0, CacheOutcome::Hit);
    }

    #[test]
    fn typed_decode_preserves_invalid_entry_classification() {
        for payload in [
            r#"{"format_version":1,"directories":[]}"#,
            r#"{"format_version":1,"directories":"invalid"}"#,
            r#"{"format_version":1,"directories":[{"path":42}]}"#,
        ] {
            assert_eq!(super::decode_lookup(payload).0, CacheOutcome::Stale);
        }
        for payload in ["not json", r#"{"format_version":"bad"}"#] {
            assert_eq!(super::decode_lookup(payload).0, CacheOutcome::Unusable);
        }
        assert_eq!(
            super::decode_lookup(r#"{"format_version":"bad","format_version":1,"directories":[]}"#)
                .0,
            CacheOutcome::Stale
        );
    }

    #[test]
    fn typed_decode_ignores_unknown_skip_counters() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("a.lisp"), "(a)").unwrap();
        let options = WorkspaceDiscoveryOptions {
            roots: vec![root.path().to_path_buf()],
            include_hidden: true,
            ..Default::default()
        };
        let discovery = discover_workspace_files(&options).unwrap();
        let mut entry = super::write_entry(&discovery);
        assert!(
            !discovery.directory_fingerprints().is_empty(),
            "fixture requires directory fingerprints"
        );
        assert_eq!(
            super::decode_lookup(&entry.to_string()).0,
            CacheOutcome::Hit,
            "unmodified fixture"
        );
        entry["skipped"]["future"] = serde_json::json!("ignored");
        assert_eq!(
            super::decode_lookup(&entry.to_string()).0,
            CacheOutcome::Hit
        );
    }

    #[test]
    fn a_second_lookup_hits_and_returns_the_same_files() {
        let root = temporary_directory("hit");
        std::fs::create_dir_all(&root).expect("create root");
        std::fs::write(root.join("a.lisp"), "(defun a () nil)").expect("write fixture");
        // Outside the root on purpose: a cache written inside the tree it
        // describes changes that tree, which is its own first invalidation.
        let cache = DiscoveryCache::new(temporary_directory("hit-cache"));
        let options = WorkspaceDiscoveryOptions {
            roots: vec![root.clone()],
            ..WorkspaceDiscoveryOptions::default()
        };

        assert_eq!(cache.lookup(&options).0, CacheOutcome::Missing);
        let discovery = discover_workspace_files(&options).expect("discovery");
        cache.store(&options, &discovery).expect("store");

        let (outcome, cached) = cache.lookup(&options);
        assert_eq!(outcome, CacheOutcome::Hit);
        assert_eq!(cached.expect("cached entry").files, discovery.files());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn adding_a_file_makes_the_entry_stale() {
        let root = temporary_directory("stale");
        std::fs::create_dir_all(&root).expect("create root");
        std::fs::write(root.join("a.lisp"), "(defun a () nil)").expect("write fixture");
        let cache = DiscoveryCache::new(temporary_directory("stale-cache"));
        let options = WorkspaceDiscoveryOptions {
            roots: vec![root.clone()],
            ..WorkspaceDiscoveryOptions::default()
        };
        let discovery = discover_workspace_files(&options).expect("discovery");
        cache.store(&options, &discovery).expect("store");

        std::fs::write(root.join("b.lisp"), "(defun b () nil)").expect("write fixture");
        assert_eq!(cache.lookup(&options).0, CacheOutcome::Stale);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn restored_directory_mtime_does_not_hide_an_added_file() {
        let root = tempfile::tempdir().unwrap();
        let cache_dir = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("a.lisp"), "(a)").unwrap();
        let cache = DiscoveryCache::new(cache_dir.path().to_path_buf());
        let options = WorkspaceDiscoveryOptions {
            roots: vec![root.path().to_path_buf()],
            include_hidden: true,
            ..Default::default()
        };
        let discovery = discover_workspace_files(&options).unwrap();
        cache.store(&options, &discovery).unwrap();
        assert_eq!(
            cache.lookup(&options).0,
            CacheOutcome::Hit,
            "fixture must start with a hit"
        );
        let modified = std::fs::metadata(root.path()).unwrap().modified().unwrap();
        std::fs::write(root.path().join("b.lisp"), "(b)").unwrap();
        std::fs::File::open(root.path())
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
        let same_mtime = std::fs::metadata(root.path()).unwrap().modified().unwrap() == modified;
        assert!(same_mtime, "fixture requires restored directory mtime");
        assert_eq!(cache.lookup(&options).0, CacheOutcome::Stale);
        assert!(
            same_mtime,
            "the broken mtime-only model would accept the stale cache"
        );
    }

    #[test]
    fn a_different_filter_uses_a_different_entry() {
        let root = temporary_directory("key");
        std::fs::create_dir_all(&root).expect("create root");
        let cache = DiscoveryCache::new(temporary_directory("key-cache"));
        let base = WorkspaceDiscoveryOptions {
            roots: vec![root.clone()],
            ..WorkspaceDiscoveryOptions::default()
        };
        let narrowed = WorkspaceDiscoveryOptions {
            include_globs: GlobSet::parse_file("src/**\n").expect("patterns compile"),
            ..base.clone()
        };

        assert_ne!(
            cache.key(&base),
            cache.key(&narrowed),
            "a filter that changes the answer must change the key"
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
