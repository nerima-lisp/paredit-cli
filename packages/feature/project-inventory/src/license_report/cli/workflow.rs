use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::license_report::cli::args::LicenseReportArgs;
use crate::license_report::cli::render::print_review_report;
use crate::license_report::usecase::{build_license_report, evaluate_fail_on_review_policy};

pub fn license_report(args: LicenseReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_license_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_review_policy(args.fail_on_review, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_review_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect licenses policy failed: {message}"
        )));
    }

    Ok(())
}
