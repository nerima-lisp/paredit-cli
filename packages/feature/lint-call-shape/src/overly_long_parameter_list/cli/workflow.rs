use paredit_core_cli::CommandResult;
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

use crate::overly_long_parameter_list::cli::args::OverlyLongParameterListReportArgs;
use crate::overly_long_parameter_list::cli::render::print_overly_long_parameter_list_report;
use crate::overly_long_parameter_list::usecase::{
    build_overly_long_parameter_list_report, evaluate_fail_on_violation_policy,
};

pub fn overly_long_parameter_list_report(args: OverlyLongParameterListReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_overly_long_parameter_list_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_overly_long_parameter_list_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "overly-long-parameter-list-report policy failed: {message}"
        )));
    }

    Ok(())
}
