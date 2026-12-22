use paredit_core_cli::CommandResult;

use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

use crate::symbol_function_fset_dynamic_name::cli::args::SymbolFunctionFsetDynamicNameReportArgs;
use crate::symbol_function_fset_dynamic_name::cli::render::print_symbol_function_fset_dynamic_name_report;
use crate::symbol_function_fset_dynamic_name::usecase::{
    build_symbol_function_fset_dynamic_name_report, evaluate_fail_on_violation_policy,
};

pub fn symbol_function_fset_dynamic_name_report(
    args: SymbolFunctionFsetDynamicNameReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_symbol_function_fset_dynamic_name_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_symbol_function_fset_dynamic_name_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "symbol-function-fset-dynamic-name-report policy failed: {message}"
        )));
    }

    Ok(())
}
