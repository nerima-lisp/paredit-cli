//! Use-case helpers for renaming callable definitions and transforming call sites.

mod at;
mod binding;
mod call_identity;
mod function;
mod macrolet;
mod reader;
mod replace_call;
mod selection;
mod symbol_macro;
#[cfg(test)]
mod tests;
mod types;
mod unwrap;
mod wrap;

use paredit_core_edit::DocumentRefusal;
use paredit_core_semantics::semantics::NodeKey;
use paredit_core_semantics::semantics::binding::{
    BindingKind, ReferenceClassification, ReferenceNamespace, build_binding_table,
};

use crate::error::{RenameError, RenameResult};

use paredit_core_edit::mutation_safety::ReaderConditionalSafetyError;
use paredit_core_syntax::sexpr::SyntaxTree;

use binding::binding_rename_parts;
use selection::{apply_byte_span_edits, collect_symbol_atom_spans, select_rename_target};

pub type RenameReaderSafetyError = ReaderConditionalSafetyError;

pub use crate::rename_types::domain::{
    FunctionCallScope, ReplaceFunctionCallsScope, UnwrapFunctionCallsScope, WrapFunctionCallsScope,
};

pub use at::supports_rename_at_dialect;
pub use at::{RenameAtError, RenameAtNamespace, RenameAtPlan, RenameAtRequest, plan_rename_at};
pub use function::{collect_callable_definition_renames, collect_function_call_head_renames};
pub use macrolet::{
    collect_local_function_binding_renames, collect_local_function_call_head_renames,
    collect_macrolet_binding_renames, collect_macrolet_call_head_renames,
};
pub use replace_call::{
    ReplaceFunctionCallSite, ReplaceFunctionCallsPlan, ReplaceFunctionCallsRequest,
    plan_replace_function_calls,
};
pub use symbol_macro::{
    collect_define_symbol_macro_definition_renames, collect_define_symbol_macro_reference_renames,
};
pub use types::{
    RenameBindingPlan, RenameBindingRequest, RenameFunctionOccurrence, RenameFunctionPlan,
    RenameFunctionRequest, RenameInFormPlan, RenameInFormRequest, RenameLocalFunctionPlan,
    RenameLocalFunctionRequest, RenameMacroletPlan, RenameMacroletRequest, RenameSymbolMacroPlan,
    RenameSymbolMacroRequest, RenameTarget,
};
pub use unwrap::{
    UnwrapFunctionCallSite, UnwrapFunctionCallsPlan, UnwrapFunctionCallsRequest,
    plan_unwrap_function_calls,
};
pub use wrap::{
    WrapFunctionCallSite, WrapFunctionCallsPlan, WrapFunctionCallsRequest, plan_wrap_function_calls,
};

pub fn validate_rename_function_safety(
    request: &RenameFunctionRequest<'_>,
    single_file: bool,
) -> RenameResult<()> {
    validate_rename_function_safety_with_scope(request, single_file, false, &[])
}

fn validate_rename_function_safety_with_scope(
    request: &RenameFunctionRequest<'_>,
    single_file: bool,
    resolved_local_functions: bool,
    resolved_macro_occurrences: &[paredit_core_syntax::sexpr::ByteSpan],
) -> RenameResult<()> {
    let tree = SyntaxTree::parse_with_dialect(request.input, request.dialect)
        .map_err(|source| DocumentRefusal::InputParseFailed { source })?;
    if request.dialect == paredit_core_syntax::dialect::Dialect::CommonLisp {
        use paredit_core_syntax::common_lisp::{
            common_lisp_symbol_reference_eq, has_common_lisp_package_qualifier,
        };
        let root = tree.root_view();
        let definitions = collect_callable_definition_renames(
            &tree,
            request.dialect,
            &request.from,
            &request.to,
        )?;
        let calls =
            collect_function_call_head_renames(&tree, request.dialect, &request.from, &request.to)?;
        let mut pending_readers = vec![(&root, false)];
        let mut read_eval_present = false;
        let mut indirect_function_reference = false;
        let mut quoted_target = false;
        while let Some((view, inside_quote)) = pending_readers.pop() {
            let inside_quote = inside_quote
                || view
                    .reader_prefixes
                    .contains(&paredit_core_syntax::sexpr::ReaderPrefix::Quote)
                || view
                    .reader_prefixes
                    .contains(&paredit_core_syntax::sexpr::ReaderPrefix::Quasiquote)
                || matches!(
                    reader::explicit_reader_form_kind(view).as_deref(),
                    Some("quote" | "quasiquote")
                );
            if inside_quote {
                quoted_target |= reader::atom_symbol_text(view).is_some_and(|name| {
                    !name.starts_with("#:")
                        && common_lisp_symbol_reference_eq(name, request.from.as_str())
                });
            }
            read_eval_present |= view
                .reader_prefixes
                .contains(&paredit_core_syntax::sexpr::ReaderPrefix::ReadEval);
            indirect_function_reference |= paredit_core_syntax::view_query::list_head(view)
                .is_some_and(|head| {
                    let head =
                        paredit_core_syntax::common_lisp::normalize_common_lisp_operator_head(head);
                    ["funcall", "apply", "symbol-function", "fdefinition"]
                        .iter()
                        .any(|name| head.eq_ignore_ascii_case(name))
                });
            pending_readers.extend(view.children.iter().map(|child| (child, inside_quote)));
        }
        let mut pending_slots = vec![&root];
        let mut slot_occurrence = false;
        let mut ambiguous_occurrence = false;
        let mut generated_function = false;
        while let Some(view) = pending_slots.pop() {
            if reader::apply_reader_prefix_context(view, 0).is_none()
                || reader::explicit_reader_form_kind(view).as_deref() == Some("quote")
            {
                continue;
            }
            pending_slots.extend(&view.children);
            let Some(head) = paredit_core_syntax::view_query::list_head(view) else {
                continue;
            };
            let head = paredit_core_syntax::common_lisp::normalize_common_lisp_operator_head(head);
            let contains_call = |part: &paredit_core_syntax::sexpr::ExpressionView| {
                calls.iter().any(|call| {
                    part.span.start() <= call.span.start() && call.span.end() <= part.span.end()
                }) || resolved_macro_occurrences
                    .iter()
                    .any(|span| part.span.start() <= span.start() && span.end() <= part.span.end())
            };
            if ["handler-case", "restart-case"]
                .iter()
                .any(|name| head.eq_ignore_ascii_case(name))
            {
                ambiguous_occurrence |= view
                    .children
                    .iter()
                    .skip(2)
                    .any(|clause| clause.children.first().is_some_and(contains_call));
            }
            let slots: &[paredit_core_syntax::sexpr::ExpressionView] =
                if head.eq_ignore_ascii_case("defclass") {
                    view.children
                        .get(3)
                        .map_or(&[], |slots| slots.children.as_slice())
                } else if head.eq_ignore_ascii_case("defstruct") {
                    view.children.get(2..).unwrap_or(&[])
                } else {
                    &[]
                };
            let is_struct = head.eq_ignore_ascii_case("defstruct");
            if is_struct {
                let nested_options = view
                    .children
                    .get(1)
                    .into_iter()
                    .flat_map(|name| name.children.iter().skip(1));
                let options = nested_options
                    .chain(view.children.iter().skip(2))
                    .filter(|option| is_struct_option(option))
                    .collect::<Vec<_>>();
                generated_function |= options
                    .iter()
                    .any(|option| struct_option_defines_function(option, request.from.as_str()))
                    || struct_default_function_matches(view, &options, request.from.as_str());
            } else if head.eq_ignore_ascii_case("defclass") {
                generated_function |= slots.iter().any(|slot| {
                    slot.children.windows(2).any(|pair| {
                        paredit_core_syntax::view_query::atom_text(&pair[0]).is_some_and(|key| {
                            [":accessor", ":reader", ":writer"]
                                .iter()
                                .any(|name| key.eq_ignore_ascii_case(name))
                        }) && function_name_matches(&pair[1], request.from.as_str())
                    })
                });
            }
            slot_occurrence |= slots
                .iter()
                .any(|slot| (!is_struct || !is_struct_option(slot)) && contains_call(slot));
        }
        let qualified = definitions.iter().chain(&calls).any(|occurrence| {
            has_common_lisp_package_qualifier(occurrence.span.slice(request.input))
        }) || resolved_macro_occurrences
            .iter()
            .any(|span| has_common_lisp_package_qualifier(span.slice(request.input)));
        let table = build_binding_table(request.dialect, &root, request.input);
        let mut local_setf_binding = false;
        let mut matching_type_definition = false;
        let mut pending = vec![(&root, 0_usize, false)];
        while let Some((view, depth, in_macro_expander)) = pending.pop() {
            let Some(depth) = reader::apply_reader_prefix_context(view, depth) else {
                continue;
            };
            if depth == 0
                && view
                    .reader_prefixes
                    .contains(&paredit_core_syntax::sexpr::ReaderPrefix::HashLiteral)
            {
                continue;
            }
            let explicit = reader::explicit_reader_form_kind(view);
            let child_depth = match explicit.as_deref() {
                Some("quote") => continue,
                Some("quasiquote") => depth.saturating_add(1),
                Some("unquote" | "unquote-splicing") if depth > 0 => depth - 1,
                _ => depth,
            };
            if depth == 0 || in_macro_expander {
                if let Some(head) = paredit_core_syntax::view_query::list_head(view) {
                    let head =
                        paredit_core_syntax::common_lisp::normalize_common_lisp_operator_head(head);
                    if ["deftype", "define-condition", "defclass", "defstruct"]
                        .iter()
                        .any(|name| head.eq_ignore_ascii_case(name))
                    {
                        let type_name = view.children.get(1).and_then(|name| {
                            reader::atom_symbol_text(name).or_else(|| {
                                name.children.first().and_then(reader::atom_symbol_text)
                            })
                        });
                        matching_type_definition |= type_name.is_some_and(|name| {
                            !name.starts_with("#:")
                                && common_lisp_symbol_reference_eq(name, request.from.as_str())
                        });
                    }
                    if paredit_core_semantics::callable_scope::common_lisp_local_callable_form(
                        request.dialect,
                        head,
                    )
                    .is_some_and(|form| !form.is_macro())
                    {
                        local_setf_binding |=
                            paredit_core_semantics::callable_scope::local_callable_names(view)
                                .iter()
                                .any(|name| {
                                    common_lisp_symbol_reference_eq(name, request.from.as_str())
                                });
                    }
                }
            }
            let macro_body = paredit_core_syntax::view_query::list_head(view)
                .filter(|head| {
                    paredit_core_syntax::definition::is_macro_expander_definition(
                        request.dialect,
                        head,
                    )
                })
                .and_then(|head| {
                    paredit_core_syntax::definition::definition_shape(request.dialect, view, head)
                })
                .map(|shape| shape.body_range());
            pending.extend(view.children.iter().enumerate().map(|(index, child)| {
                (
                    child,
                    child_depth,
                    in_macro_expander
                        || macro_body.is_some_and(|range| range.contains_child(index)),
                )
            }));
        }
        let conflicting_binding = table.bindings().any(|(_, binding)| {
            common_lisp_symbol_reference_eq(binding.name().as_str(), request.from.as_str())
                && match binding.kind() {
                    BindingKind::Function => {
                        !resolved_local_functions
                            && binding.scope()
                                != paredit_core_semantics::semantics::binding::ScopeId::FILE
                    }
                    BindingKind::Variable | BindingKind::Slot | BindingKind::SymbolMacro => {
                        calls
                            .iter()
                            .any(|occurrence| occurrence.span == binding.definition())
                            || resolved_macro_occurrences.contains(&binding.definition())
                    }
                    BindingKind::Macro => false,
                }
        });
        let plain_definitions = !definitions.is_empty()
            && definitions.iter().all(|definition| {
                root.children.iter().any(|form| {
                    form.reader_prefixes.is_empty()
                        && paredit_core_syntax::view_query::list_head(form).is_some_and(|head| {
                            paredit_core_syntax::common_lisp::normalize_common_lisp_operator_head(
                                head,
                            )
                            .eq_ignore_ascii_case("defun")
                        })
                        && form.span.start() <= definition.span.start()
                        && definition.span.end() <= form.span.end()
                })
            });
        let safe_top_level_calls = single_file
            && plain_definitions
            && !indirect_function_reference
            && !quoted_target
            && !calls.is_empty()
            && calls.iter().all(|call| {
                root.children.iter().any(|form| {
                    form.reader_prefixes.is_empty()
                        && paredit_core_syntax::view_query::list_head(form).is_some()
                        && form.children.first().and_then(reader::atom_symbol_span)
                            == Some(call.span)
                })
            });
        if qualified
            || conflicting_binding
            || (local_setf_binding && !resolved_local_functions)
            || slot_occurrence
            || ambiguous_occurrence
            || generated_function
            || (matching_type_definition && !safe_top_level_calls)
            || read_eval_present
        {
            return Err(crate::error::RenameError::UnsafeFunctionRename);
        }
    }
    Ok(())
}

fn function_name_matches(view: &paredit_core_syntax::sexpr::ExpressionView, name: &str) -> bool {
    let atom = paredit_core_syntax::view_query::atom_text(view).or_else(|| {
        paredit_core_syntax::view_query::list_head(view)
            .filter(|head| head.eq_ignore_ascii_case("setf"))
            .and_then(|_| view.children.get(1))
            .and_then(paredit_core_syntax::view_query::atom_text)
    });
    atom.is_some_and(|atom| {
        !atom.starts_with("#:")
            && paredit_core_syntax::common_lisp::common_lisp_symbol_reference_eq(atom, name)
    })
}

fn is_struct_option(view: &paredit_core_syntax::sexpr::ExpressionView) -> bool {
    paredit_core_syntax::view_query::list_head(view).is_some_and(|head| {
        [
            ":constructor",
            ":predicate",
            ":copier",
            ":conc-name",
            ":include",
            ":print-function",
            ":print-object",
            ":type",
            ":named",
            ":initial-offset",
        ]
        .iter()
        .any(|option| head.eq_ignore_ascii_case(option))
    })
}

fn struct_option_defines_function(
    view: &paredit_core_syntax::sexpr::ExpressionView,
    name: &str,
) -> bool {
    paredit_core_syntax::view_query::list_head(view).is_some_and(|head| {
        [":constructor", ":predicate", ":copier"]
            .iter()
            .any(|option| head.eq_ignore_ascii_case(option))
            && view
                .children
                .get(1)
                .is_some_and(|child| function_name_matches(child, name))
    })
}

fn struct_default_function_matches(
    view: &paredit_core_syntax::sexpr::ExpressionView,
    options: &[&paredit_core_syntax::sexpr::ExpressionView],
    name: &str,
) -> bool {
    let Some(struct_name) = view.children.get(1).and_then(|child| {
        paredit_core_syntax::view_query::atom_text(child).or_else(|| {
            child
                .children
                .first()
                .and_then(paredit_core_syntax::view_query::atom_text)
        })
    }) else {
        return false;
    };
    let struct_name =
        paredit_core_syntax::common_lisp::common_lisp_symbol_reference_needle(struct_name);
    let target_name = paredit_core_syntax::common_lisp::common_lisp_symbol_reference_needle(name);
    for (option_name, generated) in [
        (":constructor", format!("MAKE-{struct_name}")),
        (":predicate", format!("{struct_name}-P")),
        (":copier", format!("COPY-{struct_name}")),
    ] {
        let overridden = options.iter().any(|option| {
            paredit_core_syntax::view_query::list_head(option)
                .is_some_and(|head| head.eq_ignore_ascii_case(option_name))
                && option.children.get(1).is_some()
        });
        if !overridden && generated == target_name {
            return true;
        }
    }
    let prefix = options
        .iter()
        .find_map(|option| {
            paredit_core_syntax::view_query::list_head(option)
                .filter(|head| head.eq_ignore_ascii_case(":conc-name"))
                .map(|_| {
                    option
                        .children
                        .get(1)
                        .and_then(paredit_core_syntax::view_query::atom_text)
                        .filter(|value| {
                            !paredit_core_syntax::common_lisp::common_lisp_symbol_reference_eq(
                                value, "nil",
                            )
                        })
                        .map(paredit_core_syntax::common_lisp::common_lisp_symbol_reference_needle)
                        .unwrap_or_default()
                })
        })
        .unwrap_or_else(|| format!("{struct_name}-"));
    view.children
        .iter()
        .skip(2)
        .filter(|slot| !is_struct_option(slot))
        .any(|slot| {
            let name_text = paredit_core_syntax::view_query::atom_text(slot).or_else(|| {
                slot.children
                    .first()
                    .and_then(paredit_core_syntax::view_query::atom_text)
            });
            name_text.is_some_and(|slot_name| {
                format!(
                    "{prefix}{}",
                    paredit_core_syntax::common_lisp::common_lisp_symbol_reference_needle(
                        slot_name
                    )
                ) == target_name
            })
        })
}

pub fn plan_rename_function(
    request: RenameFunctionRequest<'_>,
) -> RenameResult<RenameFunctionPlan> {
    let tree = SyntaxTree::parse_with_dialect(request.input, request.dialect)
        .map_err(|source| DocumentRefusal::InputParseFailed { source })?;
    let definitions =
        collect_callable_definition_renames(&tree, request.dialect, &request.from, &request.to)?;
    let calls =
        collect_function_call_head_renames(&tree, request.dialect, &request.from, &request.to)?;
    let edits = definitions
        .iter()
        .chain(calls.iter())
        .map(|occurrence| (occurrence.span, occurrence.replacement.clone()))
        .collect::<Vec<_>>();
    let rewritten = apply_byte_span_edits(request.input, edits)?;
    SyntaxTree::parse_with_dialect(&rewritten, request.dialect).map_err(|source| {
        DocumentRefusal::OutputNotAnSexprDocument {
            operation: "renamed",
            source,
        }
    })?;

    Ok(RenameFunctionPlan {
        dialect: request.dialect,
        definitions,
        calls,
        changed: rewritten != request.input,
        rewritten,
    })
}

pub fn plan_safe_rename_function(
    request: RenameFunctionRequest<'_>,
    single_file: bool,
) -> RenameResult<RenameFunctionPlan> {
    validate_rename_function_safety(&request, single_file)?;
    plan_rename_function(request)
}

fn plan_resolved_rename_function(
    request: RenameFunctionRequest<'_>,
    resolved_macro_occurrences: &[paredit_core_syntax::sexpr::ByteSpan],
) -> RenameResult<RenameFunctionPlan> {
    validate_rename_function_safety_with_scope(&request, true, true, resolved_macro_occurrences)?;
    plan_rename_function(request)
}

pub fn plan_rename_macrolet(
    request: RenameMacroletRequest<'_>,
) -> RenameResult<RenameMacroletPlan> {
    let tree = SyntaxTree::parse_with_dialect(request.input, request.dialect)
        .map_err(|source| DocumentRefusal::InputParseFailed { source })?;
    let definitions =
        collect_macrolet_binding_renames(&tree, request.dialect, &request.from, &request.to)?;
    let calls =
        collect_macrolet_call_head_renames(&tree, request.dialect, &request.from, &request.to)?;
    let edits = definitions
        .iter()
        .chain(calls.iter())
        .map(|occurrence| (occurrence.span, occurrence.replacement.clone()))
        .collect::<Vec<_>>();
    let rewritten = apply_byte_span_edits(request.input, edits)?;
    SyntaxTree::parse_with_dialect(&rewritten, request.dialect).map_err(|source| {
        DocumentRefusal::OutputNotAnSexprDocument {
            operation: "renamed",
            source,
        }
    })?;

    Ok(RenameMacroletPlan {
        dialect: request.dialect,
        definitions,
        calls,
        changed: rewritten != request.input,
        rewritten,
    })
}

pub fn plan_rename_symbol_macro(
    request: RenameSymbolMacroRequest<'_>,
) -> RenameResult<RenameSymbolMacroPlan> {
    let tree = SyntaxTree::parse_with_dialect(request.input, request.dialect)
        .map_err(|source| DocumentRefusal::InputParseFailed { source })?;
    let definitions = collect_define_symbol_macro_definition_renames(
        &tree,
        request.dialect,
        &request.from,
        &request.to,
    )?;
    let references = collect_define_symbol_macro_reference_renames(
        &tree,
        request.dialect,
        &request.from,
        &request.to,
    )?;
    let edits = definitions
        .iter()
        .chain(references.iter())
        .map(|occurrence| (occurrence.span, occurrence.replacement.clone()))
        .collect::<Vec<_>>();
    let rewritten = apply_byte_span_edits(request.input, edits)?;
    SyntaxTree::parse_with_dialect(&rewritten, request.dialect).map_err(|source| {
        DocumentRefusal::OutputNotAnSexprDocument {
            operation: "renamed",
            source,
        }
    })?;

    Ok(RenameSymbolMacroPlan {
        dialect: request.dialect,
        definitions,
        references,
        changed: rewritten != request.input,
        rewritten,
    })
}

pub fn plan_rename_local_function(
    request: RenameLocalFunctionRequest<'_>,
) -> RenameResult<RenameLocalFunctionPlan> {
    let tree = SyntaxTree::parse_with_dialect(request.input, request.dialect)
        .map_err(|source| DocumentRefusal::InputParseFailed { source })?;
    let definitions =
        collect_local_function_binding_renames(&tree, request.dialect, &request.from, &request.to)?;
    let calls = collect_local_function_call_head_renames(
        &tree,
        request.dialect,
        &request.from,
        &request.to,
    )?;
    let edits = definitions
        .iter()
        .chain(calls.iter())
        .map(|occurrence| (occurrence.span, occurrence.replacement.clone()))
        .collect::<Vec<_>>();
    let rewritten = apply_byte_span_edits(request.input, edits)?;
    SyntaxTree::parse_with_dialect(&rewritten, request.dialect).map_err(|source| {
        DocumentRefusal::OutputNotAnSexprDocument {
            operation: "renamed",
            source,
        }
    })?;

    Ok(RenameLocalFunctionPlan {
        dialect: request.dialect,
        definitions,
        calls,
        changed: rewritten != request.input,
        rewritten,
    })
}

pub fn rename_in_form_occurrences(
    tree: &SyntaxTree,
    target: &RenameTarget,
    from: &paredit_core_syntax::sexpr::SymbolName,
) -> RenameResult<Vec<paredit_core_syntax::sexpr::ByteSpan>> {
    let view = select_rename_target(tree, target)?.view();
    let mut occurrences = Vec::new();
    collect_symbol_atom_spans(&view, from, &mut occurrences);
    occurrences.sort_by_key(|span| span.start());
    Ok(occurrences)
}

pub fn plan_rename_in_form(request: RenameInFormRequest<'_>) -> RenameResult<RenameInFormPlan> {
    let tree = SyntaxTree::parse_with_dialect(request.input, request.dialect)
        .map_err(|source| DocumentRefusal::InputParseFailed { source })?;
    let path = match &request.target {
        RenameTarget::Path(path) => Some(path.clone()),
        RenameTarget::Offset(_) => None,
    };
    let view = select_rename_target(&tree, &request.target)?.view();
    let occurrences = rename_in_form_occurrences(&tree, &request.target, &request.from)?;

    let edits = occurrences
        .iter()
        .map(|span| (*span, request.to.as_str().to_owned()))
        .collect::<Vec<_>>();
    let rewritten = apply_byte_span_edits(request.input, edits)?;
    SyntaxTree::parse_with_dialect(&rewritten, request.dialect).map_err(|source| {
        DocumentRefusal::OutputNotAnSexprDocument {
            operation: "renamed",
            source,
        }
    })?;

    Ok(RenameInFormPlan {
        dialect: request.dialect,
        path,
        scope_span: view.span,
        from: request.from,
        to: request.to,
        occurrences,
        changed: rewritten != request.input,
        rewritten,
    })
}

pub fn plan_rename_binding(request: RenameBindingRequest<'_>) -> RenameResult<RenameBindingPlan> {
    let semantic = request
        .dialect
        .verify_rename_binding()
        .map_err(|source| RenameError::BindingRenameUnsupportedDialect { source })?;
    let tree = SyntaxTree::parse_with_dialect(request.input, request.dialect)
        .map_err(|source| DocumentRefusal::InputParseFailed { source })?;
    let path = match &request.target {
        RenameTarget::Path(path) => Some(path.clone()),
        RenameTarget::Offset(_) => None,
    };
    let view = select_rename_target(&tree, &request.target)?.view();
    let form = selection::list_head(&view)
        .ok_or(crate::error::BindingSelectionError::UnsupportedForm)?
        .to_owned();
    let table = build_binding_table(request.dialect, &tree.root_view(), request.input);
    let has_loop = request.dialect == paredit_core_syntax::dialect::Dialect::CommonLisp
        && table.classifications().any(|(key, class)| {
            let span = key.span();
            view.span.start() <= span.start()
                && span.end() <= view.span.end()
                && matches!(
                    class,
                    ReferenceClassification::Free {
                        namespace: ReferenceNamespace::Function
                    }
                )
                && paredit_core_syntax::common_lisp::common_lisp_operator_head_eq(
                    span.slice(request.input),
                    "loop",
                )
        });
    if has_loop {
        let mut parts = binding_rename_parts(semantic, &view, &request.from, request.input)?;
        if !semantic.identifiers_equal(request.from.as_str(), request.to.as_str()) {
            let own = table
                .bindings()
                .find(|(_, binding)| binding.definition() == parts.binding_span);
            let conflicts = table.bindings().any(|(id, binding)| {
                own.is_none_or(|(own_id, _)| id != own_id)
                    && view.span.start() <= binding.definition().start()
                    && binding.definition().end() <= view.span.end()
                    && semantic.identifiers_equal(binding.name().as_str(), request.to.as_str())
            });
            let captures = table.classifications().any(|(key, class)| {
                let span = key.span();
                view.span.start() <= span.start()
                    && span.end() <= view.span.end()
                    && !own
                        .and_then(|(_, binding)| binding.init_form())
                        .is_some_and(|init| {
                            init.start() <= span.start() && span.end() <= init.end()
                        })
                    && semantic.identifiers_equal(span.slice(request.input), request.to.as_str())
                    && matches!(
                        class,
                        ReferenceClassification::Free {
                            namespace: ReferenceNamespace::Value | ReferenceNamespace::Unified
                        } | ReferenceClassification::Resolved {
                            namespace: ReferenceNamespace::Value | ReferenceNamespace::Unified,
                            ..
                        }
                    )
            });
            if conflicts || captures {
                return Err(crate::error::BindingSelectionError::NameCapture.into());
            }
        }
        parts.reference_spans.retain(|span| {
            !matches!(
                table.classify(NodeKey::atom(*span)),
                ReferenceClassification::NonEvaluated
            )
        });
        if parts
            .reference_spans
            .iter()
            .any(|span| qualified_reference(request.dialect, span.slice(request.input)))
        {
            return Err(crate::error::BindingSelectionError::NameCapture.into());
        }
        let mut edits = Vec::with_capacity(parts.reference_spans.len() + 1);
        edits.push((
            parts.binding_edit.span,
            parts.binding_edit.replacement(request.input, &request.to),
        ));
        edits.extend(
            parts
                .reference_spans
                .iter()
                .map(|span| (*span, request.to.as_str().to_owned())),
        );
        let rewritten = apply_byte_span_edits(request.input, edits)?;
        SyntaxTree::parse_with_dialect(&rewritten, request.dialect).map_err(|source| {
            DocumentRefusal::OutputNotAnSexprDocument {
                operation: "renamed",
                source,
            }
        })?;
        return Ok(RenameBindingPlan {
            dialect: request.dialect,
            path,
            form: parts.form,
            form_span: parts.form_span,
            binding_span: parts.binding_span,
            from: request.from,
            to: request.to,
            references: parts.reference_spans,
            shadowed_scope_count: parts.shadowed_scope_count,
            changed: rewritten != request.input,
            rewritten,
        });
    }
    let matches_from = |name: &str| {
        if request.dialect == paredit_core_syntax::dialect::Dialect::CommonLisp {
            paredit_core_syntax::common_lisp::common_lisp_symbol_reference_eq(
                name,
                request.from.as_str(),
            )
        } else {
            semantic.identifiers_equal(name, request.from.as_str())
        }
    };
    let all_candidates: Vec<_> = table
        .bindings()
        .filter(|(_, binding)| {
            matches!(
                binding.kind(),
                BindingKind::Variable | BindingKind::SymbolMacro | BindingKind::Slot
            ) && view.span.start() <= binding.definition().start()
                && binding.definition().end() <= view.span.end()
                && matches_from(binding.name().as_str())
        })
        .collect();
    let candidates: Vec<_> = all_candidates
        .iter()
        .copied()
        .filter(|(_, binding)| table.scope(binding.scope()).opener() == Some(view.span))
        .collect();
    let candidates = if candidates.is_empty() {
        all_candidates
            .iter()
            .copied()
            .filter(|(_, binding)| {
                !all_candidates.iter().any(|(_, outer)| {
                    outer.scope() != binding.scope()
                        && table.is_within(binding.scope(), outer.scope())
                })
            })
            .collect()
    } else {
        candidates
    };
    let (id, binding) = match candidates.as_slice() {
        [] => {
            return Err(crate::error::BindingSelectionError::NotFound {
                from: request.from.as_str().to_owned(),
                form,
            }
            .into());
        }
        [(id, binding)] => (*id, *binding),
        _ => {
            let location = match request
                .dialect
                .common_lisp_binding_refactor_form_for_head(&form)
            {
                Some(paredit_core_syntax::common_lisp::CommonLispBindingRefactorForm::Clause) => {
                    "clauses"
                }
                Some(paredit_core_syntax::common_lisp::CommonLispBindingRefactorForm::Handler(
                    _,
                )) => "handler functions",
                Some(
                    paredit_core_syntax::common_lisp::CommonLispBindingRefactorForm::LocalCallable(
                        _,
                    ),
                ) => "local callable lambda lists",
                Some(paredit_core_syntax::common_lisp::CommonLispBindingRefactorForm::Slot(_)) => {
                    "specs"
                }
                _ => "bindings",
            };
            return Err(crate::error::BindingSelectionError::Ambiguous {
                from: request.from.as_str().to_owned(),
                form,
                location: location.to_owned(),
            }
            .into());
        }
    };
    if !semantic.identifiers_equal(request.from.as_str(), request.to.as_str()) {
        let conflicts = table.bindings().any(|(other_id, other)| {
            other_id != id
                && view.span.start() <= other.definition().start()
                && other.definition().end() <= view.span.end()
                && semantic.identifiers_equal(other.name().as_str(), request.to.as_str())
        });
        let captures = table.classifications().any(|(key, class)| {
            let span = key.span();
            view.span.start() <= span.start()
                && span.end() <= view.span.end()
                && !binding
                    .init_form()
                    .is_some_and(|init| init.start() <= span.start() && span.end() <= init.end())
                && semantic.identifiers_equal(span.slice(request.input), request.to.as_str())
                && matches!(
                    class,
                    ReferenceClassification::Free {
                        namespace: ReferenceNamespace::Value | ReferenceNamespace::Unified
                    } | ReferenceClassification::Resolved {
                        namespace: ReferenceNamespace::Value | ReferenceNamespace::Unified,
                        ..
                    }
                )
        });
        if conflicts || captures {
            return Err(crate::error::BindingSelectionError::NameCapture.into());
        }
    }
    let binding_span = binding.definition();
    let mut references = binding.references().to_vec();
    references.extend(
        table
            .classifications()
            .filter_map(|(key, class)| match class {
                ReferenceClassification::Resolved { binding, .. }
                | ReferenceClassification::Declaration { binding, .. }
                    if binding == id =>
                {
                    Some(key.span())
                }
                _ => None,
            }),
    );
    references.sort_by_key(|span| span.start());
    references.dedup();
    references.retain(|span| {
        !matches!(
            table.classify(NodeKey::atom(*span)),
            ReferenceClassification::NonEvaluated
        )
    });
    if references
        .iter()
        .any(|span| qualified_reference(request.dialect, span.slice(request.input)))
    {
        return Err(crate::error::BindingSelectionError::NameCapture.into());
    }
    let shadowed_scope_count = table
        .bindings()
        .filter(|(other_id, other)| {
            *other_id != id
                && view.span.start() <= other.definition().start()
                && other.definition().end() <= view.span.end()
                && matches_from(other.name().as_str())
        })
        .count();
    let mut edits = Vec::with_capacity(references.len() + 1);
    let bare_slot = binding.kind() == BindingKind::Slot
        && view
            .children
            .get(1)
            .is_some_and(|specs| specs.children.iter().any(|spec| spec.span == binding_span));
    let clojure_edit = (request.dialect == paredit_core_syntax::dialect::Dialect::Clojure)
        .then(|| view.children.get(1))
        .flatten()
        .and_then(|pattern| {
            binding::binding_pattern_name_spans(pattern, request.input)
                .into_iter()
                .find(|item| item.name_span == binding_span)
        })
        .map(|item| {
            (
                item.binding_edit.span,
                item.binding_edit.replacement(request.input, &request.to),
            )
        });
    let binding_edit = clojure_edit.unwrap_or_else(|| {
        let replacement = if bare_slot {
            format!(
                "({} {})",
                request.to.as_str(),
                binding_span.slice(request.input)
            )
        } else {
            request.to.as_str().to_owned()
        };
        (binding_span, replacement)
    });
    edits.push(binding_edit);
    edits.extend(
        references
            .iter()
            .map(|span| (*span, request.to.as_str().to_owned())),
    );
    let rewritten = apply_byte_span_edits(request.input, edits)?;
    SyntaxTree::parse_with_dialect(&rewritten, request.dialect).map_err(|source| {
        DocumentRefusal::OutputNotAnSexprDocument {
            operation: "renamed",
            source,
        }
    })?;

    Ok(RenameBindingPlan {
        dialect: request.dialect,
        path,
        form,
        form_span: view.span,
        binding_span,
        from: request.from,
        to: request.to,
        references,
        shadowed_scope_count,
        changed: rewritten != request.input,
        rewritten,
    })
}

fn qualified_reference(dialect: paredit_core_syntax::dialect::Dialect, name: &str) -> bool {
    if dialect == paredit_core_syntax::dialect::Dialect::CommonLisp {
        name.starts_with("#:")
            || paredit_core_syntax::common_lisp::has_common_lisp_package_qualifier(name)
    } else {
        name.contains(':')
    }
}
