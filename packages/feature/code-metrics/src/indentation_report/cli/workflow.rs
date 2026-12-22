use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::indentation_report::cli::args::IndentationReportArgs;
use crate::indentation_report::cli::render::print_deviation_report;
use crate::indentation_report::usecase::{
    build_indentation_report, evaluate_fail_on_deviation_policy,
};

pub fn indentation_report(args: IndentationReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_indentation_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_deviation_policy(args.fail_on_deviation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_deviation_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect indentation policy failed: {message}"
        )));
    }

    Ok(())
}
