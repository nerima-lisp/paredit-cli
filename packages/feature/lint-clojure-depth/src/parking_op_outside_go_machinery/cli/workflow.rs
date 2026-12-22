use paredit_core_cli::CommandResult;

use crate::parking_op_outside_go_machinery::cli::args::ParkingOpOutsideGoMachineryReportArgs;
use crate::parking_op_outside_go_machinery::cli::render::print_parking_op_outside_go_machinery_report;
use crate::parking_op_outside_go_machinery::usecase::{
    build_parking_op_outside_go_machinery_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn parking_op_outside_go_machinery_report(
    args: ParkingOpOutsideGoMachineryReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_parking_op_outside_go_machinery_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_parking_op_outside_go_machinery_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "parking-op-outside-go-machinery-report policy failed: {message}"
        )));
    }

    Ok(())
}
