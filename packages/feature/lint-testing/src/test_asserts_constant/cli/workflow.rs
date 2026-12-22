use paredit_core_cli::CommandResult;

use crate::test_asserts_constant::cli::args::TestAssertsConstantReportArgs;
use crate::test_asserts_constant::cli::render::print_test_asserts_constant_report;
use crate::test_asserts_constant::usecase::{
    build_test_asserts_constant_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn test_asserts_constant_report(args: TestAssertsConstantReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_test_asserts_constant_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_test_asserts_constant_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "test-asserts-constant-report policy failed: {message}"
        )));
    }

    Ok(())
}
