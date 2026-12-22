use paredit_core_cli::CommandResult;

use crate::when_unless_implicit_nil_misused::cli::args::WhenUnlessImplicitNilMisusedReportArgs;
use crate::when_unless_implicit_nil_misused::cli::render::print_when_unless_implicit_nil_misused_report;
use crate::when_unless_implicit_nil_misused::usecase::{
    build_when_unless_implicit_nil_misused_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn when_unless_implicit_nil_misused_report(
    args: WhenUnlessImplicitNilMisusedReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_when_unless_implicit_nil_misused_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_when_unless_implicit_nil_misused_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "when-unless-implicit-nil-misused-report policy failed: {message}"
        )));
    }

    Ok(())
}
