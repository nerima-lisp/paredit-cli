use paredit_core_cli::CommandResult;

use crate::duplicate_parameters::cli::args::DuplicateParameterReportArgs;
use crate::duplicate_parameters::cli::render::print_duplicate_parameter_report;
use crate::duplicate_parameters::usecase::{
    build_duplicate_parameter_report, evaluate_fail_on_duplicate_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn duplicate_parameter_report(args: DuplicateParameterReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_duplicate_parameter_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_duplicate_policy(args.fail_on_duplicate, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_duplicate_parameter_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "duplicate-parameter-report policy failed: {message}"
        )));
    }

    Ok(())
}
