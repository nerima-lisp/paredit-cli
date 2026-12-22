use paredit_core_cli::CommandResult;

use crate::sharp_quoted_lambda::cli::args::SharpQuotedLambdaReportArgs;
use crate::sharp_quoted_lambda::cli::render::print_sharp_quoted_lambda_report;
use crate::sharp_quoted_lambda::usecase::{
    build_sharp_quoted_lambda_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn sharp_quoted_lambda_report(args: SharpQuotedLambdaReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_sharp_quoted_lambda_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_sharp_quoted_lambda_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "sharp-quoted-lambda-report policy failed: {message}"
        )));
    }

    Ok(())
}
