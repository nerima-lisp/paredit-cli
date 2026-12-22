use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::package_lock_report::cli::args::PackageLockReportArgs;
use crate::package_lock_report::cli::render::print_undefined_behavior_report;
use crate::package_lock_report::usecase::{
    build_package_lock_report, evaluate_fail_on_undefined_behavior_policy,
};

pub fn package_lock_report(args: PackageLockReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_package_lock_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy =
        evaluate_fail_on_undefined_behavior_policy(args.fail_on_undefined_behavior, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_undefined_behavior_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect package-locks policy failed: {message}"
        )));
    }

    Ok(())
}
