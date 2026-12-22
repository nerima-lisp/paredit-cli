use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::method_combination_report::cli::args::MethodCombinationReportArgs;
use crate::method_combination_report::cli::render::print_orphaned_report;
use crate::method_combination_report::usecase::{
    build_method_combination_report, evaluate_fail_on_orphaned_policy,
};

pub fn method_combination_report(args: MethodCombinationReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_method_combination_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_orphaned_policy(args.fail_on_orphaned, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_orphaned_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect method-combination policy failed: {message}"
        )));
    }

    Ok(())
}
