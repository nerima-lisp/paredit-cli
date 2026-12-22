use paredit_core_cli::CommandResult;

use crate::quoted_form_contains_stray_unquote::cli::args::QuotedFormContainsStrayUnquoteReportArgs;
use crate::quoted_form_contains_stray_unquote::cli::render::print_quoted_form_contains_stray_unquote_report;
use crate::quoted_form_contains_stray_unquote::usecase::{
    build_quoted_form_contains_stray_unquote_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn quoted_form_contains_stray_unquote_report(
    args: QuotedFormContainsStrayUnquoteReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_quoted_form_contains_stray_unquote_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_quoted_form_contains_stray_unquote_report(
        &reports,
        &policy,
        args.output,
        args.verbosity,
    )?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "quoted-form-contains-stray-unquote-report policy failed: {message}"
        )));
    }

    Ok(())
}
