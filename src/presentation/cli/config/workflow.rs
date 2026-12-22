//! Loading the configuration once, and the four things `config` does with it.

use std::path::PathBuf;

use paredit_core_cli::{CliResult, CommandResult};

use paredit_core_cli::gate::gate_failure;
use paredit_core_cli::shared::write_artifact_with_rollback;
use paredit_core_config::load::{LoadOptions, Loaded};
use paredit_core_config::schema::{self, DefaultValue, KeySchema, ValueKind};
use paredit_core_config::settings::Vocabulary;

use crate::lint::registry::catalog::{CATEGORIES, RULES};

use super::args::{
    ConfigCheckArgs, ConfigInitArgs, ConfigLocationArgs, ConfigSchemaArgs, ConfigShowArgs,
};
use super::custom_conflicts;
use super::render;

/// The rule and category names this build registers.
///
/// Assembled here rather than in `paredit-core-config` because the registry is
/// composition root: a core package that reached for it would have to depend
/// on every lint feature to name a rule.
#[must_use]
pub const fn vocabulary() -> Vocabulary<'static> {
    Vocabulary {
        rules: &RULES,
        categories: &CATEGORIES,
    }
}

/// The shipped catalogue's rule names, widened by whatever custom rules this
/// invocation would itself load (FR-E16).
///
/// `lint.enable`/`lint.disable`/`lint.deny`/`lint.warn` are validated against
/// this list, not just [`RULES`], so that a `paredit.toml` naming a project's
/// own `defrule` rule is not rejected before `inspect lint` ever gets a chance
/// to resolve it against the loaded ruleset.
///
/// Best effort and silent on failure: a custom rule directory that does not
/// exist, or a rule file that does not parse, contributes nothing here rather
/// than blocking every command's configuration from loading at all —
/// `inspect lint` reads the same directory itself and is where that failure
/// belongs. A command-line directory takes precedence over configuration.
fn rule_names_for_this_invocation(
    boundary: Option<&paredit_core_safety::authority::RootGuard>,
    skip_ambient_config: bool,
) -> Vec<&'static str> {
    let argv: Vec<String> = std::env::args().collect();
    let explicit = crate::presentation::cli::argv::long_flag_value(&argv, "custom-rules")
        .map(PathBuf::from)
        .or_else(|| {
            if skip_ambient_config {
                return None;
            }
            let start = std::env::current_dir().ok()?;
            let options = LoadOptions::from_process(start);
            let loaded = match boundary {
                Some(root) => {
                    paredit_core_config::load::load_with_project_boundary(&options, None, root)
                }
                None => paredit_core_config::load(&options, None),
            }
            .ok()?;
            loaded.settings.text("lint.custom-rules").map(PathBuf::from)
        });

    let mut names: Vec<&'static str> = vocabulary().rules.to_vec();
    if let Ok(custom) = crate::lint::custom::load(explicit.as_deref()) {
        names.extend(custom.names());
    }
    names
}

/// Reads the configuration the way every command should read it.
///
/// One function so that `config check` cannot validate a different set of
/// files from the one the next command actually applies — a check that looks
/// somewhere else is worse than no check.
pub fn load(location: &ConfigLocationArgs) -> CliResult<Loaded> {
    let argv: Vec<String> = std::env::args().collect();
    let guarded_invocation = argv
        .iter()
        .position(|arg| arg == "inspect")
        .is_some_and(|index| {
            argv[index + 1..]
                .iter()
                .take_while(|arg| arg.as_str() != "--")
                .any(|arg| arg == "lint")
        })
        || argv
            .windows(2)
            .any(|pair| pair == ["fix", "apply"] || pair == ["fix", "plan"])
        || argv.iter().any(|arg| arg == "lsp" || arg == "serve");
    let skip_ambient_config = guarded_invocation
        && location.config.is_none()
        && std::env::var_os("PAREDIT_CONFIG").is_none()
        && paredit_core_safety::authority::current()
            .root_guard
            .as_ref()
            .is_some_and(|root| {
                std::env::current_dir()
                    .and_then(|cwd| root.open_directory(&cwd))
                    .is_err()
            });
    let boundary = if guarded_invocation
        && !skip_ambient_config
        && location.config.is_none()
        && !location.no_config
    {
        crate::lint::pipeline::validate_working_directory_config().map_err(|error| {
            paredit_core_cli::error::FeatureRefusal::message(
                paredit_core_cli::diagnosis::ErrorCode::InputUnparsable,
                error,
            )
        })?
    } else {
        None
    };
    let start = match &location.from {
        Some(directory) => directory.clone(),
        None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    };

    // `from_process` has already read the loader variables. A flag adds to
    // what they said rather than replacing it: assigning here would let an
    // unset flag switch `PAREDIT_NO_CONFIG` back off, which is the opposite of
    // what a flag defaulting to false should do.
    let mut options = LoadOptions::from_process(start);
    if location.config.is_some() {
        options.explicit.clone_from(&location.config);
    }
    options.skip_files |= location.no_config;
    options.skip_files |= skip_ambient_config;
    options.skip_environment |= location.no_config_env;

    let rule_names = rule_names_for_this_invocation(boundary.as_ref(), skip_ambient_config);
    let vocabulary = Vocabulary {
        rules: &rule_names,
        categories: &CATEGORIES,
    };

    // `core/cli` does not depend on `core/config`, so neither can define the
    // conversion between their error types — the orphan rule, and the right
    // answer anyway: choosing which documented code a configuration failure
    // earns is a composition-root decision, and this is the composition root.
    let loaded = match boundary.as_ref() {
        Some(root) => {
            paredit_core_config::load::load_with_project_boundary(&options, Some(vocabulary), root)
        }
        None => paredit_core_config::load::load(&options, Some(vocabulary)),
    };
    loaded.map_err(|error| {
        paredit_core_cli::error::FeatureRefusal::new(
            paredit_core_cli::diagnosis::ErrorCode::InputUnparsable,
            &error,
        )
        .into()
    })
}

pub fn check(args: ConfigCheckArgs) -> CommandResult {
    let mut loaded = load(&args.location)?;
    // `check_conflicts` inside `paredit-core-config` cannot see a custom
    // rule's own `:severity` — that would mean a core package depending on a
    // feature package — so the cross-check between `lint.warn`/`lint.deny`
    // and what `.paredit/rules/*.lisp` itself declares happens here instead.
    let custom_rule_conflicts = custom_conflicts::conflicts(&loaded);
    loaded.diagnostics.extend(custom_rule_conflicts);
    render::print_check(&loaded, args.output)?;

    if loaded.has_errors() && !args.no_fail {
        let count = loaded
            .diagnostics
            .iter()
            .filter(|d| d.severity() == paredit_core_config::Severity::Error)
            .count();
        return Err(gate_failure(format!(
            "configuration has {count} error{}",
            if count == 1 { "" } else { "s" }
        )));
    }
    Ok(())
}

pub fn show(args: ConfigShowArgs) -> CliResult<()> {
    let loaded = load(&args.location)?;

    if let Some(key) = &args.key {
        if schema::lookup(key).is_none() {
            let hint = schema::nearest_key(key)
                .map_or_else(String::new, |near| format!(" (did you mean `{near}`?)"));
            return Err(paredit_core_cli::error::FeatureRefusal::message(
                paredit_core_cli::diagnosis::ErrorCode::ArgumentFlagCombination,
                format!(
                    "`{key}` is not a configuration key{hint}. \
                     Run `paredit config schema` for the full list."
                ),
            )
            .into());
        }
    }

    let injections = match &args.for_command {
        None => None,
        Some(command_path) => Some(
            crate::presentation::cli::config_bridge::plan_for(
                command_path,
                &loaded.settings,
                &<crate::presentation::cli::Cli as clap::CommandFactory>::command(),
            )
            .ok_or_else(|| {
                paredit_core_cli::error::FeatureRefusal::message(
                    paredit_core_cli::diagnosis::ErrorCode::ArgumentFlagCombination,
                    format!(
                        "`{command_path}` is not a command. Pass a full path such as \
                         \"inspect lint\"; `paredit inspect capabilities` lists them all."
                    ),
                )
            })?,
        ),
    };

    render::print_show(
        &loaded,
        args.key.as_deref(),
        args.changed_only,
        injections.as_deref(),
        args.output,
    )
}

pub fn schema_report(args: ConfigSchemaArgs) -> CliResult<()> {
    render::print_schema(args.output)
}

pub fn init(args: ConfigInitArgs) -> CliResult<()> {
    let contents = template(args.all_keys);

    if paredit_core_cli::runtime::current().dry_run {
        print!("{contents}");
        return Ok(());
    }

    let path = init_path(&args)?;
    if path.exists() {
        return Err(paredit_core_cli::error::FeatureRefusal::message(
            paredit_core_cli::diagnosis::ErrorCode::ArgumentFlagCombination,
            format!(
                "refusing to overwrite {}: delete it first, or use --dry-run to print the template",
                path.display()
            ),
        )
        .into());
    }
    write_artifact_with_rollback(path.clone(), contents.clone())?;
    render::print_init(&path, &contents, args.output)
}

fn init_path(args: &ConfigInitArgs) -> CliResult<PathBuf> {
    if let Some(path) = &args.path {
        return Ok(path.clone());
    }
    let working = std::env::current_dir()?;
    if !args.repository_root {
        return Ok(working.join("paredit.toml"));
    }

    let mut current = Some(working.as_path());
    while let Some(directory) = current {
        if directory.join(".git").exists() {
            return Ok(directory.join("paredit.toml"));
        }
        current = directory.parent();
    }
    Err(paredit_core_cli::error::FeatureRefusal::message(
        paredit_core_cli::diagnosis::ErrorCode::ArgumentNeedsRepository,
        "--repository-root found no ancestor holding a .git; pass --path instead",
    )
    .into())
}

/// A starting `paredit.toml`, generated from the schema.
///
/// Generated rather than kept as a fixture for the usual reason: a template
/// maintained by hand goes stale the first time a key is added, and a stale
/// template teaches the wrong schema to everyone who copies it.
fn template(all_keys: bool) -> String {
    let mut out = String::from(
        "# paredit configuration. Generated by `paredit config init`.\n\
         # Every key is documented by `paredit config schema`, and every key can be\n\
         # overridden by the environment variable shown beside it.\n\
         #\n\
         # Layers, lowest precedence first: built-in defaults, the user's file,\n\
         # this repository's file, each nested directory's file, then PAREDIT_*.\n",
    );

    let mut current_table = "";
    for entry in &schema::SCHEMA {
        let (table, leaf) = split_key(entry.key);
        if table != current_table {
            out.push('\n');
            if !table.is_empty() {
                out.push_str(&format!("[{table}]\n"));
            }
            current_table = table;
        }

        out.push_str(&format!("# {}\n", entry.summary));
        out.push_str(&format!("# {} · {}\n", kind_hint(entry), entry.env_var()));
        match (entry.default.display(), all_keys) {
            // A key with no default has nothing to show commented out but its
            // own name, which is still the useful half.
            (Some(value), true) => out.push_str(&format!("{leaf} = {value}\n")),
            (Some(value), false) => out.push_str(&format!("# {leaf} = {value}\n")),
            (None, _) => out.push_str(&format!("# {leaf} = {}\n", placeholder(entry))),
        }
    }
    out
}

fn split_key(key: &str) -> (&str, &str) {
    key.rsplit_once('.')
        .map_or(("", key), |(table, leaf)| (table, leaf))
}

fn kind_hint(entry: &KeySchema) -> String {
    match entry.kind {
        ValueKind::Choice(choices) => format!("one of: {}", choices.join(", ")),
        ValueKind::Integer { min, max } => format!("integer {min}..={max}"),
        other => other.label().to_owned(),
    }
}

/// What an unset key would plausibly be set to, so the commented line is
/// copyable rather than a shape puzzle.
fn placeholder(entry: &KeySchema) -> String {
    debug_assert!(matches!(entry.default, DefaultValue::Unset));
    match entry.kind {
        ValueKind::Boolean => "false".to_owned(),
        ValueKind::Integer { min, .. } => min.to_string(),
        ValueKind::Choice(choices) => format!("\"{}\"", choices.first().copied().unwrap_or("")),
        ValueKind::Text => "\"path/to/file\"".to_owned(),
        _ => "[]".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The template has to be a file the loader accepts, or `config init`
    /// hands out something `config check` rejects.
    #[test]
    fn the_generated_template_parses_and_validates() {
        for all_keys in [false, true] {
            let text = template(all_keys);
            let document = paredit_core_config::toml::parse(&text)
                .unwrap_or_else(|error| panic!("template (all_keys={all_keys}) parses: {error}"));

            let mut settings = paredit_core_config::Settings::with_defaults();
            for entry in &document.entries {
                let diagnostics = settings.apply(
                    &entry.key,
                    &entry.value,
                    &paredit_core_config::Origin::file(
                        paredit_core_config::Layer::Repository,
                        "paredit.toml",
                        entry.line,
                    ),
                    Some(vocabulary()),
                );
                assert!(
                    diagnostics.is_empty(),
                    "template key {} is rejected: {diagnostics:?}",
                    entry.key
                );
            }
        }
    }

    /// With every key commented out, the template configures nothing — which
    /// is what "a starting point" has to mean.
    #[test]
    fn the_default_template_sets_no_keys() {
        let document = paredit_core_config::toml::parse(&template(false)).expect("parses");
        assert!(document.entries.is_empty());
    }

    #[test]
    fn the_all_keys_template_writes_every_key_that_has_a_default() {
        let document = paredit_core_config::toml::parse(&template(true)).expect("parses");
        let with_defaults = schema::SCHEMA
            .iter()
            .filter(|entry| entry.default.display().is_some())
            .count();
        assert_eq!(document.entries.len(), with_defaults);
    }

    #[test]
    fn every_key_carries_its_environment_variable_in_the_template() {
        let text = template(false);
        for entry in &schema::SCHEMA {
            assert!(
                text.contains(&entry.env_var()),
                "{} does not document {}",
                entry.key,
                entry.env_var()
            );
        }
    }
}
