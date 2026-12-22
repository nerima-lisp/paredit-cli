use paredit_core_cli::CommandResult;

use crate::duplicate_lambda_list_keyword::cli::args::DuplicateLambdaListKeywordReportArgs;
use crate::duplicate_lambda_list_keyword::cli::render::print_duplicate_lambda_list_keyword_report;
use crate::duplicate_lambda_list_keyword::usecase::{
    build_duplicate_lambda_list_keyword_report, evaluate_fail_on_duplicate_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn duplicate_lambda_list_keyword_report(
    args: DuplicateLambdaListKeywordReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_duplicate_lambda_list_keyword_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_duplicate_policy(args.fail_on_duplicate, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_duplicate_lambda_list_keyword_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "duplicate-lambda-list-keyword-report policy failed: {message}"
        )));
    }

    Ok(())
}
