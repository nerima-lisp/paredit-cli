use paredit_core_cli::CommandResult;

use crate::cond_to_case_candidate::cli::args::CondToCaseCandidateReportArgs;
use crate::cond_to_case_candidate::cli::render::print_cond_to_case_candidate_report;
use crate::cond_to_case_candidate::usecase::{
    build_cond_to_case_candidate_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn cond_to_case_candidate_report(args: CondToCaseCandidateReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_cond_to_case_candidate_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_cond_to_case_candidate_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "cond-to-case-candidate-report policy failed: {message}"
        )));
    }

    Ok(())
}
