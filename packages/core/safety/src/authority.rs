use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use cap_std::fs::Dir;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandEffect {
    PureRead,
    SourceWrite,
    ArtifactWrite,
    ArchiveExtract,
    CacheMutate,
    CheckpointDelete,
    ExternalExec,
    ResidentServer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionSurface {
    CliDirect,
    McpDedicated,
    McpRun,
    HttpServe,
    Lsp,
}

#[derive(Debug, Clone)]
pub struct RootGuard {
    root: PathBuf,
    root_argument: PathBuf,
    directory: Arc<Dir>,
}

impl RootGuard {
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn new(path: &Path) -> std::io::Result<Self> {
        let root_argument = if path.is_absolute() {
            path.to_owned()
        } else {
            std::env::current_dir()?.join(path)
        };
        let root = std::fs::canonicalize(path)?;
        let directory = Dir::open_ambient_dir(&root, cap_std::ambient_authority())?;
        Ok(Self {
            root,
            root_argument,
            directory: Arc::new(directory),
        })
    }

    fn strict_relative(&self, path: &Path) -> std::io::Result<PathBuf> {
        let absolute = if path.is_absolute() {
            path.to_owned()
        } else {
            std::env::current_dir()?.join(path)
        };
        if absolute
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "refusal.write-target",
            ));
        }
        absolute
            .strip_prefix(&self.root_argument)
            .or_else(|_| absolute.strip_prefix(&self.root))
            .map(Path::to_path_buf)
            .map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, "refusal.write-target")
            })
    }

    pub fn cache_directory(&self, path: &Path, create: bool) -> std::io::Result<Arc<Dir>> {
        strict_directory(&self.directory, &self.strict_relative(path)?, create).map(Arc::new)
    }

    pub fn cache_open(&self, path: &Path) -> std::io::Result<std::fs::File> {
        let relative = self.strict_relative(path)?;
        let parent = relative.parent().unwrap_or_else(|| Path::new(""));
        let name = relative.file_name().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing file name")
        })?;
        strict_open(
            &strict_directory(&self.directory, parent, false)?,
            Path::new(name),
        )
        .map(cap_std::fs::File::into_std)
    }

    pub fn check(&self, path: &Path) -> std::io::Result<()> {
        let resolved = match std::fs::canonicalize(path) {
            Ok(resolved) => resolved,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let absolute = if path.is_absolute() {
                    path.to_owned()
                } else {
                    std::env::current_dir()?.join(path)
                };
                let mut ancestor = absolute.as_path();
                while let Some(parent) = ancestor.parent().filter(|p| !p.as_os_str().is_empty()) {
                    ancestor = parent;
                    match std::fs::canonicalize(ancestor) {
                        Ok(resolved) => {
                            if !resolved.starts_with(&self.root) {
                                return Err(std::io::Error::new(
                                    std::io::ErrorKind::PermissionDenied,
                                    "outside workspace",
                                ));
                            }
                            break;
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(e) => return Err(e),
                    }
                }
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        let relative = resolved.strip_prefix(&self.root).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, "outside workspace")
        })?;
        self.directory
            .metadata(if relative.as_os_str().is_empty() {
                Path::new(".")
            } else {
                relative
            })?;
        Ok(())
    }

    pub fn open(&self, path: &Path) -> std::io::Result<std::fs::File> {
        let resolved = std::fs::canonicalize(path)?;
        let relative = resolved.strip_prefix(&self.root).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, "refusal.workspace")
        })?;
        let mut options = cap_std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use cap_std::fs::OpenOptionsExt as _;
            options.custom_flags(libc::O_NONBLOCK);
        }
        let file = self.directory.open_with(relative, &options)?;
        if !file.metadata()?.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "not a regular file",
            ));
        }
        Ok(file.into_std())
    }

    pub fn open_directory(&self, path: &Path) -> std::io::Result<Arc<Dir>> {
        let resolved = std::fs::canonicalize(path)?;
        let relative = resolved.strip_prefix(&self.root).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, "refusal.write-target")
        })?;
        self.directory
            .open_dir(if relative.as_os_str().is_empty() {
                Path::new(".")
            } else {
                relative
            })
            .map(Arc::new)
    }

    pub fn create_directory_all(&self, path: &Path) -> std::io::Result<()> {
        let absolute = if path.is_absolute() {
            path.to_owned()
        } else {
            std::env::current_dir()?.join(path)
        };
        if absolute
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "refusal.write-target",
            ));
        }
        let mut ancestor = absolute.as_path();
        let mut suffix = Vec::new();
        let resolved = loop {
            match std::fs::canonicalize(ancestor) {
                Ok(resolved) => break resolved,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    let name = ancestor.file_name().ok_or(error)?;
                    suffix.push(name.to_owned());
                    ancestor = ancestor.parent().ok_or_else(|| {
                        std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            "refusal.write-target",
                        )
                    })?;
                }
                Err(error) => return Err(error),
            }
        };
        let mut relative = resolved
            .strip_prefix(&self.root)
            .map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, "refusal.write-target")
            })?
            .to_path_buf();
        relative.extend(suffix.iter().rev());
        self.directory.create_dir_all(relative)
    }
}

pub fn strict_directory(root: &Dir, path: &Path, create: bool) -> std::io::Result<Dir> {
    let mut dir = root.try_clone()?;
    for component in path.components() {
        let std::path::Component::Normal(name) = component else {
            if matches!(component, std::path::Component::CurDir) {
                continue;
            }
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "refusal.write-target",
            ));
        };
        let open = || {
            cap_primitives::fs::open_dir_nofollow(
                &dir.try_clone()?.into_std_file(),
                Path::new(name),
            )
        };
        let file = match open() {
            Ok(file) => file,
            Err(error) if create && error.kind() == std::io::ErrorKind::NotFound => {
                match dir.create_dir(name) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error),
                }
                open()?
            }
            Err(error) => return Err(error),
        };
        dir = Dir::from_std_file(file);
    }
    Ok(dir)
}

pub fn strict_open(dir: &Dir, path: &Path) -> std::io::Result<cap_std::fs::File> {
    let mut options = cap_std::fs::OpenOptions::new();
    options
        .read(true)
        ._cap_fs_ext_follow(cap_primitives::fs::FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = dir.open_with(path, &options)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    Ok(file)
}

#[derive(Debug, Clone)]
pub struct Authority {
    pub surface: ExecutionSurface,
    pub read_only: bool,
    pub dry_run: bool,
    pub root_guard: Option<RootGuard>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    ReadOnly,
    DryRun,
    Workspace,
}

#[must_use]
pub fn classify_arguments(args: &[String]) -> Vec<CommandEffect> {
    let mut effects = Vec::new();
    let options: Vec<&str> = args
        .iter()
        .take_while(|arg| arg.as_str() != "--")
        .map(|arg| arg.split('=').next().unwrap_or(arg))
        .collect();
    for (flags, effect) in [
        (
            &[
                "--write",
                "--fix",
                "--apply",
                "--in-place",
                "--remove-unused-suppressions",
            ][..],
            CommandEffect::SourceWrite,
        ),
        (
            &[
                "--write-baseline",
                "--manifest-out",
                "--to-ring",
                "--save-baseline",
                "--undo-out",
                "--into",
                "--repair-reset",
            ][..],
            CommandEffect::ArtifactWrite,
        ),
        (
            &["--from-archive", "--extract-to"][..],
            CommandEffect::ArchiveExtract,
        ),
        (&["--clear-cache"][..], CommandEffect::CacheMutate),
        (&["--verify-command"][..], CommandEffect::ExternalExec),
    ] {
        if options.iter().any(|arg| flags.contains(arg)) {
            effects.push(effect);
        }
    }
    let mut path = Vec::new();
    let mut iter = args.iter();
    while let Some(argument) = iter.next() {
        if argument == "--" {
            break;
        }
        let (name, inline) = argument
            .split_once('=')
            .map_or((argument.as_str(), false), |(name, _)| (name, true));
        if [
            "--color",
            "--new-file-mode",
            "--encoding",
            "--timeout-ms",
            "--max-input-bytes",
            "--max-file-bytes",
            "--max-total-bytes",
            "--max-files",
            "--jobs",
        ]
        .contains(&name)
        {
            if !inline && iter.next().is_none() {
                break;
            }
        } else if [
            "--dry-run",
            "--progress",
            "--paginate",
            "--plain-language",
            "--explain-error",
            "--refuse-symlinked-ancestors",
        ]
        .contains(&name)
        {
            continue;
        } else if argument.starts_with('-') {
            break;
        } else {
            path.push(argument.as_str());
            if path.len() == 2 {
                break;
            }
        }
    }
    match path.as_slice() {
        ["config", "init", ..] if options.contains(&"--dry-run") => {}
        ["fix", "apply", ..] | ["config", "init", ..] | ["refactor", "create-checkpoint", ..] => {
            effects.push(CommandEffect::ArtifactWrite);
        }
        ["refactor", "delete-checkpoint", ..] => effects.push(CommandEffect::CheckpointDelete),
        ["inspect", "external-diagnostics", ..] => effects.push(CommandEffect::ExternalExec),
        ["editor", ..] => effects.push(CommandEffect::PureRead),
        ["mcp" | "serve" | "lsp", ..] => effects.push(CommandEffect::ResidentServer),
        _ => {}
    }
    if effects.is_empty() {
        effects.push(CommandEffect::PureRead);
    }
    effects
}

impl Authority {
    pub fn check(&self, effect: CommandEffect, target: Option<&Path>) -> Result<(), Refusal> {
        if self.read_only && effect != CommandEffect::PureRead {
            return Err(Refusal::ReadOnly);
        }
        if self.dry_run && effect != CommandEffect::PureRead {
            return Err(Refusal::DryRun);
        }
        if matches!(
            self.surface,
            ExecutionSurface::McpDedicated | ExecutionSurface::McpRun | ExecutionSurface::HttpServe
        ) && effect == CommandEffect::ResidentServer
        {
            return Err(Refusal::ReadOnly);
        }
        if self.surface == ExecutionSurface::HttpServe && effect != CommandEffect::PureRead {
            return Err(Refusal::ReadOnly);
        }
        if let (Some(root), Some(target)) = (&self.root_guard, target) {
            root.check(target).map_err(|_| Refusal::Workspace)?;
        }
        Ok(())
    }
}

impl Default for Authority {
    fn default() -> Self {
        Self {
            surface: ExecutionSurface::CliDirect,
            read_only: false,
            dry_run: false,
            root_guard: None,
        }
    }
}

static AUTHORITY: OnceLock<Authority> = OnceLock::new();

pub fn install(authority: Authority) -> Result<(), Authority> {
    AUTHORITY.set(authority)
}

pub fn current() -> &'static Authority {
    AUTHORITY.get_or_init(Authority::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_and_dry_run_deny_every_non_read_effect() {
        let effects = [
            CommandEffect::PureRead,
            CommandEffect::SourceWrite,
            CommandEffect::ArtifactWrite,
            CommandEffect::ArchiveExtract,
            CommandEffect::CacheMutate,
            CommandEffect::CheckpointDelete,
            CommandEffect::ExternalExec,
            CommandEffect::ResidentServer,
        ];
        for read_only in [false, true] {
            for dry_run in [false, true] {
                let authority = Authority {
                    read_only,
                    dry_run,
                    ..Authority::default()
                };
                for effect in effects {
                    assert_eq!(
                        authority.check(effect, None).is_ok(),
                        effect == CommandEffect::PureRead || (!read_only && !dry_run),
                        "{read_only} {dry_run} {effect:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn command_effects_survive_global_options() {
        for (arguments, expected) in [
            (
                vec![
                    "--color",
                    "never",
                    "refactor",
                    "--progress",
                    "delete-checkpoint",
                ],
                CommandEffect::CheckpointDelete,
            ),
            (vec!["--jobs=1", "mcp"], CommandEffect::ResidentServer),
            (
                vec!["--encoding", "utf-8", "inspect", "external-diagnostics"],
                CommandEffect::ExternalExec,
            ),
        ] {
            let argv = arguments.into_iter().map(str::to_owned).collect::<Vec<_>>();
            assert!(classify_arguments(&argv).contains(&expected), "{argv:?}");
        }
    }

    #[test]
    fn suppression_removal_and_patch_preview_have_distinct_effects() {
        let suppression = ["inspect", "lint", "--remove-unused-suppressions"].map(str::to_owned);
        assert!(classify_arguments(&suppression).contains(&CommandEffect::SourceWrite));
        let preview = ["refactor", "patch", "--apply-to", "target.lisp"].map(str::to_owned);
        assert_eq!(classify_arguments(&preview), vec![CommandEffect::PureRead]);
    }
}
