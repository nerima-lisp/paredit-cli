use paredit_core_cli::CommandResult;

use crate::apply_with_literal_collection::cli::args::ApplyWithLiteralCollectionReportArgs;
use crate::apply_with_literal_collection::cli::render::print_apply_with_literal_collection_report;
use crate::apply_with_literal_collection::usecase::{
    build_apply_with_literal_collection_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn apply_with_literal_collection_report(
    args: ApplyWithLiteralCollectionReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_apply_with_literal_collection_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_apply_with_literal_collection_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "apply-with-literal-collection-report policy failed: {message}"
        )));
    }

    Ok(())
}
