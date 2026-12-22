use paredit_core_cli::CommandResult;

use crate::car_reverse::cli::args::CarReverseReportArgs;
use crate::car_reverse::cli::render::print_car_reverse_report;
use crate::car_reverse::usecase::{collect_car_reverses, evaluate_fail_on_violation_policy};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn car_reverse_report(args: CarReverseReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        collect_car_reverses(file, dialect, tree).map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_car_reverse_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "car-reverse-report policy failed: {message}"
        )));
    }

    Ok(())
}
