use paredit_core_syntax::dialect::{
    BinderShape, BindingVisibility, BodyShape, DefinitionShape, Dialect, NameListArity,
    ParameterShape, RelativeNodePath, ScopeShape,
};
use paredit_core_syntax::sexpr::{ByteSpan, ExpressionView};

use super::bindings::{ExtractFunctionBindingEntry, extract_function_binding_entries};
use super::forms::{extend_extract_function_bound_params, push_extract_function_bound_param};
use super::patterns::{extract_function_pattern_names, parameter_names};
use super::{ExtractFunctionSemantic, collect_inferred_extract_function_params};

pub(in crate::extract_function::domain) fn enclosing_bindings(
    semantic: ExtractFunctionSemantic,
    root: &ExpressionView,
    selected: ByteSpan,
) -> std::collections::HashSet<String> {
    let mut names = std::collections::HashSet::new();
    let mut current = root;
    while current.span != selected {
        let Some((index, child)) = current
            .children
            .iter()
            .enumerate()
            .find(|(_, child)| child.span.contains_span(selected))
        else {
            break;
        };
        if let Some(scope) = semantic.scope_shape(current) {
            let body = match scope.body() {
                BodyShape::ChildrenFrom(first) => index >= first,
                BodyShape::ChildrenAfter(path) => index > path.child(),
                BodyShape::ClauseChildrenFrom {
                    first_clause_index,
                    body_child_index,
                } => {
                    index >= first_clause_index
                        && child
                            .children
                            .iter()
                            .skip(body_child_index)
                            .any(|body| body.span.contains_span(selected))
                }
            };
            match scope.binders() {
                BinderShape::Parameters(parameters) if body => {
                    if let Some(found) = parameter_names_at(semantic, current, parameters) {
                        names.extend(found);
                    }
                }
                BinderShape::NamedParameters { name, parameters } if body => {
                    if let Some(found) = parameter_names_at(semantic, current, parameters) {
                        names.extend(found);
                    }
                    if let Some(name) = resolve_relative(current, name) {
                        names.extend(extract_function_pattern_names(semantic, name));
                    }
                }
                BinderShape::ParameterClauses {
                    name, parameters, ..
                } if body => {
                    if let Some(found) = parameter_names_at(semantic, child, parameters) {
                        names.extend(found);
                    }
                    if let Some(name) = name.and_then(|path| resolve_relative(current, path)) {
                        names.extend(extract_function_pattern_names(semantic, name));
                    }
                }
                BinderShape::FlatPairs {
                    container,
                    first_name_index,
                    stride,
                    visibility,
                } => {
                    if let Some(bindings) = resolve_relative(current, container) {
                        for pair in bindings
                            .children
                            .get(first_name_index..)
                            .unwrap_or_default()
                            .chunks(stride)
                        {
                            if pair.len() < 2 {
                                break;
                            }
                            let in_bindings = bindings.span.contains_span(selected);
                            let visible = body
                                || (in_bindings
                                    && (visibility == BindingVisibility::Recursive
                                        || (visibility == BindingVisibility::Sequential
                                            && pair[1].span.end().get()
                                                <= selected.start().get())));
                            if visible {
                                names.extend(extract_function_pattern_names(semantic, &pair[0]));
                            }
                        }
                    }
                }
                BinderShape::BindingList {
                    container,
                    name,
                    initializer,
                    visibility,
                } if body || visibility != BindingVisibility::Parallel => {
                    if let Some(bindings) = resolve_relative(current, container) {
                        let in_bindings = bindings.span.contains_span(selected);
                        for entry in &bindings.children {
                            let visible = body
                                || (in_bindings
                                    && (visibility == BindingVisibility::Recursive
                                        || (visibility == BindingVisibility::Sequential
                                            && initializer
                                                .and_then(|path| resolve_relative(entry, path))
                                                .is_some_and(|value| {
                                                    value.span.end().get() <= selected.start().get()
                                                }))));
                            if visible {
                                if let Some(pattern) = resolve_relative(entry, name) {
                                    names.extend(extract_function_pattern_names(semantic, pattern));
                                }
                            }
                        }
                    }
                }
                BinderShape::NameList {
                    container,
                    first_name_index,
                    names: arity,
                } if body => {
                    if let Some(container) = resolve_relative(current, container) {
                        if let Some(count) = container
                            .children
                            .len()
                            .checked_sub(first_name_index)
                            .and_then(|n| arity.name_count(n))
                        {
                            for pattern in
                                container.children.iter().skip(first_name_index).take(count)
                            {
                                names.extend(extract_function_pattern_names(semantic, pattern));
                            }
                        }
                    }
                }
                BinderShape::SingleName { name } if body => {
                    if let Some(pattern) = resolve_relative(current, name) {
                        names.extend(extract_function_pattern_names(semantic, pattern));
                    }
                }
                _ => {}
            }
        } else if let Some(definition) = semantic.definition_shape(current) {
            let body = match definition.body() {
                BodyShape::ChildrenFrom(first) => index >= first,
                BodyShape::ChildrenAfter(path) => index > path.child(),
                BodyShape::ClauseChildrenFrom { .. } => false,
            };
            if body {
                if let Some(parameters) = definition.parameters() {
                    if let Some(found) = parameter_names_at(semantic, current, parameters) {
                        names.extend(found);
                    }
                }
            }
        }
        current = child;
    }
    names
}

pub fn collect_inferred_extract_function_semantic_form(
    semantic: ExtractFunctionSemantic,
    view: &ExpressionView,
    explicit_params: &[String],
    bound_params: &[String],
    params: &mut crate::extract_function::domain::inference::InferenceOutput,
) -> bool {
    if semantic.dialect() == Dialect::CommonLisp {
        return false;
    }

    if let Some(scope) = semantic.scope_shape(view) {
        collect_scope(semantic, view, scope, explicit_params, bound_params, params);
        return true;
    }

    if let Some(definition) = semantic.definition_shape(view) {
        collect_definition(
            semantic,
            view,
            definition,
            explicit_params,
            bound_params,
            params,
        );
        return true;
    }

    false
}

fn collect_scope(
    semantic: ExtractFunctionSemantic,
    view: &ExpressionView,
    scope: ScopeShape,
    explicit_params: &[String],
    bound_params: &[String],
    params: &mut crate::extract_function::domain::inference::InferenceOutput,
) {
    match scope.binders() {
        BinderShape::BindingList {
            container,
            visibility,
            ..
        }
        | BinderShape::FlatPairs {
            container,
            visibility,
            ..
        } => collect_binding_scope(
            semantic,
            view,
            container,
            None,
            visibility,
            scope.body(),
            explicit_params,
            bound_params,
            params,
        ),
        BinderShape::NamedBindingList {
            scope_name,
            container,
            visibility,
            ..
        } => collect_binding_scope(
            semantic,
            view,
            container,
            Some(scope_name),
            visibility,
            scope.body(),
            explicit_params,
            bound_params,
            params,
        ),
        BinderShape::NameList {
            container,
            first_name_index,
            names,
        } => collect_name_list_scope(
            semantic,
            view,
            container,
            first_name_index,
            names,
            scope.body(),
            explicit_params,
            bound_params,
            params,
        ),
        BinderShape::SingleName { name } => collect_single_name_scope(
            semantic,
            view,
            name,
            scope.body(),
            explicit_params,
            bound_params,
            params,
        ),
        BinderShape::Parameters(parameters) => collect_parameter_scope(
            semantic,
            view,
            None,
            parameters,
            scope.body(),
            explicit_params,
            bound_params,
            params,
        ),
        BinderShape::NamedParameters { name, parameters } => collect_parameter_scope(
            semantic,
            view,
            Some(name),
            parameters,
            scope.body(),
            explicit_params,
            bound_params,
            params,
        ),
        BinderShape::ParameterClauses {
            name,
            first_clause_index,
            parameters,
        } => collect_parameter_clauses(
            semantic,
            view,
            name,
            first_clause_index,
            parameters,
            scope.body(),
            explicit_params,
            bound_params,
            params,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_binding_scope(
    semantic: ExtractFunctionSemantic,
    view: &ExpressionView,
    container_path: RelativeNodePath,
    scope_name: Option<RelativeNodePath>,
    visibility: BindingVisibility,
    body: BodyShape,
    explicit_params: &[String],
    bound_params: &[String],
    params: &mut crate::extract_function::domain::inference::InferenceOutput,
) {
    let Some(container) = resolve_relative(view, container_path) else {
        return;
    };
    let Some(entries) = extract_function_binding_entries(semantic, container) else {
        return;
    };

    let mut body_bound_params = bound_params.to_vec();
    match visibility {
        BindingVisibility::Parallel => {
            for entry in &entries {
                collect_binding_initializer(semantic, entry, explicit_params, bound_params, params);
            }
            extend_with_binding_names(semantic, &mut body_bound_params, &entries);
        }
        BindingVisibility::Sequential => {
            for entry in &entries {
                collect_binding_initializer(
                    semantic,
                    entry,
                    explicit_params,
                    &body_bound_params,
                    params,
                );
                extend_with_names(semantic, &mut body_bound_params, &entry.names);
            }
        }
        // `letrec`: every name is in scope in every initializer, so all of
        // them are bound before any initializer is read. That is the mirror
        // image of `Parallel`, where none of them is.
        BindingVisibility::Recursive => {
            extend_with_binding_names(semantic, &mut body_bound_params, &entries);
            for entry in &entries {
                collect_binding_initializer(
                    semantic,
                    entry,
                    explicit_params,
                    &body_bound_params,
                    params,
                );
            }
        }
    }

    if let Some(scope_name) = scope_name {
        let Some(name) = resolve_relative(view, scope_name) else {
            return;
        };
        extend_with_pattern(semantic, &mut body_bound_params, name);
    }

    collect_body(
        semantic,
        view,
        body,
        explicit_params,
        &body_bound_params,
        params,
    );
}

fn collect_binding_initializer(
    semantic: ExtractFunctionSemantic,
    entry: &ExtractFunctionBindingEntry,
    explicit_params: &[String],
    bound_params: &[String],
    params: &mut crate::extract_function::domain::inference::InferenceOutput,
) {
    if let Some(value) = &entry.value {
        collect_inferred_extract_function_params(
            semantic,
            value,
            false,
            explicit_params,
            bound_params,
            params,
        );
    }
}

fn extend_with_binding_names(
    semantic: ExtractFunctionSemantic,
    bound_params: &mut Vec<String>,
    entries: &[ExtractFunctionBindingEntry],
) {
    for entry in entries {
        extend_with_names(semantic, bound_params, &entry.names);
    }
}

/// Collects free variables across a binder that names the front of a container
/// and drives itself with the rest, as Fennel's `each` and `for` do. The driver
/// expressions are evaluated before the names exist, so they see only the
/// enclosing bindings.
#[allow(clippy::too_many_arguments)]
fn collect_name_list_scope(
    semantic: ExtractFunctionSemantic,
    view: &ExpressionView,
    container_path: RelativeNodePath,
    first_name_index: usize,
    names: NameListArity,
    body: BodyShape,
    explicit_params: &[String],
    bound_params: &[String],
    params: &mut crate::extract_function::domain::inference::InferenceOutput,
) {
    let Some(container) = resolve_relative(view, container_path) else {
        return;
    };
    let Some(name_count) = container
        .children
        .len()
        .checked_sub(first_name_index)
        .and_then(|available| names.name_count(available))
    else {
        return;
    };

    for driver in container
        .children
        .iter()
        .skip(first_name_index + name_count)
    {
        collect_inferred_extract_function_params(
            semantic,
            driver,
            false,
            explicit_params,
            bound_params,
            params,
        );
    }

    let mut body_bound_params = bound_params.to_vec();
    for name in container
        .children
        .iter()
        .skip(first_name_index)
        .take(name_count)
    {
        extend_with_pattern(semantic, &mut body_bound_params, name);
    }

    collect_body(
        semantic,
        view,
        body,
        explicit_params,
        &body_bound_params,
        params,
    );
}

/// Collects free variables across a binder that names one value ahead of the
/// collection it walks, as Janet's `each` does.
#[allow(clippy::too_many_arguments)]
fn collect_single_name_scope(
    semantic: ExtractFunctionSemantic,
    view: &ExpressionView,
    name_path: RelativeNodePath,
    body: BodyShape,
    explicit_params: &[String],
    bound_params: &[String],
    params: &mut crate::extract_function::domain::inference::InferenceOutput,
) {
    let Some(name) = resolve_relative(view, name_path) else {
        return;
    };
    let BodyShape::ChildrenFrom(body_start) = body else {
        return;
    };

    for driver in view
        .children
        .iter()
        .take(body_start)
        .skip(name_path.child() + 1)
    {
        collect_inferred_extract_function_params(
            semantic,
            driver,
            false,
            explicit_params,
            bound_params,
            params,
        );
    }

    let mut body_bound_params = bound_params.to_vec();
    extend_with_pattern(semantic, &mut body_bound_params, name);
    collect_body(
        semantic,
        view,
        body,
        explicit_params,
        &body_bound_params,
        params,
    );
}

#[allow(clippy::too_many_arguments)]
fn collect_parameter_scope(
    semantic: ExtractFunctionSemantic,
    view: &ExpressionView,
    name: Option<RelativeNodePath>,
    parameters: ParameterShape,
    body: BodyShape,
    explicit_params: &[String],
    bound_params: &[String],
    params: &mut crate::extract_function::domain::inference::InferenceOutput,
) {
    let Some(parameter_names) = parameter_names_at(semantic, view, parameters) else {
        return;
    };
    let mut body_bound_params = extend_extract_function_bound_params(
        semantic,
        bound_params,
        parameter_names.iter().map(String::as_str),
    );

    if let Some(name) = name {
        let Some(name) = resolve_relative(view, name) else {
            return;
        };
        extend_with_pattern(semantic, &mut body_bound_params, name);
    }

    collect_body(
        semantic,
        view,
        body,
        explicit_params,
        &body_bound_params,
        params,
    );
}

#[allow(clippy::too_many_arguments)]
fn collect_parameter_clauses(
    semantic: ExtractFunctionSemantic,
    view: &ExpressionView,
    name: Option<RelativeNodePath>,
    first_clause_index: usize,
    parameters: ParameterShape,
    body: BodyShape,
    explicit_params: &[String],
    bound_params: &[String],
    params: &mut crate::extract_function::domain::inference::InferenceOutput,
) {
    let BodyShape::ClauseChildrenFrom {
        first_clause_index: body_first_clause_index,
        body_child_index,
    } = body
    else {
        return;
    };
    if first_clause_index != body_first_clause_index {
        return;
    }

    let name = name.and_then(|path| resolve_relative(view, path));
    for clause in view.children.iter().skip(first_clause_index) {
        let Some(parameter_names) = parameter_names_at(semantic, clause, parameters) else {
            return;
        };
        let mut clause_bound_params = extend_extract_function_bound_params(
            semantic,
            bound_params,
            parameter_names.iter().map(String::as_str),
        );
        if let Some(name) = name {
            extend_with_pattern(semantic, &mut clause_bound_params, name);
        }

        for child in clause.children.iter().skip(body_child_index) {
            collect_inferred_extract_function_params(
                semantic,
                child,
                false,
                explicit_params,
                &clause_bound_params,
                params,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_definition(
    semantic: ExtractFunctionSemantic,
    view: &ExpressionView,
    definition: DefinitionShape,
    explicit_params: &[String],
    bound_params: &[String],
    params: &mut crate::extract_function::domain::inference::InferenceOutput,
) {
    let mut body_bound_params = bound_params.to_vec();
    if let Some(name) = definition.name() {
        let Some(name) = resolve_relative(view, name) else {
            return;
        };
        extend_with_pattern(semantic, &mut body_bound_params, name);
    }
    if let Some(parameters) = definition.parameters() {
        let Some(names) = parameter_names_at(semantic, view, parameters) else {
            return;
        };
        extend_with_names(semantic, &mut body_bound_params, &names);
    }

    collect_body(
        semantic,
        view,
        definition.body(),
        explicit_params,
        &body_bound_params,
        params,
    );
}

fn collect_body(
    semantic: ExtractFunctionSemantic,
    view: &ExpressionView,
    body: BodyShape,
    explicit_params: &[String],
    bound_params: &[String],
    params: &mut crate::extract_function::domain::inference::InferenceOutput,
) {
    let first_body_index = match body {
        BodyShape::ChildrenFrom(index) => index,
        BodyShape::ChildrenAfter(path) => path.child() + 1,
        BodyShape::ClauseChildrenFrom { .. } => return,
    };

    for child in view.children.iter().skip(first_body_index) {
        collect_inferred_extract_function_params(
            semantic,
            child,
            false,
            explicit_params,
            bound_params,
            params,
        );
    }
}

fn parameter_names_at(
    semantic: ExtractFunctionSemantic,
    view: &ExpressionView,
    parameters: ParameterShape,
) -> Option<Vec<String>> {
    let parameter_form = resolve_relative(view, parameters.container())?;
    let first_parameter_index = parameters.first_parameter_index();
    if first_parameter_index > parameter_form.children.len() {
        return None;
    }

    let mut parameter_form = parameter_form.clone();
    parameter_form.children.drain(..first_parameter_index);
    Some(parameter_names(semantic, &parameter_form))
}

fn extend_with_pattern(
    semantic: ExtractFunctionSemantic,
    bound_params: &mut Vec<String>,
    pattern: &ExpressionView,
) {
    let names = extract_function_pattern_names(semantic, pattern);
    extend_with_names(semantic, bound_params, &names);
}

fn extend_with_names(
    semantic: ExtractFunctionSemantic,
    bound_params: &mut Vec<String>,
    names: &[String],
) {
    for name in names {
        push_extract_function_bound_param(semantic, bound_params, name);
    }
}

fn resolve_relative(view: &ExpressionView, path: RelativeNodePath) -> Option<&ExpressionView> {
    let child = view.children.get(path.child())?;
    path.grandchild()
        .map_or(Some(child), |grandchild| child.children.get(grandchild))
}
