use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::generic_dispatch_report::cli::args::GenericDispatchReportArgs;
use crate::generic_dispatch_report::cli::render::print_defect_report;
use crate::generic_dispatch_report::usecase::{
    build_generic_dispatch_report, evaluate_fail_on_defect_policy,
};

pub fn generic_dispatch_report(args: GenericDispatchReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_generic_dispatch_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_defect_policy(args.fail_on_defect, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_defect_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect generic-dispatch policy failed: {message}"
        )));
    }

    Ok(())
}
