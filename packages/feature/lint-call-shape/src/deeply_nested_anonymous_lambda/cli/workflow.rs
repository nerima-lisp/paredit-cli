use paredit_core_cli::CommandResult;
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

use crate::deeply_nested_anonymous_lambda::cli::args::DeeplyNestedAnonymousLambdaReportArgs;
use crate::deeply_nested_anonymous_lambda::cli::render::print_deeply_nested_anonymous_lambda_report;
use crate::deeply_nested_anonymous_lambda::usecase::{
    build_deeply_nested_anonymous_lambda_report, evaluate_fail_on_violation_policy,
};

pub fn deeply_nested_anonymous_lambda_report(
    args: DeeplyNestedAnonymousLambdaReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_deeply_nested_anonymous_lambda_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_deeply_nested_anonymous_lambda_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "deeply-nested-anonymous-lambda-report policy failed: {message}"
        )));
    }

    Ok(())
}
