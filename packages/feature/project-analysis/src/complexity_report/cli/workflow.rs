use paredit_core_cli::shared::analyze_files_ordered_bounded;
use paredit_core_cli::{CliResult, CommandResult};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use super::args::ComplexityReportArgs;
use super::render::print_complexity_report;
use crate::complexity_report::domain::{
    ComplexityReportPolicyOptions, build_complexity_report, evaluate_complexity_report_policy,
};
use paredit_core_workspace::workspace::{WorkspaceDiscoveryOptions, discover_workspace_files};

pub fn complexity_report(args: ComplexityReportArgs) -> CommandResult {
    let files = expand_complexity_report_inputs(&args.files, args.dialect)?;
    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        Ok::<_, paredit_core_cli::CliError>(build_complexity_report(
            file.to_path_buf(),
            dialect,
            tree,
        )?)
    })
    .into_iter()
    .collect::<CliResult<Vec<_>>>()?;

    let policy = evaluate_complexity_report_policy(
        ComplexityReportPolicyOptions::new(args.fail_on_max_depth),
        &reports,
    );
    let policy_passed = policy.passed;
    let policy_message = policy.violations.join("; ");

    print_complexity_report(&reports, &policy, args.top, args.output)?;

    if !policy_passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "complexity-report policy failed: {policy_message}"
        )));
    }

    Ok(())
}

fn expand_complexity_report_inputs(
    files: &[PathBuf],
    dialect: Option<paredit_core_cli::args::DialectArg>,
) -> CliResult<Vec<PathBuf>> {
    let mut expanded = Vec::new();
    let mut seen = BTreeSet::new();

    for file in files {
        if file.is_dir() {
            let discovery = discover_workspace_files(&WorkspaceDiscoveryOptions {
                roots: vec![file.clone()],
                include_unknown: dialect.is_some(),
                include_hidden: false,
                include_generated: false,
                max_depth: None,
                exclude: Vec::new(),
                ..WorkspaceDiscoveryOptions::default()
            })?;

            for discovered in discovery.into_files() {
                push_unique(&mut expanded, &mut seen, discovered);
            }
        } else {
            push_unique(&mut expanded, &mut seen, file.clone());
        }
    }

    Ok(expanded)
}

fn push_unique(expanded: &mut Vec<PathBuf>, seen: &mut BTreeSet<PathBuf>, path: PathBuf) {
    let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    if seen.insert(canonical) {
        expanded.push(path);
    }
}
