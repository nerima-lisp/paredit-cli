use std::collections::BTreeMap;

use crate::error::{InlineInternalError, InlineResult};

use paredit_core_semantics::lexical_scope::collect_unshadowed_symbol_references;
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{ExpressionKind, ExpressionView, SymbolName};

use super::literal_render::{render_literal_expression, render_unquoted_source};
use super::substitute_inline_function_body;

pub fn expand_unquote_expression(
    dialect: Dialect,
    input: &str,
    view: &ExpressionView,
    body_bindings: &[(String, String)],
    argument_bindings: &[(String, String)],
    reference_counts: &mut BTreeMap<String, usize>,
) -> InlineResult<String> {
    let literal_source = render_unquoted_source(view, input)?;
    let literal_tree =
        paredit_core_syntax::sexpr::SyntaxTree::parse_with_dialect(&literal_source, dialect)
            .map_err(|_| InlineInternalError::InvalidUnquote)?;
    let expression = literal_tree
        .select_path(&paredit_core_syntax::sexpr::Path::root_child(0))?
        .view();
    let (intermediate, _) = substitute_inline_function_body(
        dialect,
        &literal_source,
        &expression,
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

    let intermediate_tree = parse_single_expression_tree(dialect, &intermediate)?;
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

pub fn count_references_in_expanded_expression(
    dialect: Dialect,
    source: &str,
    reference_counts: &mut BTreeMap<String, usize>,
) -> InlineResult<()> {
    let expression_tree = parse_single_expression_tree(dialect, source)?;
    let expression = expression_tree
        .select_path(&paredit_core_syntax::sexpr::Path::root_child(0))?
        .view();

    for (name, count) in reference_counts.iter_mut() {
        let symbol = SymbolName::new(name.clone())?;
        let mut spans = Vec::new();
        collect_unshadowed_symbol_references(dialect, &expression, &symbol, source, &mut spans);
        *count += spans.len();
    }

    Ok(())
}

pub fn parse_single_expression_tree(
    dialect: Dialect,
    source: &str,
) -> InlineResult<paredit_core_syntax::sexpr::SyntaxTree> {
    Ok(paredit_core_syntax::sexpr::SyntaxTree::parse_with_dialect(
        source, dialect,
    )?)
}

pub fn expand_unquote_splicing(
    dialect: Dialect,
    input: &str,
    view: &ExpressionView,
    body_bindings: &[(String, String)],
    argument_bindings: &[(String, String)],
    reference_counts: &mut BTreeMap<String, usize>,
) -> InlineResult<Vec<String>> {
    let expanded = expand_unquote_expression(
        dialect,
        input,
        view,
        body_bindings,
        argument_bindings,
        reference_counts,
    )?;
    let expanded_tree =
        paredit_core_syntax::sexpr::SyntaxTree::parse_with_dialect(&expanded, dialect)
            .map_err(|_| InlineInternalError::InvalidSpliceExpansion)?;
    let expression = expanded_tree
        .select_path(&paredit_core_syntax::sexpr::Path::root_child(0))?
        .view();
    if expression.kind != ExpressionKind::List {
        return Err(InlineInternalError::SpliceMustProduceList.into());
    }
    Ok(expression
        .children
        .iter()
        .map(|child| render_literal_expression(child, &expanded))
        .collect())
}
