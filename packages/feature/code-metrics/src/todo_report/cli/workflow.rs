use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::todo_report::cli::args::TodoReportArgs;
use crate::todo_report::cli::render::print_marker_report;
use crate::todo_report::usecase::{build_todo_report, evaluate_fail_on_marker_policy};

pub fn todo_report(args: TodoReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_todo_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_marker_policy(args.fail_on_marker, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_marker_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect todo policy failed: {message}"
        )));
    }

    Ok(())
}
