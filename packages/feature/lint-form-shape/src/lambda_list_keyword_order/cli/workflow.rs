use paredit_core_cli::CommandResult;

use crate::lambda_list_keyword_order::cli::args::LambdaListKeywordOrderReportArgs;
use crate::lambda_list_keyword_order::cli::render::print_lambda_list_keyword_order_report;
use crate::lambda_list_keyword_order::usecase::{
    build_lambda_list_keyword_order_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn lambda_list_keyword_order_report(args: LambdaListKeywordOrderReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_lambda_list_keyword_order_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_lambda_list_keyword_order_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "lambda-list-keyword-order-report policy failed: {message}"
        )));
    }

    Ok(())
}
