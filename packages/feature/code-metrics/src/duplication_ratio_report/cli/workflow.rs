use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::duplication_ratio_report::cli::args::DuplicationRatioReportArgs;
use crate::duplication_ratio_report::cli::render::print_duplication_report;
use crate::duplication_ratio_report::usecase::{
    build_duplication_ratio_report, evaluate_fail_on_duplication_policy,
};

pub fn duplication_ratio_report(args: DuplicationRatioReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_duplication_ratio_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_duplication_policy(args.fail_on_duplication, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_duplication_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect duplication-ratio policy failed: {message}"
        )));
    }

    Ok(())
}
