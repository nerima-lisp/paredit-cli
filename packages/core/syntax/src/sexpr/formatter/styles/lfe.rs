//! LFE indentation as `lfe-indent-function` in the Emacs `lfe-mode` package
//! (`lfe-indent.el`) does it.
//!
//! That function looks up the head symbol's `lfe-indent-function` property,
//! which `define-lfe-indent` sets from the table below. A head without one
//! that is longer than three characters and starts with `def` (any case, as
//! `case-fold-search` is on) indents like a definition. Any other head is an
//! ordinary call. Symbols are case sensitive and a package-style prefix is not
//! stripped, so `LET` and `cl:if` are ordinary calls.

use super::common_lisp::ArgColumns;
use super::{Formatter, ListStyle};

/// The `lfe-indent-function` property of `head`: how many arguments
/// `lfe-indent-specform` treats as distinguished.
fn specform_count(head: &str) -> Option<usize> {
    match head {
        "catch" | "extend-module" | "else" | "eval-when-compile" | "match-lambda"
        | "match-spec" | "maybe" | "progn" | "receive" | "when" | "begin" | "syntax-rules"
        | "macro" => Some(0),
        "after" | "bc" | "binary-comp" | "case" | "define-function" | "define-macro"
        | "define-module" | "flet" | "flet*" | "fletrec" | "if" | "lambda" | "let" | "let*"
        | "let-function" | "letrec-function" | "let-macro" | "lc" | "list-comp" | "macrolet"
        | "prog1" | "try" | "syntaxlet" | "let-syntax" => Some(1),
        ":" | "call" | "do" | "prog2" => Some(2),
        "defflavor" => Some(3),
        _ => None,
    }
}

/// `lfe-indent-function` takes a head longer than three characters that
/// starts with `def` for a definition, when it has no property.
fn is_definition_head(head: &str) -> bool {
    head.len() > 3 && head.as_bytes()[..3].eq_ignore_ascii_case(b"def")
}

/// The `(distinguished arguments, first argument offset)` of the head, or
/// `None` for an ordinary call.
///
/// `lfe-indent-specform` puts the first or second distinguished argument two
/// `lfe-body-indent` steps in and the body one step in. With no distinguished
/// argument the first argument that starts a line goes one step in. A
/// definition is the same with one distinguished argument, the name, and the
/// lines after it one step in.
pub(super) fn indent_spec(head: &str) -> Option<(usize, usize)> {
    match specform_count(head) {
        Some(0) => Some((0, 2)),
        Some(count) => Some((count, 4)),
        None if is_definition_head(head) => Some((1, 2)),
        None => None,
    }
}

/// The layout of a list with this head.
///
/// The shapes that existed before LFE had a table of its own keep their line
/// breaks, and only the columns follow `lfe-indent-function`: a binding list
/// stays on the head line of `let`, a clause starts its own line, and so on.
pub(super) fn style(head: &str) -> ListStyle {
    match head {
        "let" | "let*" => ListStyle::Binding,
        "flet" | "macrolet" => ListStyle::LocalFunctions,
        "case" => ListStyle::CaseClauses,
        "cond" => ListStyle::CondClauses,
        "lambda" => ListStyle::Lambda,
        "defun" | "defmacro" => ListStyle::Definition,
        "progn" | "prog1" | "prog2" => ListStyle::HeadBody,
        _ => {
            // These put the body on lines of its own even when the whole form
            // would fit on one line.
            let compact = !matches!(head, "if" | "when" | "catch" | "do");
            indent_spec(head).map_or(
                ListStyle::General,
                |(distinguished_args, first_arg_offset)| {
                    Formatter::distinguished_body_with_compact(
                        distinguished_args,
                        first_arg_offset,
                        compact,
                    )
                },
            )
        }
    }
}

/// `lfe-indent-function` indents a form whose first element does not start
/// like a symbol under that element rather than under the first argument.
/// Past the expression prefixes, which `parse-partial-sexp` steps over, those
/// are the string and quoted-symbol delimiters and the escape in the
/// `lfe-mode` syntax table.
pub(super) fn is_symbol_head(text: &str) -> bool {
    !text
        .trim_start_matches(['#', '\'', '`', ','])
        .starts_with(['"', '|', '\\'])
}

/// Columns for the arguments of `prog1` and `prog2`, whose leading
/// arguments are distinguished and so start two steps in.
pub(super) fn arg_columns(head: &str) -> ArgColumns {
    match head {
        "prog1" => ArgColumns::Leading(&[4]),
        "prog2" => ArgColumns::Leading(&[4, 4]),
        _ => ArgColumns::Default,
    }
}
