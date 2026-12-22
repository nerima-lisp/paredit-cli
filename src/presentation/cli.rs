macro_rules! safe_text {
    ($value:expr) => {
        crate::presentation::cli::terminal_safe(&$value)
    };
}

use paredit_feature_function_parameter::add_ignore_declaration::cli as add_ignore_declaration;
mod analysis_report;
mod argv;
use paredit_feature_editor::basic_edit;
mod capabilities;
mod command;
mod config;
mod config_bridge;
mod contract;
use paredit_feature_editor::kill_ring_report::cli as kill_ring_report;
use paredit_feature_project_analysis::dependency_report::cli as dependency_report;

// `args`, `shared`, and `gate` live in `paredit-core-cli`. `contract` stays here:
// it enumerates three features' capabilities, which makes it composition root
// data.
use paredit_core_cli::{CommandFailure, CommandResult, args, diagnosis, gate, messages, shared};
// The composition root imports each feature's CLI slice.
use paredit_feature_change_summary::change_summary::cli as change_summary;
use paredit_feature_code_metrics::cohesion_report::cli as cohesion_report;
use paredit_feature_code_metrics::debt_score_report::cli as debt_score_report;
use paredit_feature_code_metrics::docstring_report::cli as docstring_report;
use paredit_feature_code_metrics::duplication_ratio_report::cli as duplication_ratio_report;
use paredit_feature_code_metrics::hotspot_report::cli as hotspot_report;
use paredit_feature_code_metrics::indentation_report::cli as indentation_report;
use paredit_feature_code_metrics::line_metrics_report::cli as line_metrics_report;
use paredit_feature_code_metrics::todo_report::cli as todo_report;
use paredit_feature_data_report::data_check_report::cli as data_check_report;
use paredit_feature_external_check::external_diagnostics_report::cli as external_diagnostics_report;
use paredit_feature_extract::extract_constant::cli as extract_constant;
use paredit_feature_extract::extract_function::cli as extract_function;
use paredit_feature_extract::extract_local_function::cli as extract_local_function;
use paredit_feature_form_transform::replace_forms::cli as replace_forms;
use paredit_feature_form_transform::thread_expression::cli as thread_expression;
use paredit_feature_form_transform::unthread_expression::cli as unthread_expression;
use paredit_feature_form_transform::unwrap_body::cli as unwrap_body;
use paredit_feature_form_transform::unwrap_call::cli as unwrap_call;
use paredit_feature_generate::generate_accessors::cli as generate_accessors;
use paredit_feature_generate::generate_defgeneric::cli as generate_defgeneric;
use paredit_feature_generate::generate_defpackage::cli as generate_defpackage;
use paredit_feature_generate::generate_defsystem::cli as generate_defsystem;
use paredit_feature_generate::generate_docstring::cli as generate_docstring;
use paredit_feature_generate::generate_tests::cli as generate_tests;
use paredit_feature_inline::inline_function::cli as inline_function;
use paredit_feature_inline::inline_lambda::cli as inline_lambda;
use paredit_feature_inline::inline_let::cli as inline_let;
use paredit_feature_inline::inline_local_function::cli as inline_local_function;
use paredit_feature_inline::inline_symbol_macro::cli as inline_symbol_macro;
use paredit_feature_lisp_analysis::circular_literal_report::cli as circular_literal_report;
use paredit_feature_lisp_analysis::class_hierarchy_report::cli as class_hierarchy_report;
use paredit_feature_lisp_analysis::format_directive_report::cli as format_directive_report;
use paredit_feature_lisp_analysis::generic_dispatch_report::cli as generic_dispatch_report;
use paredit_feature_lisp_analysis::loop_report::cli as loop_report;
use paredit_feature_lisp_analysis::macro_expansion_report::cli as macro_expansion_report;
use paredit_feature_lisp_analysis::macro_hygiene_report::cli as macro_hygiene_report;
use paredit_feature_lisp_analysis::method_combination_report::cli as method_combination_report;
use paredit_feature_lisp_analysis::package_lock_report::cli as package_lock_report;
use paredit_feature_lisp_analysis::read_conditional_report::cli as read_conditional_report;
use paredit_feature_lisp_analysis::read_time_eval_report::cli as read_time_eval_report;
use paredit_feature_lisp_analysis::readtable_case_report::cli as readtable_case_report;
use paredit_feature_lisp_analysis::restart_report::cli as restart_report;
use paredit_feature_migrate::{MigrateCommand, migrate};
use paredit_feature_project_inventory::api_diff_report::cli as api_diff_report;
use paredit_feature_project_inventory::api_surface_report::cli as api_surface_report;
use paredit_feature_project_inventory::blame_report::cli as blame_report;
use paredit_feature_project_inventory::external_system_report::cli as external_system_report;
use paredit_feature_project_inventory::keyword_arity_report::cli as keyword_arity_report;
use paredit_feature_project_inventory::license_header_report::cli as license_header_report;
use paredit_feature_project_inventory::license_report::cli as license_report;
use paredit_feature_project_inventory::serial_consistency_report::cli as serial_consistency_report;
use paredit_feature_project_inventory::symbol_index_report::cli as symbol_index_report;
use paredit_feature_project_inventory::test_map_report::cli as test_map_report;
use paredit_feature_project_inventory::unreachable_expression_report::cli as unreachable_expression_report;
use paredit_feature_query::count_report::cli as query_count;
use paredit_feature_query::find_report::cli as query_find;
use paredit_feature_query::replace::cli as query_replace;
use paredit_feature_schema_check::{SchemaCommand, schema};
use paredit_feature_selector::resolve_report::cli as resolve_report;
use paredit_feature_semantic_report::constant_report::cli as constant_report;
use paredit_feature_semantic_report::effect_report::cli as effect_report;
use paredit_feature_semantic_report::fold_constants::cli as fold_constants;
use paredit_feature_semantic_report::magic_number_report::cli as magic_number_report;
use paredit_feature_semantic_report::narrowing_report::cli as narrowing_report;
use paredit_feature_semantic_report::type_report::cli as type_report;
use paredit_feature_semantic_report::value_propagation_report::cli as value_propagation_report;
use paredit_feature_similarity::clone_report::cli as clone_report;
use paredit_feature_similarity::duplicate_report::cli as duplicate_report;
use paredit_feature_similarity::similarity_report::cli as similarity_report;
use paredit_feature_structural_diff::structural_diff::cli as structural_diff;
use paredit_feature_structural_diff::structural_patch::cli as structural_patch;
mod dispatch;
use paredit_feature_emacs_lisp::file_report::cli as emacs_lisp_file_report;
mod fix;
mod lint_report;
mod semantic_coverage_report;
use paredit_feature_editor::writability_report::cli as writability_report;

use std::process::ExitCode;

use clap::{Args, Parser};
use serde_json::json;

use args::*;
use command::Command;
pub(crate) use shared::{terminal_safe, terminal_safe_error_chain};

#[derive(Debug, Parser)]
#[command(
    name = "paredit",
    version,
    about,
    long_about = None,
    after_help = "Canonical namespaces, by what a change costs to undo:\n  `paredit inspect ...` reads and reports without writing.\n  `paredit edit ...` transforms one selected form; stdout by default, --write to update the file.\n  `paredit refactor ...` plans, previews, verifies, and applies semantic changes.\n\nAnd by what you are trying to do, over a file set rather than one form:\n  `paredit query ...` searches, counts, and rewrites by S-expression pattern.\n  `paredit fix ...` applies the lint auto-fixes (the write side of `inspect lint`).\n  `paredit migrate ...` runs a named, dialect-scoped codemod recipe.\n\n`paredit generate ...` creates source and `paredit schema ...` validates data.\n`paredit completions <shell>` prints a shell completion script.\nRun `paredit inspect capabilities --output json` for a machine-readable catalog of every command and flag."
)]
struct Cli {
    /// Emit JSON on one line.
    #[arg(long, global = true)]
    compact_json: bool,
    /// Write nothing to disk. Suppresses --write on every command, whatever
    /// else the command line says, so a wrapper can append it unconditionally.
    #[arg(long, global = true)]
    dry_run: bool,
    /// Emit JSON Lines progress on stderr, one object per line, for
    /// operations long enough that silence looks like a hang.
    #[arg(long, global = true)]
    progress: bool,
    /// Whether text output may use ANSI color. `auto` follows the
    /// destination terminal, forced off by `NO_COLOR`/`TERM=dumb`, forced on
    /// by `CLICOLOR_FORCE`/`FORCE_COLOR` (the off signals win).
    #[arg(long, global = true, value_enum)]
    color: Option<paredit_core_cli::color::ColorMode>,
    /// Delegate stdout to `$PAGER` (falling back to `less`) when it is a
    /// terminal. Never on by default: unlike `--color`, this changes the
    /// interaction itself.
    #[arg(long, global = true)]
    paginate: bool,
    /// Add a plain-language line to a text-mode failure, describing the error
    /// category the way `--output json` already does. Off by default so the
    /// existing stderr rendering is byte-for-byte unchanged.
    #[arg(long, global = true)]
    plain_language: bool,
    /// On a failure, print the full explanation from this error code's own
    /// `docs/src/reference/errors.org` section — the same text `doc_url`
    /// links to — inline, with no network access. Named `--explain-error`
    /// rather than `--explain` because `inspect lint --explain <RULE>` and
    /// `migrate explain` already claim that spelling for unrelated things.
    #[arg(long, global = true)]
    explain_error: bool,
    /// Permission bits a brand-new file is created with, octal without a
    /// leading 0 (for example 644). Unix only; the built-in default is 600.
    #[arg(long, global = true, value_name = "MODE")]
    new_file_mode: Option<String>,
    /// Refuse a write whose parent directory climbs through a symlink above
    /// its immediate parent (which is refused unconditionally already). Off
    /// by default: `/tmp` is a symlink to `/private/tmp` on macOS, and this
    /// would refuse writes there along with any similar stable redirection.
    #[arg(long, global = true)]
    refuse_symlinked_ancestors: bool,
    /// Declared encoding of source files this run reads (shift_jis, euc-jp,
    /// iso-8859-1, windows-1252, utf-8, ...); a WHATWG label, case
    /// insensitive. Only utf-8 (the default) supports --write: a write under
    /// any other declared encoding is refused rather than silently
    /// re-encoded.
    #[arg(long, global = true, value_name = "LABEL")]
    encoding: Option<String>,
    #[command(subcommand)]
    command: Command,
    #[command(flatten)]
    budget: BudgetArgs,
}

/// The bounds that apply to whichever command runs.
///
/// Declared once on the root and marked `global`, so every subcommand accepts
/// them and `inspect capabilities` lists them everywhere without 275 arg
/// structs repeating the same four flags. They are resolved before dispatch
/// and published process-wide; nothing downstream is handed a budget it could
/// forget to honour.
#[derive(Debug, Args)]
struct BudgetArgs {
    /// Wall-clock budget in milliseconds. Checked between files; unset means no budget.
    #[arg(long, global = true, value_name = "MILLIS")]
    timeout_ms: Option<u64>,
    /// Ceiling on one document read, for example 8MiB. May lower the default, never raise it.
    #[arg(long, global = true, value_name = "SIZE")]
    max_input_bytes: Option<String>,
    /// Ceiling on one file found by a directory scan. May lower the default, never raise it.
    #[arg(long, global = true, value_name = "SIZE")]
    max_file_bytes: Option<String>,
    /// Ceiling on the bytes one scan reads in total. May lower the default, never raise it.
    #[arg(long, global = true, value_name = "SIZE")]
    max_total_bytes: Option<String>,
    /// Ceiling on the files one scan may yield. May lower the default, never raise it.
    #[arg(long, global = true, value_name = "COUNT")]
    max_files: Option<usize>,
    /// Workers for multi-file analysis. 0 uses every core; 1 is fully serial.
    #[arg(long, global = true, value_name = "COUNT", default_value_t = 0)]
    jobs: usize,
}

/// The environment spelling of `--dry-run`, for wrapping a whole session.
const DRY_RUN_VAR: &str = "PAREDIT_DRY_RUN";

#[must_use]
pub fn run() -> ExitCode {
    use clap::CommandFactory;

    let invocation: Vec<String> = std::env::args().collect();
    let preliminary = Cli::command()
        .ignore_errors(true)
        .try_get_matches_from(&invocation)
        .unwrap_or_else(|error| error.exit());
    let read_only = std::env::var("PAREDIT_READ_ONLY").is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    }) || argv::long_flags_present(&invocation)
        .iter()
        .any(|flag| flag == "read-only");
    let surface = match preliminary.subcommand_name() {
        Some("mcp") => paredit_core_safety::authority::ExecutionSurface::McpRun,
        Some("serve") => paredit_core_safety::authority::ExecutionSurface::HttpServe,
        Some("lsp") => paredit_core_safety::authority::ExecutionSurface::Lsp,
        _ => paredit_core_safety::authority::ExecutionSurface::CliDirect,
    };
    let root = matches!(
        surface,
        paredit_core_safety::authority::ExecutionSurface::McpRun
            | paredit_core_safety::authority::ExecutionSurface::HttpServe
    )
    .then(|| argv::long_flag_value(&invocation, "root").map(std::path::PathBuf::from))
    .flatten()
    .or_else(|| std::env::var_os("PAREDIT_ROOT").map(std::path::PathBuf::from));
    let root_guard = match root
        .as_deref()
        .map(paredit_core_safety::authority::RootGuard::new)
        .transpose()
    {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!("refusal.workspace: {error}");
            return ExitCode::FAILURE;
        }
    };
    if paredit_core_safety::authority::install(paredit_core_safety::authority::Authority {
        surface,
        read_only,
        dry_run: is_dry_run(&invocation),
        root_guard,
    })
    .is_err()
    {
        eprintln!("Error: authority was already initialized");
        return ExitCode::FAILURE;
    }
    let (cli, effective_invocation) = bootstrap();
    if let Command::Inspect {
        changed_only: true,
        command,
    } = &cli.command
    {
        let output = match command {
            command::InspectCommand::Impact(args) => Some(args.output),
            command::InspectCommand::Calls(args) => Some(args.output),
            command::InspectCommand::Symbols(args) => Some(args.output),
            command::InspectCommand::CallGraph(args) => Some(args.output),
            command::InspectCommand::UnusedDefinitions(args) => Some(args.output),
            _ => None,
        };
        if !matches!(output, Some(OutputFormat::Json)) {
            eprintln!("Error: --changed-only requires a supported multi-file JSON report");
            return ExitCode::from(2);
        }
    }
    if let Command::Refactor {
        changed_only: true,
        command,
        ..
    } = &cli.command
    {
        let name = preliminary
            .subcommand_matches("refactor")
            .and_then(clap::ArgMatches::subcommand_name);
        let tree = Cli::command();
        let leaf = name.and_then(|name| tree.find_subcommand("refactor")?.find_subcommand(name));
        let single_file = leaf.is_some_and(|leaf| {
            let mut ids = leaf.get_arguments().map(|arg| arg.get_id().as_str());
            ids.any(|id| id == "file")
                && !leaf
                    .get_arguments()
                    .any(|arg| matches!(arg.get_id().as_str(), "files" | "roots"))
        });
        let unsupported = matches!(
            command,
            command::RefactorCommand::Patch(_)
                | command::RefactorCommand::CreateCheckpoint(_)
                | command::RefactorCommand::ListCheckpoints(_)
                | command::RefactorCommand::RestoreCheckpoint(_)
                | command::RefactorCommand::DeleteCheckpoint(_)
        );
        if single_file
            || unsupported
            || argv::effective_output_format(&effective_invocation, &tree).as_deref()
                == Some("text")
            || argv::long_flags_present(&invocation)
                .iter()
                .any(|flag| flag == "diff")
        {
            eprintln!("Error: --changed-only requires a multi-file JSON report");
            return ExitCode::from(2);
        }
    }
    let final_surface = match &cli.command {
        Command::Mcp(_) => paredit_core_safety::authority::ExecutionSurface::McpRun,
        Command::Serve(_) => paredit_core_safety::authority::ExecutionSurface::HttpServe,
        Command::Lsp(_) => paredit_core_safety::authority::ExecutionSurface::Lsp,
        _ => paredit_core_safety::authority::ExecutionSurface::CliDirect,
    };
    let final_root = match &cli.command {
        Command::Mcp(args) => args.root.clone(),
        Command::Serve(args) => args.root.clone(),
        _ => None,
    }
    .or_else(|| std::env::var_os("PAREDIT_ROOT").map(std::path::PathBuf::from));
    if final_surface != surface
        || final_root != root
        || matches!(&cli.command, Command::Mcp(args) if args.read_only && !read_only)
    {
        eprintln!("Error: command authority changed during bootstrap");
        return ExitCode::FAILURE;
    }
    if (read_only || is_dry_run(&invocation)) && !matches!(&cli.command, Command::Mcp(_)) {
        let lint_fix_preview = !read_only
            && is_dry_run(&invocation)
            && matches!(
                &cli.command,
                Command::Inspect {
                    command: command::InspectCommand::Lint(_),
                    ..
                }
            );
        let mut arguments = invocation
            .iter()
            .skip(1)
            .filter(|arg| !(is_dry_run(&invocation) && !read_only && arg.as_str() == "--write"))
            .filter(|arg| !(lint_fix_preview && arg.as_str() == "--fix"))
            .cloned()
            .collect::<Vec<_>>();
        if is_dry_run(&invocation) && !arguments.iter().any(|arg| arg == "--dry-run") {
            arguments.push("--dry-run".to_owned());
        }
        if paredit_core_safety::authority::classify_arguments(&arguments)
            .into_iter()
            .any(|effect| {
                paredit_core_safety::authority::current()
                    .check(effect, None)
                    .is_err()
            })
        {
            let failure = paredit_core_cli::IoRefusal::DryRun.into();
            return report_failure(&failure, &invocation, cli.plain_language, cli.explain_error);
        }
    }
    if let Err(error) = install_budget(&cli.budget) {
        eprintln!("Error: {}", terminal_safe_error_chain(&error));
        // A rejected limit is a usage error: the command line, not the source,
        // is what has to change.
        return ExitCode::from(2);
    }

    let plain_language = cli.plain_language;
    let explain_error = cli.explain_error;

    // The protocol servers and interactive sessions own their own exit status,
    // and are therefore taken before dispatch. A session normally ends with
    // the client closing the pipe or the editor restoring the terminal.
    let command = match cli.command {
        Command::Lsp(args) => return crate::presentation::lsp::lsp(args),
        Command::Mcp(args) => return crate::presentation::mcp::mcp(args),
        Command::Serve(args) => return crate::presentation::serve::serve(args),
        Command::Tui(args) => return crate::presentation::tui::tui(args),
        Command::Editor(args) => return crate::presentation::editor::editor(args),
        command => command,
    };

    #[cfg(unix)]
    let pager = paredit_core_cli::pager::maybe_start();
    let exit_code = match dispatch::dispatch(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => report_failure(&error, &invocation, plain_language, explain_error),
    };
    #[cfg(unix)]
    if let Some(pager) = pager {
        pager.finish();
    }
    exit_code
}

/// Parses `--new-file-mode`'s value: octal permission bits, `chmod`-style
/// (no `0o` prefix required, though it is accepted), bounded to the
/// `rwxrwxrwx` range so the flag cannot hand out setuid/setgid/sticky bits on
/// a plain file by typing one digit too many.
fn parse_new_file_mode(value: &str) -> Result<u32, &'static str> {
    let digits = value.strip_prefix("0o").unwrap_or(value);
    let mode = u32::from_str_radix(digits, 8).map_err(|_| "not an octal number")?;
    if mode > 0o777 {
        return Err("must be within 000-777");
    }
    Ok(mode)
}

/// Whether this run may not write.
fn is_dry_run(argv: &[String]) -> bool {
    argv.iter().any(|token| token == "--dry-run")
        || std::env::var(DRY_RUN_VAR).is_ok_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
}

/// Removes `--write` when the run is a dry run.
///
/// `--write` is the one flag every mutating command in this tool spells the
/// same way, which is what makes a single uniform `--dry-run` possible at all:
/// removing it is exactly "write nothing", on all ~80 mutating commands, with
/// no argument struct having to know the flag exists.
///
/// Done here rather than inside each command so a harness can append
/// `--dry-run` to a command line it did not construct and be certain. A
/// per-command opt-in would be a guarantee with 80 places to have missed.
fn suppress_writes_when_dry(argv: Vec<String>) -> Vec<String> {
    if !is_dry_run(&argv) {
        return argv;
    }

    let mut suppressed = false;
    let mut kept = Vec::with_capacity(argv.len());
    let mut past_separator = false;
    for token in argv {
        // After `--` everything is a file name, and one that happens to be
        // called `--write` is still a file name.
        if token == "--" {
            past_separator = true;
        }
        if !past_separator && token == "--write" {
            suppressed = true;
            continue;
        }
        kept.push(token);
    }

    // Never silent: the caller asked for a write and is not getting one.
    if suppressed {
        eprintln!(
            "Note: {}",
            messages::say(messages::Message::DryRunSuppressedWrite)
        );
    }
    kept
}

fn parse_validated(argv: &[String]) -> Result<Cli, clap::Error> {
    use clap::CommandFactory;
    parse_validated_command(argv, Cli::command())
}

fn parse_validated_command(argv: &[String], command: clap::Command) -> Result<Cli, clap::Error> {
    use clap::FromArgMatches;

    let needs_suppression = is_dry_run(argv)
        && argv
            .iter()
            .take_while(|arg| arg.as_str() != "--")
            .any(|arg| arg == "--write");
    if !needs_suppression {
        let mut matches = command.try_get_matches_from(argv)?;
        return Cli::from_arg_matches_mut(&mut matches);
    }
    let mut matches = command.clone().try_get_matches_from(argv)?;
    let _parsed = Cli::from_arg_matches_mut(&mut matches)?;
    fn relax_validated_requirements(command: clap::Command) -> clap::Command {
        command
            .mut_args(|arg| {
                if ["into", "undo_out", "verify_command", "group_by_impact_area"]
                    .contains(&arg.get_id().as_str())
                {
                    arg.requires(clap::builder::Resettable::Reset)
                } else {
                    arg
                }
            })
            .mut_subcommands(relax_validated_requirements)
    }
    let suppressed = suppress_writes_when_dry(argv.to_vec());
    let mut matches = relax_validated_requirements(command).try_get_matches_from(suppressed)?;
    Cli::from_arg_matches_mut(&mut matches)
}

pub(crate) fn valid_invocation(argv: &[String]) -> bool {
    Cli::try_parse_from(std::iter::once("paredit").chain(argv.iter().map(String::as_str))).is_ok()
}

/// Prints a failure with its stable code and whatever would get past it, in
/// the format this invocation was already going to be read in.
fn report_failure(
    failure: &CommandFailure,
    invocation: &[String],
    plain_language: bool,
    explain_error: bool,
) -> ExitCode {
    use clap::CommandFactory;

    let root = Cli::command();
    let context = diagnosis::Context {
        file: argv::long_flag_value(invocation, "file"),
        command_path: argv::resolve_leaf(invocation, &root).map(|(_, path)| path),
    };
    let diagnosis = diagnosis::diagnose(failure, &context);
    // `None` when `--explain-error` was not passed, so the flag stays a pure
    // opt-in: the byte-for-byte-unchanged guarantee `plain_language` already
    // makes for text mode extends to the JSON envelope's new key too.
    let explanation = explain_error
        .then(|| diagnosis.code.explanation())
        .flatten();

    // JSON on stderr when the report itself would have been JSON. An agent
    // that asked for a machine-readable answer should not have to parse
    // English to find out why it did not get one.
    if argv::effective_output_format(invocation, &root).as_deref() == Some("json") {
        let mut error_json = diagnosis.to_json();
        // The doc-embedded prose is trusted, compiled-in content — not a
        // value the caller chose — so it is not run through `terminal_safe`
        // the way `message` and `candidates[].preview` are.
        error_json["explanation"] = json!(explanation);
        let envelope = json!({
            "schema_version": 1,
            "status": "error",
            "command": context.command_path.as_deref(),
            "error": error_json,
        });
        // Not wrapped in `terminal_safe`: the values inside were escaped when
        // the envelope was built, and escaping the serialized document would
        // turn its own newlines into `\u{a}` and stop it being JSON.
        eprintln!(
            "{}",
            paredit_core_cli::runtime::json_string(&envelope)
                .unwrap_or_else(|_| envelope.to_string())
        );
    } else {
        let painter = paredit_core_cli::color::Painter::stderr();
        eprintln!(
            "{} [{}]: {}",
            painter.red(messages::say(messages::Message::ErrorPrefix)),
            diagnosis.code,
            terminal_safe_error_chain(failure)
        );
        // Labelled with the category's own identifier rather than a translated
        // prefix, so the line reads the same way `  try: ...` does and the
        // reader can match the label against the JSON envelope's `category`.
        if plain_language {
            eprintln!(
                "  {}: {}",
                painter.cyan(diagnosis.code.category().label()),
                diagnosis.category_description
            );
        }
        // Best-effort: the file may have moved or changed since the failure,
        // in which case there is nothing to point a caret at and this simply
        // prints no excerpt rather than a wrong one.
        if let Some(caret) = caret_for_failure(&diagnosis, context.file.as_deref()) {
            eprintln!("{caret}");
        }
        // Only `selection.ambiguous` ever populates this — see FR-002 — so
        // the "already listed alongside this error" repair below is true in
        // text mode too, not only in the JSON envelope's `candidates`.
        if !diagnosis.candidates.is_empty() {
            eprintln!(
                "{}:",
                painter.cyan(messages::say(messages::Message::CandidatesPrefix))
            );
            for candidate in &diagnosis.candidates {
                eprintln!(
                    "  {}\t{}-{}\t{}",
                    terminal_safe(&candidate.path),
                    candidate.start,
                    candidate.end,
                    terminal_safe(&candidate.preview)
                );
            }
        }
        for repair in &diagnosis.repairs {
            match &repair.command {
                Some(command) => {
                    eprintln!(
                        "  {}: {} — {}",
                        painter.cyan(messages::say(messages::Message::RepairPrefix)),
                        repair.detail(),
                        terminal_safe(command)
                    );
                }
                None => eprintln!(
                    "  {}: {}",
                    painter.cyan(messages::say(messages::Message::RepairPrefix)),
                    repair.detail()
                ),
            }
        }
        if let Some(explanation) = explanation {
            eprintln!();
            eprintln!(
                "{}:",
                painter.cyan(messages::say(messages::Message::ExplainPrefix))
            );
            eprintln!("{explanation}");
        }
    }

    ExitCode::from(diagnosis.code.exit_code())
}

/// The caret excerpt for a failure, when it named a byte position and a file
/// to read it from.
///
/// Re-reads the file rather than reusing whatever the command already had in
/// memory: by the time a failure is reported, that buffer is gone, and a
/// second read is the same trade the rest of the repair suggestions already
/// make (`RepairRereadFile` and friends). A read that fails - the file moved,
/// permissions changed - is silently swallowed: the error already printed is
/// the operative one, and a second, unrelated I/O failure here would only
/// obscure it.
fn caret_for_failure(diagnosis: &diagnosis::Diagnosis, file: Option<&str>) -> Option<String> {
    let offset = diagnosis.offset?;
    let source = std::fs::read_to_string(file?).ok()?;
    diagnosis::render_caret(&source, offset)
}

/// Prints a warning — the run continues, but not quite as asked — in the
/// format this invocation was already going to be read in.
///
/// Mirrors [`report_failure`]'s JSON/text split for the same reason: a
/// caller that asked for `--output json` should not have to fall back to
/// parsing English stderr to learn a configuration file was ignored. Text
/// mode is unchanged from before this existed - `"Warning: {message}"` on
/// stderr - so this only adds a reading, never removes one.
fn report_warning(message: &str, argv: &[String]) {
    use clap::CommandFactory;

    let root = Cli::command();
    if argv::effective_output_format(argv, &root).as_deref() == Some("json") {
        let envelope = json!({
            "schema_version": 1,
            "status": "warning",
            "command": argv::resolve_leaf(argv, &root).map(|(_, path)| path),
            "warning": { "message": terminal_safe(message).to_string() },
        });
        eprintln!(
            "{}",
            paredit_core_cli::runtime::json_string(&envelope)
                .unwrap_or_else(|_| envelope.to_string())
        );
    } else {
        eprintln!("Warning: {}", terminal_safe(message));
    }
}

/// Reads the configuration, installs what acts below the argument layer, and
/// parses the command line the configuration has contributed to.
///
/// Ordered so that failure is always survivable. A configuration that cannot
/// be read leaves the command running unconfigured with a warning, rather than
/// refusing to run at all: `paredit config check` is where a broken file
/// should be diagnosed, and a tool that will not start is a bad place to learn
/// that a file two directories up has a typo.
fn compact_json_requested(argv: &[String]) -> bool {
    argv::long_flags_present(argv)
        .iter()
        .any(|flag| flag == "compact-json")
        || std::env::var("PAREDIT_COMPACT_JSON")
            .is_ok_and(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "true"))
}

fn bootstrap() -> (Cli, Vec<String>) {
    use clap::CommandFactory;

    let argv: Vec<String> = std::env::args().collect();
    let server_outside_root = matches!(
        paredit_core_safety::authority::current().surface,
        paredit_core_safety::authority::ExecutionSurface::HttpServe
            | paredit_core_safety::authority::ExecutionSurface::Lsp
    ) && paredit_core_safety::authority::current()
        .root_guard
        .as_ref()
        .is_some_and(|root| {
            std::env::current_dir()
                .and_then(|cwd| root.open_directory(&cwd))
                .is_err()
        });
    if server_outside_root {
        return (
            parse_validated(&argv).unwrap_or_else(|error| error.exit()),
            argv,
        );
    }
    let loaded = match config::workflow::load(&config::args::ConfigLocationArgs::default()) {
        Ok(loaded) => loaded,
        Err(error) => {
            let flags = argv::long_flags_present(&argv);
            let surface = Cli::command()
                .ignore_errors(true)
                .try_get_matches_from(&argv)
                .ok()
                .and_then(|matches| matches.subcommand_name().map(str::to_owned));
            let runtime = paredit_core_cli::runtime::RuntimeSettings {
                compact_json: compact_json_requested(&argv),
                omit_rewritten: surface.as_deref() == Some("refactor")
                    && flags.iter().any(|flag| flag == "omit-rewritten"),
                changed_only: matches!(surface.as_deref(), Some("refactor" | "inspect"))
                    && flags.iter().any(|flag| flag == "changed-only"),
                dry_run: is_dry_run(&argv),
                ..Default::default()
            };
            paredit_core_cli::runtime::install(runtime);
            report_warning(
                &format!(
                    "{}: {:#}",
                    messages::say(messages::Message::ConfigIgnored),
                    error
                ),
                &argv,
            );
            return (
                parse_validated(&argv).unwrap_or_else(|error| error.exit()),
                argv,
            );
        }
    };

    let mut runtime = config::runtime::resolve(&loaded.settings);
    let raw: Vec<String> = std::env::args().collect();
    runtime.compact_json |= compact_json_requested(&raw);
    let surface = Cli::command()
        .ignore_errors(true)
        .try_get_matches_from(&raw)
        .ok()
        .and_then(|matches| matches.subcommand_name().map(str::to_owned));
    let is_refactor = surface.as_deref() == Some("refactor");
    let flags = argv::long_flags_present(&raw);
    runtime.omit_rewritten = is_refactor && flags.iter().any(|flag| flag == "omit-rewritten");
    runtime.changed_only = matches!(surface.as_deref(), Some("refactor" | "inspect"))
        && flags.iter().any(|flag| flag == "changed-only");
    runtime.dry_run = is_dry_run(&raw);
    runtime.progress = raw.iter().any(|token| token == "--progress");
    runtime.paginate = raw.iter().any(|token| token == "--paginate");
    if let Some(mode) = argv::long_flag_value(&raw, "color")
        .as_deref()
        .and_then(paredit_core_cli::color::ColorMode::from_label)
    {
        runtime.color = mode;
    }
    runtime.new_file_mode = match argv::long_flag_value(&raw, "new-file-mode") {
        Some(value) => match parse_new_file_mode(&value) {
            Ok(mode) => Some(mode),
            Err(reason) => {
                eprintln!("Error: --new-file-mode {value}: {reason}");
                std::process::exit(2);
            }
        },
        None => None,
    };
    runtime.refuse_symlinked_ancestors = raw
        .iter()
        .any(|token| token == "--refuse-symlinked-ancestors");
    runtime.source_encoding = match argv::long_flag_value(&raw, "encoding") {
        Some(value) => match paredit_core_cli::runtime::parse_source_encoding(&value) {
            Ok(encoding) => Some(encoding),
            Err(label) => {
                eprintln!("Error: --encoding {label}: unrecognized encoding label");
                std::process::exit(2);
            }
        },
        None => None,
    };
    paredit_core_cli::runtime::install(runtime);

    // A configuration with errors contributes nothing. Injecting from a file
    // that `config check` would reject turns a fixable diagnostic into a
    // baffling error about flags the caller never typed.
    if loaded.has_errors() {
        report_warning(messages::say(messages::Message::ConfigHasErrors), &argv);
        return (
            parse_validated(&argv).unwrap_or_else(|error| error.exit()),
            argv,
        );
    }

    let command = Cli::command();
    let augmented = config_bridge::augment(&argv, &loaded.settings, &command);
    if augmented.argv == argv {
        return (
            parse_validated_command(&argv, command).unwrap_or_else(|error| error.exit()),
            argv,
        );
    }

    match parse_validated_command(&augmented.argv, command) {
        Ok(cli) => (cli, augmented.argv),
        // The rewrite must never be the reason a command fails. Re-parsing the
        // original both drops the injection and reports against what the
        // caller actually typed. Naming the dropped keys matters: the command
        // is about to run with settings the caller believes are in force.
        Err(error) if error.use_stderr() => {
            let dropped = augmented
                .injected
                .iter()
                .map(|injection| injection.key)
                .collect::<Vec<_>>()
                .join(", ");
            report_warning(
                &format!(
                    "{}: {dropped}",
                    messages::say(messages::Message::ConfigKeysNotApplied)
                ),
                &argv,
            );
            (
                parse_validated(&argv).unwrap_or_else(|error| error.exit()),
                argv,
            )
        }
        Err(error) => error.exit(),
    }
}

/// Resolves and publishes this run's bounds.
///
/// Flags win over the environment, and the environment exists because a CI
/// container's budget is not something the person typing the command controls.
/// Both are ratchets: either may lower a ceiling, neither may raise one.
fn install_budget(args: &BudgetArgs) -> Result<(), paredit_core_safety::limits::LimitError> {
    use paredit_core_safety::deadline::{self, Deadline};
    use paredit_core_safety::limits::{self, ResourceLimitOverrides, ResourceLimits};

    let from_environment = limits::overrides_from_environment()?;
    let from_flags = ResourceLimitOverrides::from_text(
        args.max_input_bytes.as_deref(),
        args.max_file_bytes.as_deref(),
        args.max_total_bytes.as_deref(),
        args.max_files,
    )?;

    let resolved = ResourceLimits::default()
        .with_overrides(&from_environment)?
        .with_overrides(&from_flags)?;

    // `install` only fails when something already installed a value, which
    // cannot happen before dispatch in a `main` that calls this once. Ignoring
    // the result keeps a second entry point (a test harness, a future embedded
    // caller) from aborting the run over a benign race.
    let _ = limits::install(resolved);
    let _ = limits::install_jobs(args.jobs);
    let _ = deadline::install(Deadline::from_millis(args.timeout_ms));
    Ok(())
}

// Facade re-exports for extracted feature packages (section 4.1).
use paredit_feature_binding::convert_flet_to_labels::cli as convert_flet_to_labels;
use paredit_feature_binding::convert_labels_to_flet::cli as convert_labels_to_flet;
use paredit_feature_binding::convert_let_star_to_let::cli as convert_let_star_to_let;
use paredit_feature_binding::convert_let_to_let_star::cli as convert_let_to_let_star;
use paredit_feature_binding::convert_sequential_binding::cli as convert_sequential_binding;
use paredit_feature_binding::eliminate_empty_binding_form::cli as eliminate_empty_binding_form;
use paredit_feature_binding::flatten_progn::cli as flatten_progn;
use paredit_feature_binding::introduce_let::cli as introduce_let;
use paredit_feature_binding::let_report::cli as let_report;
use paredit_feature_binding::merge_nested_flet::cli as merge_nested_flet;
use paredit_feature_binding::merge_nested_let::cli as merge_nested_let;
use paredit_feature_binding::merge_nested_let_star::cli as merge_nested_let_star;
use paredit_feature_binding::split_let::cli as split_let;
use paredit_feature_binding::split_let_star::cli as split_let_star;
use paredit_feature_conditional_conversion::convert_cond_to_if::cli as convert_cond_to_if;
use paredit_feature_conditional_conversion::convert_if_to_cond::cli as convert_if_to_cond;
use paredit_feature_conditional_conversion::convert_if_to_unless::cli as convert_if_to_unless;
use paredit_feature_conditional_conversion::convert_if_to_when::cli as convert_if_to_when;
use paredit_feature_conditional_conversion::convert_unless_to_if::cli as convert_unless_to_if;
use paredit_feature_conditional_conversion::convert_when_to_if::cli as convert_when_to_if;
use paredit_feature_function_parameter::function_parameter::cli as function_parameter;
use paredit_feature_inline::inline_literal_constant::cli as inline_literal_constant;
use paredit_feature_lint_build_system::asdf_perform_without_call_next_method::cli as asdf_perform_without_call_next_method_report;
use paredit_feature_lint_build_system::asdf_self_referential_depends_on::cli as asdf_self_referential_depends_on_report;
use paredit_feature_lint_build_system::asdf_system_missing_version::cli as asdf_system_missing_version_report;
use paredit_feature_lint_build_system::defpackage_without_in_package::cli as defpackage_without_in_package_report;
use paredit_feature_lint_call_shape::deeply_nested_anonymous_lambda::cli as deeply_nested_anonymous_lambda_report;
use paredit_feature_lint_call_shape::nested_function_parameter_shadows_enclosing_parameter::cli as nested_function_parameter_shadows_enclosing_parameter_report;
use paredit_feature_lint_call_shape::overly_long_parameter_list::cli as overly_long_parameter_list_report;
use paredit_feature_lint_call_shape::positional_argument_count_exceeds_readability::cli as positional_argument_count_exceeds_readability_report;
use paredit_feature_lint_call_shape::stringly_typed_dispatch::cli as stringly_typed_dispatch_report;
use paredit_feature_lint_clojure_depth::contains_on_non_associative::cli as contains_on_non_associative_report;
use paredit_feature_lint_clojure_depth::go_block_blocking_channel_op::cli as go_block_blocking_channel_op_report;
use paredit_feature_lint_clojure_depth::parking_op_outside_go_machinery::cli as parking_op_outside_go_machinery_report;
use paredit_feature_lint_clojure_depth::reference_type_operator_mismatch::cli as reference_type_operator_mismatch_report;
use paredit_feature_lint_clojure_idiom::apply_with_literal_collection::cli as apply_with_literal_collection_report;
use paredit_feature_lint_clojure_idiom::def_inside_function_body::cli as def_inside_function_body_report;
use paredit_feature_lint_clojure_idiom::single_key_nested_path::cli as single_key_nested_path_report;
use paredit_feature_lint_clojure_idiom::with_open_returns_lazy_seq::cli as with_open_returns_lazy_seq_report;
use paredit_feature_lint_compile_time::defconstant_non_eql_value::cli as defconstant_non_eql_value_report;
use paredit_feature_lint_compile_time::eval_when_body_never_runs::cli as eval_when_body_never_runs_report;
use paredit_feature_lint_compile_time::eval_when_execute_only::cli as eval_when_execute_only_report;
use paredit_feature_lint_concurrency::atom_swap_with_side_effect::cli as atom_swap_with_side_effect_report;
use paredit_feature_lint_concurrency::dynamic_var_bound_across_thread_boundary::cli as dynamic_var_bound_across_thread_boundary_report;
use paredit_feature_lint_concurrency::future_promise_never_realized::cli as future_promise_never_realized_report;
use paredit_feature_lint_concurrency::lock_acquired_not_released::cli as lock_acquired_not_released_report;
use paredit_feature_lint_concurrency::recursive_lock_reentry_risk::cli as recursive_lock_reentry_risk_report;
use paredit_feature_lint_concurrency::thread_spawned_without_error_handler::cli as thread_spawned_without_error_handler_report;
use paredit_feature_lint_concurrency::unsynchronized_shared_mutation::cli as unsynchronized_shared_mutation_report;
use paredit_feature_lint_condition_system::cerror_missing_continue_format::cli as cerror_missing_continue_format_report;
use paredit_feature_lint_condition_system::define_condition_empty_superclass_list::cli as define_condition_empty_superclass_list_report;
use paredit_feature_lint_condition_system::define_condition_missing_report_for_error_type::cli as define_condition_missing_report_for_error_type_report;
use paredit_feature_lint_condition_system::handler_bind_handler_returns_bare_value::cli as handler_bind_handler_returns_bare_value_report;
use paredit_feature_lint_condition_system::ignore_errors_wraps_non_error_signal::cli as ignore_errors_wraps_non_error_signal_report;
use paredit_feature_lint_condition_system::restart_case_clause_without_report::cli as restart_case_clause_without_report_report;
use paredit_feature_lint_condition_system::signal_on_error_condition_returns_silently::cli as signal_on_error_condition_returns_silently_report;
use paredit_feature_lint_conditional::case_key_eql_pitfall::cli as case_key_eql_pitfall_report;
use paredit_feature_lint_conditional::case_nil_key::cli as case_nil_key_report;
use paredit_feature_lint_conditional::cond_t_clause::cli as cond_t_clause_report;
use paredit_feature_lint_conditional::cond_to_case_candidate::cli as cond_to_case_candidate_report;
use paredit_feature_lint_conditional::constant_if_test::cli as constant_if_test_report;
use paredit_feature_lint_conditional::constant_when_test::cli as constant_when_test_report;
use paredit_feature_lint_conditional::de_morgan::cli as de_morgan_report;
use paredit_feature_lint_conditional::dead_boolean_operand::cli as dead_boolean_operand_report;
use paredit_feature_lint_conditional::duplicate_boolean_operands::cli as duplicate_boolean_operand_report;
use paredit_feature_lint_conditional::duplicate_case_keys::cli as duplicate_case_key_report;
use paredit_feature_lint_conditional::duplicate_cond_tests::cli as duplicate_cond_test_report;
use paredit_feature_lint_conditional::empty_body::cli as empty_body_report;
use paredit_feature_lint_conditional::exhaustive_case_otherwise::cli as exhaustive_case_otherwise_report;
use paredit_feature_lint_conditional::identical_if_branches::cli as identical_if_branch_report;
use paredit_feature_lint_conditional::if_arity::cli as if_arity_report;
use paredit_feature_lint_conditional::if_not::cli as if_not_report;
use paredit_feature_lint_conditional::if_to_or::cli as if_to_or_report;
use paredit_feature_lint_conditional::if_to_unless::cli as if_to_unless_report;
use paredit_feature_lint_conditional::malformed_case_clause::cli as malformed_case_clause_report;
use paredit_feature_lint_conditional::malformed_cond_clause::cli as malformed_cond_clause_report;
use paredit_feature_lint_conditional::negated_comparison::cli as negated_comparison_report;
use paredit_feature_lint_conditional::negated_if::cli as negated_if_report;
use paredit_feature_lint_conditional::negated_when_unless::cli as negated_when_unless_report;
use paredit_feature_lint_conditional::nested_boolean::cli as nested_boolean_report;
use paredit_feature_lint_conditional::nested_cond_flattenable::cli as nested_cond_flattenable_report;
use paredit_feature_lint_conditional::nested_unless::cli as nested_unless_report;
use paredit_feature_lint_conditional::nested_when::cli as nested_when_report;
use paredit_feature_lint_conditional::one_armed_if::cli as one_armed_if_report;
use paredit_feature_lint_conditional::quoted_case_key::cli as quoted_case_key_report;
use paredit_feature_lint_conditional::redundant_boolean_identity::cli as redundant_boolean_identity_report;
use paredit_feature_lint_conditional::redundant_if_nil::cli as redundant_if_nil_report;
use paredit_feature_lint_conditional::single_clause_cond::cli as single_clause_cond_report;
use paredit_feature_lint_conditional::single_operand_boolean::cli as single_operand_boolean_report;
use paredit_feature_lint_conditional::typecase_nil_key::cli as typecase_nil_key_report;
use paredit_feature_lint_conditional::unreachable_case_clause::cli as unreachable_case_clause_report;
use paredit_feature_lint_conditional::unreachable_cond_clause::cli as unreachable_cond_clause_report;
use paredit_feature_lint_conditional::when_unless_implicit_nil_misused::cli as when_unless_implicit_nil_misused_report;
use paredit_feature_lint_control_flow::binds_constant::cli as binds_constant_report;
use paredit_feature_lint_control_flow::block_name_shadows_outer_block::cli as block_name_shadows_outer_block_report;
use paredit_feature_lint_control_flow::dotimes_dolist_index_var_mutated::cli as dotimes_dolist_index_var_mutated_report;
use paredit_feature_lint_control_flow::eval_when_situation::cli as eval_when_situation_report;
use paredit_feature_lint_control_flow::explicit_nil_return::cli as explicit_nil_return_report;
use paredit_feature_lint_control_flow::go_to_undefined_tag::cli as go_to_undefined_tag_report;
use paredit_feature_lint_control_flow::handler_case_no_clauses::cli as handler_case_no_clauses_report;
use paredit_feature_lint_control_flow::malformed_iteration_spec::cli as malformed_iteration_spec_report;
use paredit_feature_lint_control_flow::multiple_value_bind_all_ignored::cli as multiple_value_bind_all_ignored_report;
use paredit_feature_lint_control_flow::nested_progn::cli as nested_progn_report;
use paredit_feature_lint_control_flow::prog2_to_progn::cli as prog2_to_progn_report;
use paredit_feature_lint_control_flow::redundant_body_progn::cli as redundant_body_progn_report;
use paredit_feature_lint_control_flow::redundant_prog1::cli as redundant_prog1_report;
use paredit_feature_lint_control_flow::redundant_progn::cli as redundant_progn_report;
use paredit_feature_lint_control_flow::return_from_unmatched_block::cli as return_from_unmatched_block_report;
use paredit_feature_lint_control_flow::return_outside_implicit_nil_block::cli as return_outside_implicit_nil_block_report;
use paredit_feature_lint_control_flow::self_recursive_tail_call::cli as self_recursive_tail_call_report;
use paredit_feature_lint_control_flow::tagbody_unreachable_tag::cli as tagbody_unreachable_tag_report;
use paredit_feature_lint_control_flow::unwind_protect_no_cleanup::cli as unwind_protect_no_cleanup_report;
use paredit_feature_lint_form_shape::butlast_default_count::cli as butlast_default_count_report;
use paredit_feature_lint_form_shape::coerce_to_t::cli as coerce_to_t_report;
use paredit_feature_lint_form_shape::defpackage_quoted::cli as defpackage_quoted_report;
use paredit_feature_lint_form_shape::destructuring_bind_unused_whole::cli as destructuring_bind_unused_whole_report;
use paredit_feature_lint_form_shape::duplicate_keyword::cli as duplicate_keyword_report;
use paredit_feature_lint_form_shape::duplicate_lambda_list_keyword::cli as duplicate_lambda_list_keyword_report;
use paredit_feature_lint_form_shape::duplicate_let_bindings::cli as duplicate_let_binding_report;
use paredit_feature_lint_form_shape::duplicate_parameters::cli as duplicate_parameter_report;
use paredit_feature_lint_form_shape::duplicate_setf_places::cli as duplicate_setf_place_report;
use paredit_feature_lint_form_shape::empty_let::cli as empty_let_report;
use paredit_feature_lint_form_shape::flet_single_use_inlinable::cli as flet_single_use_inlinable_report;
use paredit_feature_lint_form_shape::ftype_values_arity_mismatch::cli as ftype_values_arity_mismatch_report;
use paredit_feature_lint_form_shape::funcall_lambda::cli as funcall_lambda_report;
use paredit_feature_lint_form_shape::getf_default_nil::cli as getf_default_nil_report;
use paredit_feature_lint_form_shape::gethash_default::cli as gethash_default_report;
use paredit_feature_lint_form_shape::giant_conditional_form::cli as giant_conditional_form_report;
use paredit_feature_lint_form_shape::lambda_list_keyword_order::cli as lambda_list_keyword_order_report;
use paredit_feature_lint_form_shape::loop_collect_into_immediately_returned::cli as loop_collect_into_immediately_returned_report;
use paredit_feature_lint_form_shape::make_array_default_keyword::cli as make_array_default_keyword_report;
use paredit_feature_lint_form_shape::make_hash_table_test::cli as make_hash_table_test_report;
use paredit_feature_lint_form_shape::make_list_default_element::cli as make_list_default_element_report;
use paredit_feature_lint_form_shape::malformed_let_binding::cli as malformed_let_binding_report;
use paredit_feature_lint_form_shape::manual_incf::cli as manual_incf_report;
use paredit_feature_lint_form_shape::manual_push::cli as manual_push_report;
use paredit_feature_lint_form_shape::manual_pushnew::cli as manual_pushnew_report;
use paredit_feature_lint_form_shape::multiple_value_list_of_values::cli as multiple_value_list_of_values_report;
use paredit_feature_lint_form_shape::multiple_value_setq_arity_mismatch::cli as multiple_value_setq_arity_mismatch_report;
use paredit_feature_lint_form_shape::nested_char_case::cli as nested_char_case_report;
use paredit_feature_lint_form_shape::nested_cxr::cli as nested_cxr_report;
use paredit_feature_lint_form_shape::package_level_shadowing::cli as package_level_shadowing_report;
use paredit_feature_lint_form_shape::parse_integer_default_radix::cli as parse_integer_default_radix_report;
use paredit_feature_lint_form_shape::quoted_form_contains_stray_unquote::cli as quoted_form_contains_stray_unquote_report;
use paredit_feature_lint_form_shape::redundant_apply::cli as redundant_apply_report;
use paredit_feature_lint_form_shape::redundant_funcall::cli as redundant_funcall_report;
use paredit_feature_lint_form_shape::redundant_identity::cli as redundant_identity_report;
use paredit_feature_lint_form_shape::redundant_let_star::cli as redundant_let_star_report;
use paredit_feature_lint_form_shape::redundant_quote::cli as redundant_quote_report;
use paredit_feature_lint_form_shape::redundant_the::cli as redundant_the_report;
use paredit_feature_lint_form_shape::self_assignment::cli as self_assignment_report;
use paredit_feature_lint_form_shape::setf_arity::cli as setf_arity_report;
use paredit_feature_lint_form_shape::setq_non_variable::cli as setq_non_variable_report;
use paredit_feature_lint_form_shape::sharp_quoted_lambda::cli as sharp_quoted_lambda_report;
use paredit_feature_lint_form_shape::single_value_bind::cli as single_value_bind_report;
use paredit_feature_lint_form_shape::the_arity::cli as the_arity_report;
use paredit_feature_lint_form_shape::typep_predicate::cli as typep_predicate_report;
use paredit_feature_lint_form_shape::values_list_of_list::cli as values_list_of_list_report;
use paredit_feature_lint_form_shape::with_accessors_empty_binding_list::cli as with_accessors_empty_binding_list_report;
use paredit_feature_lint_form_shape::with_open_file_redundant_direction_default::cli as with_open_file_redundant_direction_default_report;
use paredit_feature_lint_introspection::intern_dynamic_package_target::cli as intern_dynamic_package_target_report;
use paredit_feature_lint_introspection::introspection_probe_unchecked::cli as introspection_probe_unchecked_report;
use paredit_feature_lint_introspection::symbol_function_fset_dynamic_name::cli as symbol_function_fset_dynamic_name_report;
use paredit_feature_lint_iteration_flow::dolist_result_form_references_loop_variable::cli as dolist_result_form_references_loop_variable_report;
use paredit_feature_lint_iteration_flow::dotimes_bound_mutation_has_no_effect::cli as dotimes_bound_mutation_has_no_effect_report;
use paredit_feature_lint_iteration_flow::loop_clause_order_violation::cli as loop_clause_order_violation_report;
use paredit_feature_lint_iteration_flow::loop_for_across_statically_known_list::cli as loop_for_across_statically_known_list_report;
use paredit_feature_lint_iteration_flow::loop_into_accumulator_kind_conflict::cli as loop_into_accumulator_kind_conflict_report;
use paredit_feature_lint_iteration_flow::loop_unreachable_finally_clause::cli as loop_unreachable_finally_clause_report;
use paredit_feature_lint_numeric::division_result_precision_loss::cli as division_result_precision_loss_report;
use paredit_feature_lint_numeric::epsilon_less_float_loop_bound::cli as epsilon_less_float_loop_bound_report;
use paredit_feature_lint_numeric::eq_char_comparison::cli as eq_char_comparison_report;
use paredit_feature_lint_numeric::eq_number_comparison::cli as eq_number_comparison_report;
use paredit_feature_lint_numeric::eql_list_comparison::cli as eql_list_comparison_report;
use paredit_feature_lint_numeric::eql_string_comparison::cli as eql_string_comparison_report;
use paredit_feature_lint_numeric::equality_arity::cli as equality_arity_report;
use paredit_feature_lint_numeric::explicit_step_delta::cli as explicit_step_delta_report;
use paredit_feature_lint_numeric::identity_arithmetic::cli as identity_arithmetic_report;
use paredit_feature_lint_numeric::literal_place::cli as literal_place_report;
use paredit_feature_lint_numeric::mixed_float_precision_arithmetic::cli as mixed_float_precision_arithmetic_report;
use paredit_feature_lint_numeric::modify_macro_arity::cli as modify_macro_arity_report;
use paredit_feature_lint_numeric::negated_step_delta::cli as negated_step_delta_report;
use paredit_feature_lint_numeric::nil_comparison::cli as nil_comparison_report;
use paredit_feature_lint_numeric::one_step_arithmetic::cli as one_step_arithmetic_report;
use paredit_feature_lint_numeric::redundant_divisor::cli as redundant_divisor_report;
use paredit_feature_lint_numeric::redundant_precision_coercion::cli as redundant_precision_coercion_report;
use paredit_feature_lint_numeric::self_comparison::cli as self_comparison_report;
use paredit_feature_lint_numeric::sign_comparison::cli as sign_comparison_report;
use paredit_feature_lint_numeric::single_arg_comparison::cli as single_arg_comparison_report;
use paredit_feature_lint_numeric::single_operand_arithmetic::cli as single_operand_arithmetic_report;
use paredit_feature_lint_numeric::step_zero::cli as step_zero_report;
use paredit_feature_lint_numeric::t_comparison::cli as t_comparison_report;
use paredit_feature_lint_numeric::verbose_negation::cli as verbose_negation_report;
use paredit_feature_lint_numeric::zero_divisor::cli as zero_divisor_report;
use paredit_feature_lint_object_system::around_method_missing_call_next_method::cli as around_method_missing_call_next_method_report;
use paredit_feature_lint_object_system::defclass_required_slot_no_initform_or_initarg::cli as defclass_required_slot_no_initform_or_initarg_report;
use paredit_feature_lint_object_system::defclass_slot_shadowing::cli as defclass_slot_shadowing_report;
use paredit_feature_lint_object_system::duplicate_defmethod_signature::cli as duplicate_defmethod_signature_report;
use paredit_feature_lint_object_system::generic_function_no_methods::cli as generic_function_no_methods_report;
use paredit_feature_lint_object_system::method_qualifier_typo::cli as method_qualifier_typo_report;
use paredit_feature_lint_object_system::print_object_without_print_unreadable_object::cli as print_object_without_print_unreadable_object_report;
use paredit_feature_lint_object_system::slot_value_bypasses_accessor::cli as slot_value_bypasses_accessor_report;
use paredit_feature_lint_package_hygiene::package_circular_in_package_chain::cli as package_circular_in_package_chain_report;
use paredit_feature_lint_repl_debug::commented_repl_transcript::cli as commented_repl_transcript_report;
use paredit_feature_lint_repl_debug::leftover_break_call::cli as leftover_break_call_report;
use paredit_feature_lint_repl_debug::leftover_format_debug_marker::cli as leftover_format_debug_marker_report;
use paredit_feature_lint_repl_debug::leftover_inspect_call::cli as leftover_inspect_call_report;
use paredit_feature_lint_repl_debug::leftover_print_debug::cli as leftover_print_debug_report;
use paredit_feature_lint_repl_debug::leftover_step_call::cli as leftover_step_call_report;
use paredit_feature_lint_repl_debug::leftover_time_benchmark_call::cli as leftover_time_benchmark_call_report;
use paredit_feature_lint_repl_debug::leftover_trace_call::cli as leftover_trace_call_report;
use paredit_feature_lint_scheme_idiom::begin_single_form::cli as scheme_begin_single_form_report;
use paredit_feature_lint_scheme_idiom::let_star_independent_bindings::cli as scheme_let_star_independent_bindings_report;
use paredit_feature_lint_scheme_idiom::memq_assq_literal_key::cli as scheme_memq_assq_literal_key_report;
use paredit_feature_lint_scheme_idiom::named_let_never_recurs::cli as scheme_named_let_never_recurs_report;
use paredit_feature_lint_sequence::accessor_arity::cli as accessor_arity_report;
use paredit_feature_lint_sequence::append_list_to_cons::cli as append_list_to_cons_report;
use paredit_feature_lint_sequence::append_nil::cli as append_nil_report;
use paredit_feature_lint_sequence::car_nthcdr::cli as car_nthcdr_report;
use paredit_feature_lint_sequence::car_reverse::cli as car_reverse_report;
use paredit_feature_lint_sequence::cons_to_list::cli as cons_to_list_report;
use paredit_feature_lint_sequence::destructive_literal::cli as destructive_literal_report;
use paredit_feature_lint_sequence::double_reverse::cli as double_reverse_report;
use paredit_feature_lint_sequence::eql_search_literal::cli as eql_search_literal_report;
use paredit_feature_lint_sequence::hash_table_iteration_order_assumed::cli as hash_table_iteration_order_assumed_report;
use paredit_feature_lint_sequence::last_default_count::cli as last_default_count_report;
use paredit_feature_lint_sequence::list_star_nil::cli as list_star_nil_report;
use paredit_feature_lint_sequence::list_star_to_cons::cli as list_star_to_cons_report;
use paredit_feature_lint_sequence::nested_get_chain::cli as nested_get_chain_report;
use paredit_feature_lint_sequence::nth_constant_index::cli as nth_constant_index_report;
use paredit_feature_lint_sequence::nthcdr_small_index::cli as nthcdr_small_index_report;
use paredit_feature_lint_sequence::nthcdr_zero::cli as nthcdr_zero_report;
use paredit_feature_lint_sequence::redundant_count_nil::cli as redundant_count_nil_report;
use paredit_feature_lint_sequence::redundant_end_nil::cli as redundant_end_nil_report;
use paredit_feature_lint_sequence::redundant_eql_test::cli as redundant_eql_test_report;
use paredit_feature_lint_sequence::redundant_from_end_nil::cli as redundant_from_end_nil_report;
use paredit_feature_lint_sequence::redundant_identity_key::cli as redundant_identity_key_report;
use paredit_feature_lint_sequence::redundant_into_empty_collection::cli as redundant_into_empty_collection_report;
use paredit_feature_lint_sequence::redundant_start_zero::cli as redundant_start_zero_report;
use paredit_feature_lint_sequence::set_membership_via_linear_scan::cli as set_membership_via_linear_scan_report;
use paredit_feature_lint_sequence::single_operand_list_op::cli as single_operand_list_op_report;
use paredit_feature_lint_sequence::subseq_zero::cli as subseq_zero_report;
use paredit_feature_lint_string_char::char_case_fold::cli as char_case_fold_report;
use paredit_feature_lint_string_char::char_op_string::cli as char_op_string_report;
use paredit_feature_lint_string_char::code_char_char_code::cli as code_char_char_code_report;
use paredit_feature_lint_string_char::format_missing_destination::cli as format_missing_destination_report;
use paredit_feature_lint_string_char::format_nested_directive_unbalanced::cli as format_nested_directive_unbalanced_report;
use paredit_feature_lint_string_char::format_newline::cli as format_newline_report;
use paredit_feature_lint_string_char::format_percent_ampersand_adjacent_redundancy::cli as format_percent_ampersand_adjacent_redundancy_report;
use paredit_feature_lint_string_char::format_to_string::cli as format_to_string_report;
use paredit_feature_lint_string_char::format_unknown_directive::cli as format_unknown_directive_report;
use paredit_feature_lint_string_char::nested_string_case::cli as nested_string_case_report;
use paredit_feature_lint_string_char::string_case_fold::cli as string_case_fold_report;
use paredit_feature_lint_testing::disabled_test_left_in::cli as disabled_test_left_in_report;
use paredit_feature_lint_testing::duplicate_test_name::cli as duplicate_test_name_report;
use paredit_feature_lint_testing::empty_test_body::cli as empty_test_body_report;
use paredit_feature_lint_testing::sleep_in_test::cli as sleep_in_test_report;
use paredit_feature_lint_testing::test_asserts_constant::cli as test_asserts_constant_report;
use paredit_feature_lint_testing::test_without_assertion::cli as test_without_assertion_report;
use paredit_feature_package::package::cli as package;
use paredit_feature_package::package_boundary_report::cli as package_boundary_report;
use paredit_feature_package::package_conflict_report::cli as package_conflict_report;
use paredit_feature_package::system_conflict_report::cli as system_conflict_report;
use paredit_feature_package::unused_export_report::cli as unused_export_report;
use paredit_feature_package::unused_nickname_report::cli as unused_nickname_report;
use paredit_feature_package::unused_package_report::cli as unused_package_report;
use paredit_feature_package::use_widening_report::cli as use_widening_report;
use paredit_feature_project_analysis::call_cycle_report::cli as call_cycle_report;
use paredit_feature_project_analysis::call_graph_report::cli as call_graph_report;
use paredit_feature_project_analysis::call_report::cli as call_report;
use paredit_feature_project_analysis::class_cycle_report::cli as class_cycle_report;
use paredit_feature_project_analysis::complexity_report::cli as complexity_report;
use paredit_feature_project_analysis::context_report::cli as context_report;
use paredit_feature_project_analysis::form_report::cli as form_report;
use paredit_feature_project_analysis::impact_report::cli as impact_report;
use paredit_feature_project_analysis::naming_report::cli as naming_report;
use paredit_feature_project_analysis::package_cycle_report::cli as package_cycle_report;
use paredit_feature_project_analysis::reachability_report::cli as reachability_report;
use paredit_feature_project_analysis::redefinition_report::cli as redefinition_report;
use paredit_feature_project_analysis::signature_report::cli as signature_report;
use paredit_feature_project_analysis::source_report::cli as source_report;
use paredit_feature_project_analysis::struct_cycle_report::cli as struct_cycle_report;
use paredit_feature_project_analysis::system_cycle_report::cli as system_cycle_report;
use paredit_feature_project_analysis::undefined_package_report::cli as undefined_package_report;
use paredit_feature_project_analysis::unused_local_callable_report::cli as unused_local_callable_report;
use paredit_feature_project_analysis::workspace_report::cli as workspace_report;
use paredit_feature_refactor_workflow::refactor::cli as refactor;
use paredit_feature_refactor_workflow::refactor_checkpoint::cli as refactor_checkpoint;
use paredit_feature_refactor_workflow::refactor_step::cli as refactor_step;
use paredit_feature_remove_unused::definition_movement::cli as definition_movement;
use paredit_feature_remove_unused::definition_removal::cli as definition_removal;
use paredit_feature_remove_unused::definition_report::cli as definition_report;
use paredit_feature_remove_unused::remove_unused_binding::cli as remove_unused_binding;
use paredit_feature_remove_unused::remove_unused_control::cli as remove_unused_control;
use paredit_feature_rename::rename::cli as rename;
use paredit_feature_rename::rename_control::cli as rename_control;

#[cfg(test)]
mod tests {
    use super::{parse_new_file_mode, terminal_safe_error_chain};

    #[test]
    fn cli_error_diagnostic_escapes_untrusted_controls() {
        // Each link in a two-level typed chain must be escaped independently.
        let error = paredit_core_cli::CliError::Io {
            context: "open failed".to_owned(),
            source: std::io::Error::other("bad\npath\t\u{1b}[31m\u{202e}"),
        };

        assert_eq!(
            format!("Error: {}", terminal_safe_error_chain(&error)),
            "Error: open failed: bad\\u{a}path\\u{9}\\u{1b}[31m\\u{202e}"
        );
    }

    #[test]
    fn new_file_mode_accepts_chmod_style_octal() {
        assert_eq!(parse_new_file_mode("600"), Ok(0o600));
        assert_eq!(parse_new_file_mode("644"), Ok(0o644));
        assert_eq!(parse_new_file_mode("0o640"), Ok(0o640));
        assert_eq!(parse_new_file_mode("000"), Ok(0));
    }

    #[test]
    fn new_file_mode_rejects_non_octal_and_out_of_range_values() {
        assert!(parse_new_file_mode("999").is_err());
        assert!(parse_new_file_mode("not-a-number").is_err());
        // 1000 (octal) sets a bit above rwxrwxrwx (the sticky bit).
        assert!(parse_new_file_mode("1000").is_err());
    }
}
