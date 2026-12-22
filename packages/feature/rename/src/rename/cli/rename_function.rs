use paredit_core_cli::CommandResult;

use super::args::RenameFunctionArgs;
use super::shared::{CallableRenameCommand, CallableRenamePlanData, run_callable_rename};
use crate::rename::domain as rename_usecase;

pub fn rename_function(args: RenameFunctionArgs) -> CommandResult {
    run_callable_rename(
        CallableRenameCommand {
            files: &args.files,
            dialect: args.dialect,
            from: &args.from,
            to: &args.to,
            write: args.write,
            fail_on_no_change: args.fail_on_no_change,
            output: args.output,
            command: "rename-function",
            missing_definition_error: "rename-function requires at least one matching callable definition",
        },
        |input, dialect| {
            let request = rename_usecase::RenameFunctionRequest {
                input,
                dialect,
                from: args.from.clone(),
                to: args.to.clone(),
            };
            let plan = rename_usecase::plan_safe_rename_function(request, args.files.len() == 1)?;
            Ok(CallableRenamePlanData {
                dialect: plan.dialect,
                definitions: plan.definitions,
                calls: plan.calls,
                rewritten: plan.rewritten,
                changed: plan.changed,
            })
        },
    )
}
