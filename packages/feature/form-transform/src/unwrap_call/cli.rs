use crate::unwrap_call::usecase::{UnwrapCallPlan, UnwrapCallRequest, plan_unwrap_call};
use clap::Args;
use paredit_core_cli::CliResult;
use paredit_core_cli::args::CompactSelectorArgs;
use paredit_core_cli::args::DialectArg;
use paredit_core_cli::args::OutputFormat;
use paredit_core_cli::safe_text;
use paredit_core_cli::shared::read_input_dialect_and_tree;
use paredit_core_cli::shared::resolve_compact_target;
use paredit_core_cli::shared::write_file_with_rollback;
use paredit_core_syntax::sexpr::SymbolName;
use serde_json::json;
use std::path::PathBuf;

#[derive(Debug, Args)]
pub struct UnwrapCallArgs {
    /// Input file. Required when --write is used; reads stdin otherwise.
    #[arg(short, long)]
    file: Option<PathBuf>,
    /// Override extension-based dialect detection.
    #[arg(long)]
    dialect: Option<DialectArg>,
    #[command(flatten)]
    selector: CompactSelectorArgs,
    /// Optional guard: fail unless the selected call has this function head.
    #[arg(long)]
    function: Option<SymbolName>,
    /// Zero-based call argument to keep. The function head is not counted.
    #[arg(long, default_value_t = 0)]
    argument_index: usize,
    /// Rewrite the input file in place. Without this flag, only prints a plan.
    #[arg(long)]
    write: bool,
    /// Output format for agent consumption.
    #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
    output: OutputFormat,
}

pub fn unwrap_call(args: UnwrapCallArgs) -> CliResult<()> {
    let (input, dialect, tree) = read_input_dialect_and_tree(args.file.clone(), args.dialect)?;
    let target = resolve_compact_target(&tree, dialect, &args.selector, "refactor unwrap-call")?;
    let selection = tree.select_path(&target.path)?;
    let selected = selection.view();
    let plan = plan_unwrap_call(UnwrapCallRequest {
        input: &input.text,
        dialect,
        path: Some(target.path),
        target: selected,
        expected_function: args.function,
        argument_index: args.argument_index,
    })?;
    let mut written = false;

    if args.write {
        let file = input
            .file
            .as_ref()
            .ok_or(paredit_core_cli::ArgumentError::WriteRequiresFile)?;
        if plan.changed {
            write_file_with_rollback(file.clone(), plan.rewritten.clone(), dialect)?;
        }
        written = true;
    }

    print_unwrap_call_plan(&plan, written, args.output)
}

fn print_unwrap_call_plan(
    plan: &UnwrapCallPlan,
    written: bool,
    output: OutputFormat,
) -> CliResult<()> {
    match output {
        OutputFormat::Text => {
            println!("dialect\t{}", plan.dialect.label());
            if let Some(path) = &plan.path {
                println!("path\t{}", safe_text!(path));
            }
            println!("function\t{}", safe_text!(plan.function));
            println!(
                "span\t{}..{}",
                plan.span.start().get(),
                plan.span.end().get()
            );
            println!("argument_index\t{}", plan.argument_index);
            println!(
                "argument_span\t{}..{}",
                plan.argument_span.start().get(),
                plan.argument_span.end().get()
            );
            println!("call_argument_count\t{}", plan.call_argument_count);
            println!("replacement\t{}", safe_text!(plan.replacement));
            println!("changed\t{}", plan.changed);
            println!("written\t{written}");
        }
        OutputFormat::Json => println!(
            "{}",
            paredit_core_cli::runtime::report_json(&json!({
                "schema_version": 1,
                "dialect": plan.dialect.label(),
                "path": plan.path.as_ref().map(ToString::to_string),
                "function": plan.function.as_str(),
                "span": {
                    "start": plan.span.start().get(),
                    "end": plan.span.end().get(),
                },
                "argumentIndex": plan.argument_index,
                "argumentSpan": {
                    "start": plan.argument_span.start().get(),
                    "end": plan.argument_span.end().get(),
                },
                "callArgumentCount": plan.call_argument_count,
                "replacement": &plan.replacement,
                "changed": plan.changed,
                "written": written,
                "rewritten": &plan.rewritten,
            }))?
        ),
    }
    Ok(())
}
