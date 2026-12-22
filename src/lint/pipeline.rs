use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use paredit_core_lint_engine::suppression::LintSuppressions;
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::SyntaxTree;

use super::custom::{self, CustomRules, RuleMetaResolver};
use super::report::{
    LintFinding, RuleFilter, RulePreset, Severity, SeverityOverrides, apply_severity_override,
    resolve_active_rules,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stamp(PathBuf, Option<SystemTime>, u64);

pub(crate) struct Project {
    pub(crate) custom: CustomRules,
    pub(crate) active: Vec<&'static str>,
    overrides: SeverityOverrides,
    sources: Vec<PathBuf>,
    rules_dir: PathBuf,
    signature: Vec<Stamp>,
    generation: u64,
}

impl Project {
    pub(crate) fn severity(&self, rule: &str) -> Severity {
        RuleMetaResolver::new(&self.overrides, &self.custom).severity(rule)
    }

    pub(crate) fn category(&self, rule: &str) -> Option<&'static str> {
        RuleMetaResolver::new(&self.overrides, &self.custom).category(rule)
    }

    pub(crate) fn signature(&self) -> Vec<Stamp> {
        self.signature.clone()
    }

    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }
}

type ProjectCache = VecDeque<(PathBuf, Arc<Project>)>;
static PROJECT_CACHE: OnceLock<Mutex<ProjectCache>> = OnceLock::new();

pub(crate) fn invalidate_projects() {
    if let Some(cache) = PROJECT_CACHE.get() {
        cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
        cache.clear_poison();
    }
}

fn guard(path: &Path) -> Result<paredit_core_safety::authority::RootGuard, &'static str> {
    if let Some(root) = &paredit_core_safety::authority::current().root_guard {
        return Ok(root.clone());
    }
    let root = path.ancestors().last().ok_or("missing filesystem root")?;
    paredit_core_safety::authority::RootGuard::new(root).map_err(|_| "cannot open filesystem root")
}

fn file_stamp(
    guard: &paredit_core_safety::authority::RootGuard,
    path: &Path,
) -> Result<Stamp, &'static str> {
    match guard.open(path) {
        Ok(file) => {
            let metadata = file
                .metadata()
                .map_err(|_| "cannot inspect configuration")?;
            Ok(Stamp(
                path.to_path_buf(),
                metadata.modified().ok(),
                metadata.len(),
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(Stamp(path.to_path_buf(), None, 0))
        }
        Err(_) => Err("cannot access configuration"),
    }
}

fn signature(
    guard: &paredit_core_safety::authority::RootGuard,
    project_guard: &paredit_core_safety::authority::RootGuard,
    sources: &[PathBuf],
    rules_dir: &Path,
) -> Result<Vec<Stamp>, &'static str> {
    let mut result = Vec::new();
    for source in sources {
        result.push(file_stamp(project_guard, source)?);
    }
    match guard.open_directory(rules_dir) {
        Ok(dir) => {
            let metadata = dir
                .try_clone()
                .and_then(|dir| dir.into_std_file().metadata())
                .map_err(|_| "cannot inspect rules directory")?;
            result.push(Stamp(
                rules_dir.to_path_buf(),
                metadata.modified().ok(),
                metadata.len(),
            ));
            let mut paths = Vec::new();
            for entry in dir.entries().map_err(|_| "cannot read rules directory")? {
                let entry = entry.map_err(|_| "cannot read rules directory")?;
                let path = rules_dir.join(entry.file_name());
                if path.extension().is_some_and(|ext| ext == "lisp") {
                    paths.push(path);
                }
            }
            paths.sort();
            for path in paths {
                result.push(file_stamp(guard, &path)?);
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            result.push(Stamp(rules_dir.to_path_buf(), None, 0));
        }
        Err(_) => return Err("cannot access rules directory"),
    }
    Ok(result)
}

fn discover(
    guard: &paredit_core_safety::authority::RootGuard,
    path: &Path,
) -> Result<Option<PathBuf>, &'static str> {
    if !path.is_absolute() {
        return Ok(None);
    }
    let mut directory = path.parent().map(Path::to_path_buf);
    for _ in 0..64 {
        let Some(current) = directory else {
            return Ok(None);
        };
        let dir = match guard.open_directory(&current) {
            Ok(dir) => dir,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                directory = current.parent().map(Path::to_path_buf);
                continue;
            }
            Err(_) => return Err("cannot access project directory"),
        };
        let current =
            std::fs::canonicalize(&current).map_err(|_| "cannot inspect project directory")?;
        let config = match dir.metadata("paredit.toml") {
            Ok(_) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => return Err("cannot inspect paredit.toml"),
        };
        let rules = match dir.open_dir(".paredit/rules") {
            Ok(_) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => return Err("cannot inspect rules directory"),
        };
        if config || rules {
            return Ok(Some(current));
        }
        let at_boundary = current == guard.root();
        if dir.metadata(".git").is_ok() || at_boundary {
            return Ok(None);
        }
        directory = current.parent().map(Path::to_path_buf);
    }
    Err("project search exceeded its depth limit")
}

pub(crate) fn validate_working_directory_config()
-> Result<Option<paredit_core_safety::authority::RootGuard>, &'static str> {
    let cwd = std::env::current_dir().map_err(|_| "cannot resolve project directory")?;
    let options = paredit_core_config::load::LoadOptions::from_process(&cwd);
    if options.skip_files && options.explicit.is_none() {
        return Ok(None);
    }
    let guard = guard(&cwd)?;
    let (root, config) = if let Some(config) = options.explicit {
        let config = if config.is_absolute() {
            config
        } else {
            cwd.join(config)
        };
        let parent = config
            .parent()
            .ok_or("cannot resolve configuration directory")?;
        guard
            .open_directory(parent)
            .map_err(|_| "cannot access configuration directory")?;
        let root =
            std::fs::canonicalize(parent).map_err(|_| "cannot access configuration directory")?;
        (
            root.clone(),
            root.join(config.file_name().ok_or("invalid configuration path")?),
        )
    } else {
        let Some(root) = discover(&guard, &cwd.join("__paredit_document__"))? else {
            return Ok(None);
        };
        let config = root.join("paredit.toml");
        (root, config)
    };
    let project_guard = paredit_core_safety::authority::RootGuard::new(&root)
        .map_err(|_| "cannot access project directory")?;
    if project_guard.root() != root || !root.starts_with(guard.root()) {
        return Err("cannot access project directory");
    }
    match project_guard.open(&config) {
        Ok(_) => {
            paredit_core_config::load_guarded_file(&config, &project_guard, None)
                .map_err(config_error_message)?;
            Ok(Some(project_guard))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("cannot read paredit.toml"),
    }
}

fn load_project(
    guard: &paredit_core_safety::authority::RootGuard,
    root: &Path,
) -> Result<Project, &'static str> {
    let config = root.join("paredit.toml");
    let mut sources = vec![config.clone()];
    let project_guard = paredit_core_safety::authority::RootGuard::new(root)
        .map_err(|_| "cannot access project directory")?;
    if project_guard.root() != root || !project_guard.root().starts_with(guard.root()) {
        return Err("cannot access project directory");
    }
    let (settings, has_config) = match project_guard.open(&config) {
        Ok(_) => {
            let loaded = paredit_core_config::load_guarded_file(&config, &project_guard, None)
                .map_err(config_error_message)?;
            if loaded.has_errors() {
                return Err("invalid paredit.toml settings");
            }
            sources = loaded
                .sources
                .iter()
                .map(|source| source.path.clone())
                .collect();
            (loaded.settings, true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            (paredit_core_config::Settings::with_defaults(), false)
        }
        Err(_) => return Err("cannot read paredit.toml"),
    };
    let configured_rules = settings.text("lint.custom-rules").map(PathBuf::from);
    let rules_dir = configured_rules
        .clone()
        .unwrap_or_else(|| root.join(".paredit/rules"));
    let signature = signature(guard, &project_guard, &sources, &rules_dir)?;
    let custom = if configured_rules.is_none() && guard.open_directory(&rules_dir).is_err() {
        CustomRules::default()
    } else {
        custom::load(Some(&rules_dir)).map_err(|_| "invalid custom rules")?
    };
    let names: Vec<_> = custom.names().collect();
    let strings = |key| {
        settings
            .list(key)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let only = strings("lint.enable");
    let exclude = strings("lint.disable");
    let categories = strings("lint.categories");
    let tags = strings("lint.tags");
    let filter = RuleFilter {
        only: &only,
        exclude: &exclude,
        categories: &categories,
        tags: &tags,
        preset: settings
            .text("lint.preset")
            .and_then(RulePreset::parse)
            .unwrap_or_default(),
        experimental: settings.boolean("lint.experimental").unwrap_or(false),
    };
    let active =
        resolve_active_rules(&filter, &names).map_err(|_| "invalid lint rule selection")?;
    let mut overrides = SeverityOverrides::new();
    for (key, severity) in [
        ("lint.warn", Severity::Warning),
        ("lint.deny", Severity::Error),
    ] {
        for selector in settings.list(key) {
            apply_severity_override(&mut overrides, selector, severity, &names)
                .map_err(|_| "invalid lint severity")?;
        }
    }
    if !has_config {
        sources = vec![config];
    }
    static GENERATION: AtomicU64 = AtomicU64::new(0);
    let generation = GENERATION
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
            value.checked_add(1)
        })
        .map_err(|_| "project generation exhausted")?;
    Ok(Project {
        custom,
        active,
        overrides,
        sources,
        rules_dir,
        signature,
        generation,
    })
}

fn config_error_message(error: paredit_core_config::ConfigError) -> &'static str {
    match error {
        paredit_core_config::ConfigError::OutsideRepository { .. } => {
            "configuration path escapes project root"
        }
        _ => "invalid paredit.toml or inherited configuration",
    }
}

pub(crate) fn project(path: &Path) -> Result<Option<Arc<Project>>, &'static str> {
    if path == Path::new("<untitled>") {
        return Ok(None);
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|_| "cannot resolve document path")?
            .join(path)
    };
    let guard = guard(&absolute)?;
    let Some(root) = discover(&guard, &absolute)? else {
        return Ok(None);
    };
    let project_guard = paredit_core_safety::authority::RootGuard::new(&root)
        .map_err(|_| "cannot access project directory")?;
    if project_guard.root() != root || !project_guard.root().starts_with(guard.root()) {
        return Err("cannot access project directory");
    }
    let mut cache = PROJECT_CACHE
        .get_or_init(Mutex::default)
        .lock()
        .map_err(|_| "project cache unavailable")?;
    if let Some(index) = cache.iter().position(|(key, _)| key == &root) {
        let (_, value) = cache.remove(index).expect("cache entry exists");
        if signature(&guard, &project_guard, &value.sources, &value.rules_dir)? == value.signature {
            cache.push_front((root, Arc::clone(&value)));
            return Ok(Some(value));
        }
    }
    let value = Arc::new(load_project(&guard, &root)?);
    cache.push_front((root, Arc::clone(&value)));
    if cache.len() > 32 {
        cache.pop_back();
    }
    Ok(Some(value))
}

pub(crate) fn merge_custom(
    mut findings: Vec<LintFinding>,
    custom: &CustomRules,
    file: &Path,
    dialect: Dialect,
    tree: &SyntaxTree,
) -> Vec<LintFinding> {
    findings.extend(
        custom
            .findings(tree, dialect)
            .into_iter()
            .map(|(rule, finding)| LintFinding {
                rule,
                path: file.to_path_buf(),
                span: finding.span,
                message: finding.message,
            }),
    );
    findings
}

pub(crate) fn retain_unsuppressed(
    findings: Vec<LintFinding>,
    text: &str,
    tree: &SyntaxTree,
) -> Vec<LintFinding> {
    let suppressions = LintSuppressions::parse_in_tree(text, tree);
    findings
        .into_iter()
        .filter(|finding| {
            let offset = finding.span.start().get().min(text.len());
            let line = text.as_bytes()[..offset]
                .iter()
                .filter(|byte| **byte == b'\n')
                .count()
                + 1;
            !suppressions.is_suppressed(finding.rule, line)
        })
        .collect()
}
