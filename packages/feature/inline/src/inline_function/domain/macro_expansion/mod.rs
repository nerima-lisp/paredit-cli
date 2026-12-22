use std::collections::BTreeMap;

use crate::error::{InlineInternalError, InlineResult, InlineSafetyError};
use expansion::{
    count_references_in_expanded_expression, expand_unquote_expression, expand_unquote_splicing,
};

use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{ExpressionKind, ExpressionView, ReaderPrefix};

use super::InlineFunctionParameterPlan;
use super::substitution::substitute_inline_function_body;

mod expansion;
mod literal_render;

pub fn expand_inline_macro_body(
    dialect: Dialect,
    input: &str,
    body: &ExpressionView,
    body_bindings: &[(String, String)],
    argument_bindings: &[(String, String)],
    allow_duplicate_evaluation: bool,
    allow_drop_arguments: bool,
) -> InlineResult<(String, Vec<InlineFunctionParameterPlan>)> {
    let mut reference_counts = BTreeMap::new();
    for (name, _) in argument_bindings {
        reference_counts.insert(name.clone(), 0usize);
    }

    let replacement = if body.reader_prefixes.first() == Some(&ReaderPrefix::Quasiquote) {
        render_macro_template(
            dialect,
            input,
            body,
            0,
            body_bindings,
            argument_bindings,
            &mut reference_counts,
        )?
    } else {
        expand_plain_macro_body(
            dialect,
            input,
            body,
            body_bindings,
            argument_bindings,
            &mut reference_counts,
        )?
    };

    let mut parameters = Vec::with_capacity(argument_bindings.len());
    for (name, argument) in argument_bindings {
        let reference_count = reference_counts.remove(name).unwrap_or_default();
        if reference_count == 0 && !allow_drop_arguments {
            return Err(InlineSafetyError::WouldDropArgument {
                argument: argument.to_string(),
                parameter: name.to_string(),
            }
            .into());
        }
        if reference_count > 1 && !allow_duplicate_evaluation {
            return Err(InlineSafetyError::WouldDuplicateArgument {
                argument: argument.to_string(),
                parameter: name.to_string(),
            }
            .into());
        }
        parameters.push(InlineFunctionParameterPlan {
            name: name.clone(),
            argument: argument.clone(),
            reference_count,
        });
    }

    Ok((replacement, parameters))
}

fn expand_plain_macro_body(
    dialect: Dialect,
    input: &str,
    body: &ExpressionView,
    body_bindings: &[(String, String)],
    argument_bindings: &[(String, String)],
    reference_counts: &mut BTreeMap<String, usize>,
) -> InlineResult<String> {
    let (intermediate, _) = substitute_inline_function_body(
        dialect,
        input,
        body,
        &body_bindings
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>(),
        &body_bindings
            .iter()
            .map(|(_, value)| value.clone())
            .collect::<Vec<_>>(),
        true,
        true,
    )?;
    count_references_in_expanded_expression(dialect, &intermediate, reference_counts)?;

    let intermediate_tree = expansion::parse_single_expression_tree(dialect, &intermediate)?;
    let intermediate_expression = intermediate_tree
        .select_path(&paredit_core_syntax::sexpr::Path::root_child(0))?
        .view();
    let (expanded, _) = substitute_inline_function_body(
        dialect,
        &intermediate,
        &intermediate_expression,
        &argument_bindings
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>(),
        &argument_bindings
            .iter()
            .map(|(_, value)| value.clone())
            .collect::<Vec<_>>(),
        true,
        true,
    )?;
    Ok(expanded)
}

fn render_macro_template(
    dialect: Dialect,
    input: &str,
    view: &ExpressionView,
    quasiquote_depth: usize,
    body_bindings: &[(String, String)],
    argument_bindings: &[(String, String)],
    reference_counts: &mut BTreeMap<String, usize>,
) -> InlineResult<String> {
    render_prefixed_expression(
        dialect,
        input,
        view,
        0,
        quasiquote_depth,
        body_bindings,
        argument_bindings,
        reference_counts,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "macro template rendering threads the full expansion context plus dialect"
)]
fn render_prefixed_expression(
    dialect: Dialect,
    input: &str,
    view: &ExpressionView,
    prefix_index: usize,
    quasiquote_depth: usize,
    body_bindings: &[(String, String)],
    argument_bindings: &[(String, String)],
    reference_counts: &mut BTreeMap<String, usize>,
) -> InlineResult<String> {
    let Some(prefix) = view.reader_prefixes.get(prefix_index).copied() else {
        return render_core_expression(
            dialect,
            input,
            view,
            quasiquote_depth,
            body_bindings,
            argument_bindings,
            reference_counts,
        );
    };

    match prefix {
        ReaderPrefix::Quasiquote => {
            let rendered = render_prefixed_expression(
                dialect,
                input,
                view,
                prefix_index + 1,
                quasiquote_depth + 1,
                body_bindings,
                argument_bindings,
                reference_counts,
            )?;
            if quasiquote_depth == 0 {
                Ok(rendered)
            } else {
                Ok(format!(
                    "{}{rendered}",
                    view.reader_prefix_spans[prefix_index].slice(input)
                ))
            }
        }
        ReaderPrefix::Unquote => {
            if quasiquote_depth == 1 {
                expand_unquote_expression(
                    dialect,
                    input,
                    view,
                    body_bindings,
                    argument_bindings,
                    reference_counts,
                )
            } else {
                let rendered = render_prefixed_expression(
                    dialect,
                    input,
                    view,
                    prefix_index + 1,
                    quasiquote_depth.saturating_sub(1),
                    body_bindings,
                    argument_bindings,
                    reference_counts,
                )?;
                Ok(format!(
                    "{}{rendered}",
                    view.reader_prefix_spans[prefix_index].slice(input)
                ))
            }
        }
        ReaderPrefix::UnquoteSplicing => {
            if quasiquote_depth == 1 {
                Err(InlineInternalError::UnsupportedTopLevelSplice.into())
            } else {
                let rendered = render_prefixed_expression(
                    dialect,
                    input,
                    view,
                    prefix_index + 1,
                    quasiquote_depth.saturating_sub(1),
                    body_bindings,
                    argument_bindings,
                    reference_counts,
                )?;
                Ok(format!(
                    "{}{rendered}",
                    view.reader_prefix_spans[prefix_index].slice(input)
                ))
            }
        }
        ReaderPrefix::Quote => Ok(format!(
            "{}{}",
            view.reader_prefix_spans[prefix_index].slice(input),
            render_prefixed_expression(
                dialect,
                input,
                view,
                prefix_index + 1,
                quasiquote_depth,
                body_bindings,
                argument_bindings,
                reference_counts,
            )?
        )),
        ReaderPrefix::Function => Ok(format!(
            "{}{}",
            view.reader_prefix_spans[prefix_index].slice(input),
            render_prefixed_expression(
                dialect,
                input,
                view,
                prefix_index + 1,
                quasiquote_depth,
                body_bindings,
                argument_bindings,
                reference_counts,
            )?
        )),
        ReaderPrefix::ReadEval => Ok(view.span.slice(input).to_owned()),
        // LFE's `#B(`/`#M(`/`#S(` render the same way: the dispatch, then the
        // list. `as_source` spells them upper case, so a body written `#b(…)`
        // comes back `#B(…)`; LFE's scanner accepts either and its own printer
        // writes upper case, so this normalises the spelling of a literal
        // rather than changing it. Every span-based path -- the formatter and
        // all structural edits -- keeps the original bytes.
        //
        // Carp's `&`/`@`/`~`/`$` join these: each re-emits its own spelling and
        // keeps expanding the form underneath, which is why they carry a real
        // `as_source` rather than borrowing another variant's.
        ReaderPrefix::HashLiteral
        | ReaderPrefix::LfeBinary
        | ReaderPrefix::LfeMap
        | ReaderPrefix::LfeStruct
        | ReaderPrefix::Metadata
        | ReaderPrefix::ReaderConditional
        | ReaderPrefix::ReaderConditionalSplicing
        | ReaderPrefix::Ref
        | ReaderPrefix::Copy
        | ReaderPrefix::Deref
        | ReaderPrefix::StaticArray => Ok(format!(
            "{}{}",
            view.reader_prefix_spans[prefix_index].slice(input),
            render_prefixed_expression(
                dialect,
                input,
                view,
                prefix_index + 1,
                quasiquote_depth,
                body_bindings,
                argument_bindings,
                reference_counts,
            )?
        )),
    }
}

fn render_core_expression(
    dialect: Dialect,
    input: &str,
    view: &ExpressionView,
    quasiquote_depth: usize,
    body_bindings: &[(String, String)],
    argument_bindings: &[(String, String)],
    reference_counts: &mut BTreeMap<String, usize>,
) -> InlineResult<String> {
    match view.kind {
        ExpressionKind::Atom => Ok(view.content_span.slice(input).to_owned()),
        ExpressionKind::List => {
            let delimiter = view
                .delimiter
                .ok_or(InlineInternalError::ExpectedDelimitedListInMacroBody)?;
            let mut rendered_children = Vec::with_capacity(view.children.len());
            for child in &view.children {
                if quasiquote_depth == 1
                    && child.reader_prefixes.first() == Some(&ReaderPrefix::UnquoteSplicing)
                {
                    rendered_children.extend(expand_unquote_splicing(
                        dialect,
                        input,
                        child,
                        body_bindings,
                        argument_bindings,
                        reference_counts,
                    )?);
                    continue;
                }
                rendered_children.push(render_macro_template(
                    dialect,
                    input,
                    child,
                    quasiquote_depth,
                    body_bindings,
                    argument_bindings,
                    reference_counts,
                )?);
            }
            Ok(literal_render::render_list(delimiter, rendered_children))
        }
        ExpressionKind::Root => Err(InlineInternalError::MacroBodyNotSingleExpression.into()),
    }
}

#[cfg(test)]
mod prefix_regression_tests {
    use super::*;
    use paredit_core_syntax::sexpr::{Path, SyntaxTree};

    #[test]
    fn clojure_deref_spelling_survives_inline_expansion() {
        let input = "@(x)";
        let tree = SyntaxTree::parse_with_dialect(input, Dialect::Clojure).unwrap();
        let view = tree.select_path(&Path::root_child(0)).unwrap().view();
        let actual = render_macro_template(
            Dialect::Clojure,
            input,
            &view,
            0,
            &[],
            &[],
            &mut BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(actual, input);
    }

    #[test]
    fn carp_deref_and_prefixed_atoms_survive_inline_expansion() {
        for (dialect, input) in [
            (Dialect::Carp, "~(x)"),
            (Dialect::Carp, "~x"),
            (Dialect::Clojure, "@x"),
        ] {
            let tree = SyntaxTree::parse_with_dialect(input, dialect).unwrap();
            let view = tree.select_path(&Path::root_child(0)).unwrap().view();
            let actual =
                render_macro_template(dialect, input, &view, 0, &[], &[], &mut BTreeMap::new())
                    .unwrap();
            assert_eq!(actual, input);
        }
    }
}
