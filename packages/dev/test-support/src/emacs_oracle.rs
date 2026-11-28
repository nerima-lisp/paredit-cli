//! Emacs `indent-region` oracle.
//!
//! [`indent_region`] returns what `emacs --batch` produces after
//! `indent-region` over a whole buffer, using the major mode of a [`Dialect`].
//! It is the reference the formatter's indentation is compared against.
//!
//! # Gating
//!
//! The oracle must not run in a normal test run, and it must never be skipped
//! silently once someone asked for it. The request is the environment variable
//! [`ENV_REQUESTED`] (`PAREDIT_EMACS_ORACLE`): any non-empty value other than
//! `0` asks for it. An environment variable rather than a cargo feature keeps
//! the default build compiling and testing the same code.
//!
//! - [`oracle_requested`] tells a test whether to use the oracle at all.
//! - [`indent_region_if_requested`] returns `Ok(None)` only when it was not
//!   requested. A requested oracle that cannot run (no Emacs, no major mode, a
//!   crash, a timeout) is an `Err`, never `None`.
//! - [`indent_region`] and [`indent_region_with`] run unconditionally: calling
//!   them is the request.
//!
//! The Emacs executable is `emacs` resolved through `PATH`, or the value of
//! [`ENV_EMACS`] (`PAREDIT_EMACS`).
//!
//! # Isolation flags
//!
//! Emacs is started as `emacs --batch -Q --load <script>`. `-Q` skips the
//! user's init file, so the result does not depend on personal configuration.
//! It does not skip the site-wide Lisp directories: on a Nix-wrapped
//! Emacs 31.1.90 the site configuration puts system-installed packages (for
//! example `clojure-mode`) on `load-path`, and
//! `locate-library` finds them with `-Q` exactly as it does without it. For
//! that reason `--no-site-lisp` / `-nsl` is deliberately not passed; it would
//! hide those packages. A host that provisions packages through the user's own
//! init file would not be visible to this oracle; those modes then report
//! [`OracleError::ModeUnavailable`].
//!
//! The indentation function is the mode's default. The one deliberate
//! setting is Common Lisp: it uses `lisp-mode` with `lisp-indent-function`
//! set to `common-lisp-indent-function` (library `cl-indent`), the baseline
//! the formatter documents for `if` alignment (see `ListStyle::IfAligned`).
//! `indent-tabs-mode` is set to `nil` so the output is spaces only. The buffer
//! text goes in and out byte for byte as UTF-8, with no newline normalisation.
//!
//! # Mechanism
//!
//! The input is written to a uniquely named temporary file with a neutral
//! `.txt` extension (never a compressed-looking one such as `.gz`, which Emacs
//! would transparently decompress). The embedded script `indent_region.el` is
//! written beside it and receives the paths, library and mode through
//! environment variables. Every temporary file is removed on every exit path.
//! Emacs's stderr goes to a file, so a chatty child cannot deadlock on a full
//! pipe. A missing library or mode makes the script exit with status 3 and a
//! `PAREDIT-ORACLE-MODE-MISSING:` marker on stderr, which maps to
//! [`OracleError::ModeUnavailable`]. A run that outlives the timeout (60 s) is
//! killed and reported as [`OracleError::Timeout`].

use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use paredit_core_syntax::dialect::Dialect;

/// Environment variable that asks for the oracle to run. Any non-empty value
/// other than `0` requests it.
pub const ENV_REQUESTED: &str = "PAREDIT_EMACS_ORACLE";

/// Optional override of the Emacs executable. Defaults to `emacs`, resolved
/// through `PATH`.
pub const ENV_EMACS: &str = "PAREDIT_EMACS";

const DEFAULT_EMACS: &str = "emacs";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
const POLL_INTERVAL: Duration = Duration::from_millis(5);

/// The Emacs Lisp driver, embedded so the oracle needs no file lookup at run
/// time. It is written to a temporary file for each run.
const SCRIPT: &str = include_str!("../emacs/indent_region.el");

/// Exit status and stderr marker the script uses for a missing library or
/// mode. Kept in step with `emacs/indent_region.el` (checked by a unit test).
const MODE_MISSING_EXIT: i32 = 3;
const MODE_MISSING_MARKER: &str = "PAREDIT-ORACLE-MODE-MISSING:";

/// The Emacs major mode the oracle uses for one dialect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeSpec {
    /// Library passed to `require`; it must provide `mode`.
    pub library: &'static str,
    /// Major-mode function called on the buffer before indenting.
    pub mode: &'static str,
    /// When set, `lisp-indent-function` is set to this after the mode runs.
    pub indent_function: Option<&'static str>,
}

const fn plain(library: &'static str, mode: &'static str) -> ModeSpec {
    ModeSpec {
        library,
        mode,
        indent_function: None,
    }
}

/// Returns the major mode (and the library to `require`) the oracle uses for
/// `dialect`, or `None` for [`Dialect::Unknown`].
///
/// Only Emacs's own modes (Common Lisp, Emacs Lisp, Scheme) are guaranteed to
/// exist; the others come from packages and may be absent on a host, which
/// shows up as [`OracleError::ModeUnavailable`] when the oracle runs.
#[must_use]
pub const fn mode_for(dialect: Dialect) -> Option<ModeSpec> {
    Some(match dialect {
        Dialect::CommonLisp => ModeSpec {
            library: "cl-indent",
            mode: "lisp-mode",
            indent_function: Some("common-lisp-indent-function"),
        },
        Dialect::EmacsLisp => plain("elisp-mode", "emacs-lisp-mode"),
        Dialect::Scheme => plain("scheme", "scheme-mode"),
        Dialect::Clojure => plain("clojure-mode", "clojure-mode"),
        Dialect::Racket => plain("racket-mode", "racket-mode"),
        Dialect::Hy => plain("hy-mode", "hy-mode"),
        Dialect::Lfe => plain("lfe-mode", "lfe-mode"),
        Dialect::Fennel => plain("fennel-mode", "fennel-mode"),
        Dialect::Janet => plain("janet-mode", "janet-mode"),
        Dialect::Carp => plain("carp-mode", "carp-mode"),
        Dialect::Unknown => return None,
    })
}

/// Why the oracle could not produce an indentation.
#[derive(Debug)]
pub enum OracleError {
    /// The dialect has no Emacs major mode ([`Dialect::Unknown`]).
    UnsupportedDialect(Dialect),
    /// The Emacs executable could not be started because it does not exist.
    EmacsNotFound {
        /// The executable that was tried, as given.
        executable: OsString,
        /// The spawn error.
        source: io::Error,
    },
    /// Emacs ran, but the library or major mode for the dialect is missing.
    ModeUnavailable {
        /// The dialect that was asked for.
        dialect: Dialect,
        /// The major-mode function that was needed.
        mode: &'static str,
        /// What the Emacs script reported.
        detail: String,
    },
    /// Emacs exited unsuccessfully for a reason other than a missing mode.
    EmacsFailed {
        /// The exit code, or `None` when a signal ended the process.
        status: Option<i32>,
        /// Everything Emacs wrote to stderr.
        stderr: String,
    },
    /// Emacs did not finish in time and was killed.
    Timeout {
        /// The limit that was exceeded.
        timeout: Duration,
    },
    /// A temporary file or the child process failed at the OS level, or the
    /// output was not UTF-8.
    Io(io::Error),
}

impl fmt::Display for OracleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedDialect(dialect) => write!(
                f,
                "the Emacs oracle has no major mode for dialect `{}`",
                dialect.label()
            ),
            Self::EmacsNotFound { executable, .. } => write!(
                f,
                "Emacs executable {executable:?} was not found; install Emacs or set \
                 {ENV_EMACS} to its path"
            ),
            Self::ModeUnavailable {
                dialect,
                mode,
                detail,
            } => write!(
                f,
                "Emacs major mode `{mode}` for dialect `{}` is unavailable: {detail}",
                dialect.label()
            ),
            Self::EmacsFailed {
                status: Some(code),
                stderr,
            } => write!(f, "Emacs exited with status {code}: {stderr}"),
            Self::EmacsFailed {
                status: None,
                stderr,
            } => write!(f, "Emacs was terminated by a signal: {stderr}"),
            Self::Timeout { timeout } => {
                write!(f, "Emacs did not finish within {timeout:?} and was killed")
            }
            Self::Io(error) => write!(f, "Emacs oracle I/O error: {error}"),
        }
    }
}

impl Error for OracleError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::EmacsNotFound { source, .. } | Self::Io(source) => Some(source),
            _ => None,
        }
    }
}

impl From<io::Error> for OracleError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Pure parsing of the [`ENV_REQUESTED`] value: set, non-blank, and not `0`.
fn requested_from(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        let value = value.trim();
        !value.is_empty() && value != "0"
    })
}

/// Returns `true` when [`ENV_REQUESTED`] asks for the oracle.
///
/// A test calls this to decide whether to use the oracle at all.
#[must_use]
pub fn oracle_requested() -> bool {
    env::var_os(ENV_REQUESTED).is_some_and(|value| requested_from(Some(&value.to_string_lossy())))
}

/// Runs Emacs and returns the buffer after `indent-region` over all of it.
///
/// The executable is the value of [`ENV_EMACS`] when set and non-empty,
/// otherwise `emacs`. This works whether or not [`ENV_REQUESTED`] is set:
/// calling it is the explicit request.
///
/// # Errors
///
/// See [`OracleError`]; a missing Emacs or major mode is an error, never a
/// silent skip.
pub fn indent_region(input: &str, dialect: Dialect) -> Result<String, OracleError> {
    let emacs = env::var_os(ENV_EMACS)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| OsString::from(DEFAULT_EMACS));
    indent_region_with(&emacs, input, dialect)
}

/// Like [`indent_region`] with an explicit Emacs executable.
///
/// # Errors
///
/// See [`OracleError`].
pub fn indent_region_with(
    emacs: &OsStr,
    input: &str,
    dialect: Dialect,
) -> Result<String, OracleError> {
    run(emacs, input, dialect, DEFAULT_TIMEOUT)
}

/// For tests: `Ok(None)` when the oracle was not requested, otherwise runs it.
///
/// A requested oracle that fails is an `Err`, never `None`.
///
/// # Errors
///
/// See [`OracleError`]; only returned when the oracle was requested.
pub fn indent_region_if_requested(
    input: &str,
    dialect: Dialect,
) -> Result<Option<String>, OracleError> {
    if oracle_requested() {
        indent_region(input, dialect).map(Some)
    } else {
        Ok(None)
    }
}

/// Temporary files of one run. Removed on drop, so every exit path cleans up.
#[derive(Debug)]
struct TempFiles {
    stem: String,
    paths: Vec<PathBuf>,
}

impl TempFiles {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        Self {
            stem: format!(
                "paredit-emacs-oracle-{}-{count}-{nanos}",
                std::process::id()
            ),
            paths: Vec::new(),
        }
    }

    /// Creates a new file (failing if the name exists, so a pre-planted path
    /// in the shared temp directory is never followed) and registers it for
    /// removal.
    fn create(&mut self, suffix: &str) -> io::Result<(PathBuf, File)> {
        let path = env::temp_dir().join(format!("{}-{suffix}", self.stem));
        let file = File::create_new(&path)?;
        self.paths.push(path.clone());
        Ok((path, file))
    }

    fn write(&mut self, suffix: &str, contents: &[u8]) -> io::Result<PathBuf> {
        let (path, mut file) = self.create(suffix)?;
        file.write_all(contents)?;
        Ok(path)
    }
}

impl Drop for TempFiles {
    fn drop(&mut self) {
        for path in &self.paths {
            // Best effort: a file that is already gone is the goal state.
            let _ = fs::remove_file(path);
        }
    }
}

/// Maps an unsuccessful exit to the error it means.
fn classify_failure(
    status: Option<i32>,
    stderr: String,
    dialect: Dialect,
    spec: ModeSpec,
) -> OracleError {
    if status == Some(MODE_MISSING_EXIT) {
        let marked = stderr
            .lines()
            .find_map(|line| line.split_once(MODE_MISSING_MARKER));
        if let Some((_, rest)) = marked {
            return OracleError::ModeUnavailable {
                dialect,
                mode: spec.mode,
                detail: rest.trim().to_owned(),
            };
        }
    }
    OracleError::EmacsFailed { status, stderr }
}

fn run(
    emacs: &OsStr,
    input: &str,
    dialect: Dialect,
    timeout: Duration,
) -> Result<String, OracleError> {
    let spec = mode_for(dialect).ok_or(OracleError::UnsupportedDialect(dialect))?;

    let mut files = TempFiles::new();
    let script = files.write("indent_region.el", SCRIPT.as_bytes())?;
    let input_path = files.write("input.txt", input.as_bytes())?;
    let (output_path, _) = files.create("output.txt")?;
    let (stderr_path, stderr_file) = files.create("stderr.log")?;

    let mut command = Command::new(emacs);
    command
        .args(["--batch", "-Q", "--load"])
        .arg(&script)
        .env("PAREDIT_ORACLE_INPUT", &input_path)
        .env("PAREDIT_ORACLE_OUTPUT", &output_path)
        .env("PAREDIT_ORACLE_LIBRARY", spec.library)
        .env("PAREDIT_ORACLE_MODE", spec.mode)
        .env(
            "PAREDIT_ORACLE_INDENT_FUNCTION",
            spec.indent_function.unwrap_or(""),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file));

    let mut child = command.spawn().map_err(|source| {
        if source.kind() == io::ErrorKind::NotFound {
            OracleError::EmacsNotFound {
                executable: emacs.to_os_string(),
                source,
            }
        } else {
            OracleError::Io(source)
        }
    })?;

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            if child.kill().is_ok() {
                // Reap the killed child so it does not linger as a zombie.
                let _ = child.wait();
            }
            return Err(OracleError::Timeout { timeout });
        }
        thread::sleep(POLL_INTERVAL);
    };

    if status.success() {
        let bytes = fs::read(&output_path)?;
        return String::from_utf8(bytes)
            .map_err(|error| OracleError::Io(io::Error::new(io::ErrorKind::InvalidData, error)));
    }

    let stderr = String::from_utf8_lossy(&fs::read(&stderr_path)?).into_owned();
    Err(classify_failure(status.code(), stderr, dialect, spec))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_for_covers_exactly_the_ten_dialects() {
        let mapped: Vec<Dialect> = Dialect::ALL
            .into_iter()
            .filter(|dialect| mode_for(*dialect).is_some())
            .collect();
        assert_eq!(mapped.len(), 10);
        assert!(!mapped.contains(&Dialect::Unknown));
        assert_eq!(mode_for(Dialect::Unknown), None);
    }

    #[test]
    fn mode_table_names() {
        let expected = [
            (Dialect::CommonLisp, "cl-indent", "lisp-mode"),
            (Dialect::EmacsLisp, "elisp-mode", "emacs-lisp-mode"),
            (Dialect::Scheme, "scheme", "scheme-mode"),
            (Dialect::Clojure, "clojure-mode", "clojure-mode"),
            (Dialect::Racket, "racket-mode", "racket-mode"),
            (Dialect::Hy, "hy-mode", "hy-mode"),
            (Dialect::Lfe, "lfe-mode", "lfe-mode"),
            (Dialect::Fennel, "fennel-mode", "fennel-mode"),
            (Dialect::Janet, "janet-mode", "janet-mode"),
            (Dialect::Carp, "carp-mode", "carp-mode"),
        ];
        for (dialect, library, mode) in expected {
            let spec = mode_for(dialect).expect("dialect has a mode");
            assert_eq!((spec.library, spec.mode), (library, mode), "{dialect:?}");
        }
    }

    #[test]
    fn only_common_lisp_overrides_the_indent_function() {
        for dialect in Dialect::ALL {
            let Some(spec) = mode_for(dialect) else {
                continue;
            };
            let expected =
                (dialect == Dialect::CommonLisp).then_some("common-lisp-indent-function");
            assert_eq!(spec.indent_function, expected, "{dialect:?}");
        }
    }

    #[test]
    fn requested_from_parses_the_env_value() {
        assert!(!requested_from(None));
        assert!(!requested_from(Some("")));
        assert!(!requested_from(Some("   ")));
        assert!(!requested_from(Some("0")));
        assert!(!requested_from(Some(" 0 ")));
        assert!(requested_from(Some("1")));
        assert!(requested_from(Some("true")));
        assert!(requested_from(Some("00")));
        assert!(requested_from(Some("yes")));
    }

    #[test]
    fn script_matches_the_exit_protocol() {
        assert!(SCRIPT.contains(MODE_MISSING_MARKER));
        assert!(SCRIPT.contains(&format!("(kill-emacs {MODE_MISSING_EXIT})")));
    }

    #[test]
    fn mode_missing_exit_maps_to_mode_unavailable() {
        let spec = mode_for(Dialect::Lfe).expect("lfe has a mode");
        let stderr = format!("noise\n{MODE_MISSING_MARKER} library lfe-mode not found\n");
        let error = classify_failure(Some(MODE_MISSING_EXIT), stderr, Dialect::Lfe, spec);
        match error {
            OracleError::ModeUnavailable {
                dialect,
                mode,
                detail,
            } => {
                assert_eq!(dialect, Dialect::Lfe);
                assert_eq!(mode, "lfe-mode");
                assert_eq!(detail, "library lfe-mode not found");
            }
            other => panic!("expected ModeUnavailable, got {other:?}"),
        }
    }

    #[test]
    fn other_failures_stay_emacs_failed() {
        let spec = mode_for(Dialect::EmacsLisp).expect("elisp has a mode");
        // Exit 3 without the marker is not a missing mode.
        let unmarked = classify_failure(Some(3), "boom".to_owned(), Dialect::EmacsLisp, spec);
        assert!(matches!(
            unmarked,
            OracleError::EmacsFailed {
                status: Some(3),
                ..
            }
        ));
        // The marker with another status is not a missing mode either.
        let stderr = format!("{MODE_MISSING_MARKER} x");
        let other = classify_failure(Some(255), stderr, Dialect::EmacsLisp, spec);
        assert!(matches!(
            other,
            OracleError::EmacsFailed {
                status: Some(255),
                ..
            }
        ));
        let signalled = classify_failure(None, String::new(), Dialect::EmacsLisp, spec);
        assert!(matches!(
            signalled,
            OracleError::EmacsFailed { status: None, .. }
        ));
    }

    #[test]
    fn error_display_messages() {
        assert_eq!(
            OracleError::UnsupportedDialect(Dialect::Unknown).to_string(),
            "the Emacs oracle has no major mode for dialect `unknown`"
        );
        let not_found = OracleError::EmacsNotFound {
            executable: OsString::from("emacs-x"),
            source: io::Error::from(io::ErrorKind::NotFound),
        };
        let text = not_found.to_string();
        assert!(text.contains("\"emacs-x\""), "{text}");
        assert!(text.contains(ENV_EMACS), "{text}");
        assert!(not_found.source().is_some());

        let mode = OracleError::ModeUnavailable {
            dialect: Dialect::Fennel,
            mode: "fennel-mode",
            detail: "library fennel-mode not found".to_owned(),
        };
        assert_eq!(
            mode.to_string(),
            "Emacs major mode `fennel-mode` for dialect `fennel` is unavailable: \
             library fennel-mode not found"
        );

        let failed = OracleError::EmacsFailed {
            status: Some(255),
            stderr: "oops".to_owned(),
        };
        assert_eq!(failed.to_string(), "Emacs exited with status 255: oops");
        let signalled = OracleError::EmacsFailed {
            status: None,
            stderr: "oops".to_owned(),
        };
        assert_eq!(
            signalled.to_string(),
            "Emacs was terminated by a signal: oops"
        );

        let timeout = OracleError::Timeout {
            timeout: Duration::from_secs(60),
        };
        assert_eq!(
            timeout.to_string(),
            "Emacs did not finish within 60s and was killed"
        );
        let io_error = OracleError::from(io::Error::other("disk"));
        assert_eq!(io_error.to_string(), "Emacs oracle I/O error: disk");
        assert!(io_error.source().is_some());
    }

    #[test]
    fn temp_files_are_unique_and_removed_on_drop() {
        let paths = {
            let mut first = TempFiles::new();
            let mut second = TempFiles::new();
            let (a, _) = first.create("probe.txt").expect("create first");
            let (b, _) = second.create("probe.txt").expect("create second");
            assert_ne!(a, b);
            assert!(a.exists() && b.exists());
            [a, b]
        };
        for path in paths {
            assert!(!path.exists(), "{} was not removed", path.display());
        }
    }
}
