use paredit_core_cli::CommandResult;

use crate::set_membership_via_linear_scan::cli::args::SetMembershipViaLinearScanReportArgs;
use crate::set_membership_via_linear_scan::cli::render::print_set_membership_via_linear_scan_report;
use crate::set_membership_via_linear_scan::usecase::{
    collect_linear_scans, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn set_membership_via_linear_scan_report(
    args: SetMembershipViaLinearScanReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        collect_linear_scans(file, dialect, tree).map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_set_membership_via_linear_scan_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "set-membership-via-linear-scan-report policy failed: {message}"
        )));
    }

    Ok(())
}
