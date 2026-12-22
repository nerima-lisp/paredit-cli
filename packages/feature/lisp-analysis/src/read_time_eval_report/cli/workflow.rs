use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::read_time_eval_report::cli::args::ReadTimeEvalReportArgs;
use crate::read_time_eval_report::cli::render::print_read_eval_report;
use crate::read_time_eval_report::usecase::{
    build_read_time_eval_report, evaluate_fail_on_read_eval_policy,
};

pub fn read_time_eval_report(args: ReadTimeEvalReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_read_time_eval_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_read_eval_policy(args.fail_on_read_eval, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_read_eval_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect read-time-eval policy failed: {message}"
        )));
    }

    Ok(())
}
