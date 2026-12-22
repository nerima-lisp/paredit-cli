use paredit_core_cli::CommandResult;

use crate::dotimes_bound_mutation_has_no_effect::cli::args::DotimesBoundMutationHasNoEffectReportArgs;
use crate::dotimes_bound_mutation_has_no_effect::cli::render::print_dotimes_bound_mutation_has_no_effect_report;
use crate::dotimes_bound_mutation_has_no_effect::usecase::{
    build_dotimes_bound_mutation_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn dotimes_bound_mutation_has_no_effect_report(
    args: DotimesBoundMutationHasNoEffectReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_dotimes_bound_mutation_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_dotimes_bound_mutation_has_no_effect_report(
        &reports,
        &policy,
        args.output,
        args.verbosity,
    )?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "dotimes-bound-mutation-has-no-effect-report policy failed: {message}"
        )));
    }

    Ok(())
}
