mod bindings;
mod forms;
mod patterns;
mod semantic;
mod symbols;

use paredit_core_semantics::semantics::binding::policy::is_pure_standard_scheme_procedure;
use paredit_core_syntax::common_lisp::{
    common_lisp_operator_head_eq, common_lisp_symbol_reference_eq, is_common_lisp_declaration_form,
};
use paredit_core_syntax::dialect::{Dialect, ExtractFunctionOperation, VerifiedSemanticPolicy};
use paredit_core_syntax::sexpr::{Delimiter, ExpressionKind, ExpressionView, ReaderPrefix};

use super::syntax::{atom_text, list_head};
use forms::collect_inferred_extract_function_special_form;
use symbols::is_extract_function_param_candidate;

pub type ExtractFunctionSemantic = VerifiedSemanticPolicy<ExtractFunctionOperation>;

pub(super) use semantic::enclosing_bindings;

pub(super) struct InferenceOutput {
    values: Vec<String>,
    external_callables: std::collections::HashSet<String>,
}

impl std::ops::Deref for InferenceOutput {
    type Target = Vec<String>;
    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

impl std::ops::DerefMut for InferenceOutput {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.values
    }
}

pub fn infer_extract_function_params(
    semantic: ExtractFunctionSemantic,
    selection: &ExpressionView,
    explicit_params: &[String],
) -> Vec<String> {
    infer(semantic, selection, explicit_params, Default::default())
}

pub(super) fn infer_with_context(
    semantic: ExtractFunctionSemantic,
    selection: &ExpressionView,
    explicit_params: &[String],
    external_callables: std::collections::HashSet<String>,
) -> Vec<String> {
    infer(semantic, selection, explicit_params, external_callables)
}

fn infer(
    semantic: ExtractFunctionSemantic,
    selection: &ExpressionView,
    explicit_params: &[String],
    external_callables: std::collections::HashSet<String>,
) -> Vec<String> {
    let mut params = InferenceOutput {
        values: Vec::new(),
        external_callables,
    };
    collect_inferred_extract_function_params(
        semantic,
        selection,
        false,
        explicit_params,
        &Vec::new(),
        &mut params,
    );
    params.values
}

pub fn extract_function_param_name_eq(
    semantic: ExtractFunctionSemantic,
    left: &str,
    right: &str,
) -> bool {
    match semantic.dialect() {
        Dialect::CommonLisp => common_lisp_symbol_reference_eq(left, right),
        _ => semantic.identifiers_equal(left, right),
    }
}

fn collect_inferred_extract_function_params(
    semantic: ExtractFunctionSemantic,
    view: &ExpressionView,
    is_call_head: bool,
    explicit_params: &[String],
    bound_params: &[String],
    params: &mut crate::extract_function::domain::inference::InferenceOutput,
) {
    let quote_form = list_head(view).is_some_and(|head| {
        if semantic.dialect() == Dialect::CommonLisp {
            common_lisp_operator_head_eq(head, "quote")
        } else {
            head == "quote"
        }
    });
    if view.reader_prefixes.contains(&ReaderPrefix::Quote) || quote_form {
        return;
    }
    if let Some(text) = atom_text(view) {
        if view.reader_prefixes.contains(&ReaderPrefix::Function) {
            return;
        }

        let value_position = !is_call_head
            || params.external_callables.contains(text)
            || (matches!(semantic.dialect(), Dialect::Scheme | Dialect::Racket)
                && !is_pure_standard_scheme_procedure(text)
                && !matches!(
                    text,
                    "if" | "begin"
                        | "set!"
                        | "cond"
                        | "case"
                        | "and"
                        | "or"
                        | "when"
                        | "unless"
                        | "do"
                        | "define"
                        | "let"
                        | "let*"
                        | "letrec"
                        | "lambda"
                        | "quote"
                        | "quasiquote"
                        | "unquote"
                        | "unquote-splicing"
                        | "syntax-rules"
                        | "define-syntax"
                        | "let-syntax"
                        | "letrec-syntax"
                ));
        if value_position
            && is_extract_function_param_candidate(text)
            && !explicit_params
                .iter()
                .any(|param| extract_function_param_name_eq(semantic, param, text))
            && !bound_params
                .iter()
                .any(|param| extract_function_param_name_eq(semantic, param, text))
            && !params
                .iter()
                .any(|param| extract_function_param_name_eq(semantic, param, text))
        {
            params.push(text.to_owned());
        }
        return;
    }

    if semantic.dialect() == Dialect::CommonLisp
        && view.kind == ExpressionKind::List
        && view.delimiter == Some(Delimiter::Paren)
    {
        if let Some(head) = list_head(view) {
            if is_common_lisp_declaration_form(head) {
                return;
            }
        }
    }

    if semantic::collect_inferred_extract_function_semantic_form(
        semantic,
        view,
        explicit_params,
        bound_params,
        params,
    ) {
        return;
    }

    if collect_inferred_extract_function_special_form(
        semantic,
        view,
        explicit_params,
        bound_params,
        params,
    ) {
        return;
    }

    for (index, child) in view.children.iter().enumerate() {
        collect_inferred_extract_function_params(
            semantic,
            child,
            view.kind == ExpressionKind::List
                && view.delimiter == Some(Delimiter::Paren)
                && index == 0,
            explicit_params,
            bound_params,
            params,
        );
    }
}
