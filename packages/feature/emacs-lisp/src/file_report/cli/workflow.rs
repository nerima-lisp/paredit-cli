use paredit_core_cli::CommandResult;

use crate::file_report::cli::args::EmacsLispFileReportArgs;
use crate::file_report::cli::render::print_emacs_lisp_file_report;
use crate::file_report::domain::{
    EmacsLispFilePolicyOptions, collect_emacs_lisp_file_facts, evaluate_emacs_lisp_file_policy,
};
use paredit_core_cli::shared::read_input_dialect_and_tree;

pub fn emacs_lisp_file_report(args: EmacsLispFileReportArgs) -> CommandResult {
    let mut files = Vec::new();

    for file in &args.files {
        let (input, dialect, tree) = read_input_dialect_and_tree(Some(file.clone()), args.dialect)?;
        files.push(collect_emacs_lisp_file_facts(
            file,
            dialect,
            &tree,
            &input.text,
        ));
    }

    let policy = evaluate_emacs_lisp_file_policy(
        EmacsLispFilePolicyOptions::new(args.fail_on_missing_lexical_binding),
        &files,
    );
    let policy_passed = policy.passed;
    let policy_message = policy.violations.join("; ");

    print_emacs_lisp_file_report(&files, &policy, args.output)?;

    if !policy_passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "elisp-file policy failed: {policy_message}"
        )));
    }

    Ok(())
}
