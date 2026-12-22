use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::external_system_report::cli::args::ExternalSystemReportArgs;
use crate::external_system_report::cli::render::print_external_report;
use crate::external_system_report::usecase::{
    build_external_system_report, evaluate_fail_on_external_policy,
};

pub fn external_system_report(args: ExternalSystemReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_external_system_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_external_policy(args.fail_on_external, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_external_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect external-systems policy failed: {message}"
        )));
    }

    Ok(())
}
