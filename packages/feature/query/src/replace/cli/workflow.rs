//! `query replace` — structural search-and-replace.
//!
//! Every other write command in this tool knows its edit at compile time:
//! `convert-if-to-when` converts `if` to `when` and nothing else, and the
//! shape it is allowed to produce was reviewed when it was written. This one
//! takes both halves from the caller, which is what makes a codemod something
//! a user can write — and also why the safety has to be structural rather
//! than per-transform.
//!
//! Three things stand between a template and a corrupted file:
//!
//! 1. **Nothing is written without `--write`.** The default prints the plan.
//! 2. **The rewrite must reparse.** [`emit_document`] refuses to persist text
//!    that no longer reads as the input dialect. This catches an unbalanced
//!    template and nothing subtler, which is exactly why it is not the only
//!    guard.
//! 3. **Two silent-loss cases are refused up front**, in
//!    `paredit_core_syntax::selector::rewrite`: rewriting inside a match
//!    already rewritten, and rewriting away a comment no capture carries.
//!    Both produce source that parses, so the reparse guard would pass them.
//!
//! What is deliberately *not* guaranteed: that the rewrite preserves meaning.
//! `--query '(car ?x)' --rewrite '(cdr ?x)'` is a valid instruction and this
//! command carries it out. The reviewable artifact is the plan, which is why
//! it prints by default.

use paredit_core_cli::{CliResult, CommandResult};

use paredit_core_cli::args::DialectArg;
use paredit_core_cli::shared::{
    analyze_files, emit_document, note_partial_file_failures, prepare_expected_write,
    total_file_failure, write_files_with_rollback_expected,
};
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::selector::{Pattern, RewriteAllowances, Template};

use crate::replace::cli::args::QueryReplaceArgs;
use crate::replace::cli::render::print_replace_report;
use crate::replace::usecase::{FileRewrite, RewriteTotals, build_file_rewrite};
use crate::scan::selected_files;

pub fn query_replace(args: QueryReplaceArgs) -> CommandResult {
    let dialect = pattern_dialect(args.dialect);
    let pattern = Pattern::parse(&args.query, dialect)?;
    let template = Template::parse(&args.rewrite, dialect)?;
    // Before a single file is read: a template naming a capture the pattern
    // does not bind is a mistake in the command line, and discovering it on
    // file four hundred sends the caller looking at the wrong thing.
    template.check_against(&pattern)?;

    let allow = RewriteAllowances {
        comment_loss: args.allow_comment_loss,
        quoted: args.include_quoted,
    };
    let files = selected_files(&args.input, &args.roots)?;
    // A file that will not parse is reported, not fatal: a workspace command
    // that aborts on the first unreadable file is unusable on a real
    // repository. The source text is kept only for a file that will actually
    // be written — retaining every file's bytes for the whole run cost 200 MB
    // on a 57 MB tree that matched nothing.
    let analysis = analyze_files(&files, args.dialect, |file, file_dialect, tree, input| {
        let rewrite = build_file_rewrite(file, file_dialect, tree, &pattern, &template, allow);
        let source = rewrite.is_touched().then(|| (input.clone(), file_dialect));
        CliResult::Ok((rewrite, source))
    });
    if analysis.is_total_failure() {
        return Err(total_file_failure(analysis.failed).into());
    }
    note_partial_file_failures(&analysis.failed);
    let rewrites = analysis.succeeded;

    // References, not clones: a `Vec<&FileRewrite>` is a vector of pointers.
    let plans: Vec<&FileRewrite> = rewrites.iter().map(|(plan, _)| plan).collect();
    let totals = RewriteTotals::of(&plans);

    if args.write || args.diff {
        let mut writes = Vec::new();
        for (plan, source) in &rewrites {
            let (Some(rewritten), Some((input, file_dialect))) =
                (plan.rewritten.clone(), source.as_ref())
            else {
                continue;
            };
            if args.write {
                writes.push(prepare_expected_write(
                    input,
                    *file_dialect,
                    rewritten.clone(),
                )?);
            }
            if args.diff {
                emit_document(input, *file_dialect, false, true, rewritten)?;
            }
        }
        if !writes.is_empty() {
            write_files_with_rollback_expected(writes)?;
        }
        // With --diff the diff *is* the report; printing the plan beside it
        // would say the same thing twice in two formats.
        if !args.diff {
            print_replace_report(&plans, &totals, &args, args.output)?;
        }
    } else {
        print_replace_report(&plans, &totals, &args, args.output)?;
    }

    if args.check && totals.replacements > 0 {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "query replace policy failed: --check, {} replacement(s) pending in {} file(s)",
            totals.replacements, totals.files_touched
        )));
    }
    Ok(())
}

/// Which reader parses the pattern and the template.
///
/// Both are read with one reader, never with each file's own: a pattern that
/// meant one thing in `foo.lisp` and another in `foo.clj` would make a single
/// `--rewrite` two different instructions in one run.
fn pattern_dialect(explicit: Option<DialectArg>) -> Dialect {
    explicit.map_or(Dialect::CommonLisp, Dialect::from)
}
