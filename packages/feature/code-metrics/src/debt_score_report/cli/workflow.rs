use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::debt_score_report::cli::args::DebtScoreReportArgs;
use crate::debt_score_report::cli::render::print_debt_report;
use crate::debt_score_report::usecase::{build_debt_score_report, evaluate_fail_on_debt_policy};

pub fn debt_score_report(args: DebtScoreReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_debt_score_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_debt_policy(args.fail_on_debt, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_debt_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect debt-score policy failed: {message}"
        )));
    }

    Ok(())
}
