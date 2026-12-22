use paredit_core_cli::CommandResult;

use crate::case_key_eql_pitfall::cli::args::CaseKeyEqlPitfallReportArgs;
use crate::case_key_eql_pitfall::cli::render::print_case_key_eql_pitfall_report;
use crate::case_key_eql_pitfall::usecase::{
    build_case_key_eql_pitfall_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn case_key_eql_pitfall_report(args: CaseKeyEqlPitfallReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_case_key_eql_pitfall_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_case_key_eql_pitfall_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "case-key-eql-pitfall-report policy failed: {message}"
        )));
    }

    Ok(())
}
