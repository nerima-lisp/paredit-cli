//! Which forms bind what, and in which scope each subform is evaluated.
//!
//! Every function here mirrors its counterpart in
//! `lexical_scope::traversal::binding_forms`. The dispatch order, the early
//! returns, and above all *where each subform is walked* are taken from there
//! rather than re-derived: a parallel `let` evaluates its values outside the
//! scope it opens, a `let*` inside the progressively extended one, and getting
//! that backwards is exactly the kind of silent divergence the differential
//! test exists to catch.

use crate::lexical_scope::{BoundName, binding_pattern_bound_names};
use paredit_core_syntax::common_lisp::{CommonLispLocalCallableForm, CommonLispOperator};
use paredit_core_syntax::definition::definition_shape;
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::reader::atom_symbol_span;
use paredit_core_syntax::sexpr::{Delimiter, ExpressionKind, ExpressionView, SymbolName};

use super::super::model::{
    BindingKind, OpacityCause, OpacityCauseKind, ReferenceClassification, ScopeId,
};
use super::builder::{Walk, head_text};
use super::lambda_lists::lambda_list_names;
use super::scope_stack::Namespace;

/// One entry of a `((name value) ...)` binding list.
struct BindingGroup<'a> {
    names: Vec<BoundName>,
    value: Option<&'a ExpressionView>,
}

impl Walk<'_> {
    /// Dispatches a list to its binding-form handler, mirroring
    /// `collect_shadow_aware_special_form`. Returns whether it was consumed.
    pub(super) fn binder(&mut self, view: &ExpressionView, scope: ScopeId) -> bool {
        if view.kind != ExpressionKind::List || view.children.len() < 2 {
            return false;
        }

        if self.dialect == Dialect::EmacsLisp {
            return self.emacs_lisp_binder(view, scope);
        }

        if matches!(
            self.dialect,
            Dialect::Clojure
                | Dialect::Hy
                | Dialect::Carp
                | Dialect::Janet
                | Dialect::Fennel
                | Dialect::Lfe
        ) {
            return self.simple_binder(view, scope);
        }

        let Some(head) = head_text(&view.children[0]) else {
            return false;
        };

        // Scheme resolves against its own table. Routing it through the
        // Common Lisp one would recognise `let`, `let*` and `lambda` and
        // nothing else Scheme binds with.
        if matches!(self.dialect, Dialect::Scheme | Dialect::Racket) {
            return self.scheme_binder(view, scope, head);
        }

        let Some(operator) = CommonLispOperator::from_head(head) else {
            return false;
        };

        match operator {
            CommonLispOperator::Loop if self.stack.resolve(head, Namespace::Function).is_none() => {
                self.loop_binding(view, scope, head)
            }
            operator if operator.is_parallel_let_binding() => {
                let kind = if operator == CommonLispOperator::SymbolMacrolet {
                    BindingKind::SymbolMacro
                } else {
                    BindingKind::Variable
                };
                self.let_binding(view, scope, head, kind, false);
                true
            }
            operator if operator.is_sequential_let_binding() => {
                self.let_binding(view, scope, head, BindingKind::Variable, true);
                true
            }
            operator if operator.is_value_binding() => {
                self.value_binding(view, scope, head);
                true
            }
            operator if operator.is_clause_binding() => {
                self.clause_binding(view, scope, head);
                true
            }
            operator if operator.is_handler_bind_binding() => {
                self.handler_bind(view, scope, operator.includes_restart_bind_options());
                true
            }
            operator if operator.is_iteration_binding() => {
                self.iteration_binding(view, scope, head);
                true
            }
            operator if operator.is_do_binding() || operator.is_prog_binding() => {
                self.do_like(view, scope, head, operator.is_sequential_variable_binding());
                true
            }
            operator if operator.is_slot_binding() => {
                self.slot_binding(view, scope, head);
                true
            }
            operator if operator.is_local_callable_binding() => {
                let Some(form) = operator.local_callable_form() else {
                    return false;
                };
                self.local_callable(view, scope, head, form);
                true
            }
            // `(locally (declare ...) body)`: no bindings, and the
            // declaration at index 1 is skipped rather than scanned.
            CommonLispOperator::Locally => {
                if let Some(declaration) = view.children.get(1) {
                    self.record_special_declarations(declaration);
                }
                self.body(&view.children[2..], scope);
                true
            }
            operator if operator.is_lambda_like() => match view.children.get(1) {
                Some(parameter_form) => {
                    self.lambda_scope(parameter_form, &view.children[2..], scope, view, head)
                }
                None => false,
            },
            operator if operator.is_defun_like() => self.definition(view, scope, head, operator),
            operator if operator.is_method_definition() => {
                self.method_definition(view, scope, head)
            }
            _ => false,
        }
    }

    fn loop_binding(&mut self, view: &ExpressionView, scope: ScopeId, head: &str) -> bool {
        let children = &view.children;
        if children.len() < 5 {
            return false;
        }
        let Some(kind) = head_text(&children[1]) else {
            return false;
        };
        let Some(preposition) = head_text(&children[3]) else {
            return false;
        };
        let supported = ((kind.eq_ignore_ascii_case("for") || kind.eq_ignore_ascii_case("as"))
            && ["in", "on", "across"]
                .iter()
                .any(|word| preposition.eq_ignore_ascii_case(word)))
            || (kind.eq_ignore_ascii_case("with") && preposition == "=");
        let clauses = &children[5..];
        if !supported
            || clauses.len() % 2 != 0
            || !clauses.chunks_exact(2).all(|pair| {
                head_text(&pair[0]).is_some_and(|word| {
                    ["collect", "do", "finally", "return", "initially"]
                        .iter()
                        .any(|allowed| word.eq_ignore_ascii_case(allowed))
                })
            })
        {
            return false;
        }
        let Some(names) = common_lisp_loop_names(&children[2]) else {
            return false;
        };
        self.classify_subtree(&children[1], ReferenceClassification::NonEvaluated);
        self.classify_subtree(&children[3], ReferenceClassification::NonEvaluated);
        self.form(&children[4], scope, 0);
        let depth = self.stack.depth();
        let inner = self.builder.open_scope(scope, view.span);
        for name in &names {
            self.declare(
                view,
                inner,
                head,
                name,
                BindingKind::Variable,
                Some(children[4].span),
            );
        }
        for pair in clauses.chunks_exact(2) {
            self.classify_subtree(&pair[0], ReferenceClassification::NonEvaluated);
            self.form(&pair[1], inner, 0);
        }
        self.stack.rewind(depth);
        true
    }

    /// `let`, `let*`, and `symbol-macrolet`.
    ///
    /// The single distinction is `sequential`: `let*` makes each name visible
    /// to the *next* initial-value form, `let` makes none of them visible
    /// until the body. Everything else is shared, which is why they are one
    /// function.
    pub(super) fn let_binding(
        &mut self,
        view: &ExpressionView,
        scope: ScopeId,
        head: &str,
        kind: BindingKind,
        sequential: bool,
    ) {
        let Some(binding_form) = view.children.get(1) else {
            return;
        };
        let Some(groups) = binding_groups(binding_form) else {
            // A shape the shared binding-list parser rejects. It collects no
            // references there, so the table must record nothing either.
            self.mark_opaque(OpacityCause::new(
                OpacityCauseKind::UnreadableBinderList,
                binding_form.span,
            ));
            return;
        };

        let depth = self.stack.depth();
        let inner = self.builder.open_scope(scope, view.span);

        if sequential {
            for group in &groups {
                if let Some(value) = group.value {
                    self.form(value, inner, 0);
                }
                self.declare_group(view, inner, head, group, kind);
            }
        } else {
            for group in &groups {
                if let Some(value) = group.value {
                    // The outer scope: a parallel `let`'s values cannot see
                    // any of the names it is about to bind.
                    self.form(value, scope, 0);
                }
            }
            for group in &groups {
                self.declare_group(view, inner, head, group, kind);
            }
        }

        self.body(&view.children[2..], inner);
        self.stack.rewind(depth);
    }

    /// `destructuring-bind` and `multiple-value-bind`.
    fn value_binding(&mut self, view: &ExpressionView, scope: ScopeId, head: &str) {
        let Some(binding_form) = view.children.get(1) else {
            return;
        };
        let Some(value_form) = view.children.get(2) else {
            return;
        };

        self.form(value_form, scope, 0);

        if binding_form.kind != ExpressionKind::List {
            return;
        }

        let depth = self.stack.depth();
        let inner = self.builder.open_scope(scope, view.span);
        for bound in lambda_list_names(binding_form) {
            self.declare(view, inner, head, &bound, BindingKind::Variable, None);
        }
        self.body(&view.children[3..], inner);
        self.stack.rewind(depth);
    }

    /// `handler-case` and `restart-case`: each clause binds its own condition
    /// variable, and the protected form sees none of them.
    fn clause_binding(&mut self, view: &ExpressionView, scope: ScopeId, head: &str) {
        let Some(protected_form) = view.children.get(1) else {
            return;
        };
        self.form(protected_form, scope, 0);

        for index in 2..view.children.len() {
            let clause = &view.children[index];
            if clause.kind != ExpressionKind::List {
                self.form(clause, scope, 0);
                continue;
            }
            let Some(parameter_form) = clause.children.get(1) else {
                continue;
            };
            if parameter_form.kind != ExpressionKind::List {
                self.body(&clause.children[2..], scope);
                continue;
            }

            let depth = self.stack.depth();
            let inner = self.builder.open_scope(scope, clause.span);
            for bound in lambda_list_names(parameter_form) {
                self.declare(clause, inner, head, &bound, BindingKind::Variable, None);
            }
            self.body(&clause.children[2..], inner);
            self.stack.rewind(depth);
        }
    }

    /// `handler-bind` and `restart-bind` bind nothing lexically: the handler
    /// functions are ordinary values evaluated in the enclosing scope.
    fn handler_bind(&mut self, view: &ExpressionView, scope: ScopeId, restart_options: bool) {
        let Some(binding_form) = view.children.get(1) else {
            return;
        };

        for spec in &binding_form.children {
            if spec.kind != ExpressionKind::List || spec.delimiter != Some(Delimiter::Paren) {
                continue;
            }
            if let Some(function_form) = spec.children.get(1) {
                self.form(function_form, scope, 0);
            }
            if restart_options {
                // `(restart-bind ((name fn :report-function r)) ...)`: the
                // option values are evaluated, the keywords are not.
                let mut index = 2;
                while index + 1 < spec.children.len() {
                    self.form(&spec.children[index + 1], scope, 0);
                    index += 2;
                }
            }
        }

        self.body(&view.children[2..], scope);
    }

    /// `dolist` and `dotimes`: `(dolist (var source result) body...)`.
    fn iteration_binding(&mut self, view: &ExpressionView, scope: ScopeId, head: &str) {
        let Some(binding_form) = view.children.get(1) else {
            return;
        };

        if let Some(source_form) = binding_form.children.get(1) {
            self.form(source_form, scope, 0);
        }

        let Some(bound) = binding_form.children.first().and_then(bare_name) else {
            return;
        };

        let depth = self.stack.depth();
        let inner = self.builder.open_scope(scope, view.span);
        self.declare(view, inner, head, &bound, BindingKind::Variable, None);

        // The result form is evaluated with the loop variable still bound.
        if let Some(result_form) = binding_form.children.get(2) {
            self.form(result_form, inner, 0);
        }
        self.body(&view.children[2..], inner);
        self.stack.rewind(depth);
    }

    /// `do`, `do*`, `prog`, and `prog*`.
    fn do_like(&mut self, view: &ExpressionView, scope: ScopeId, head: &str, sequential: bool) {
        let Some(binding_form) = view.children.get(1) else {
            return;
        };

        let depth = self.stack.depth();
        let inner = self.builder.open_scope(scope, view.span);

        if sequential {
            for spec in &binding_form.children {
                if let Some(init_form) = variable_spec_child(spec, 1) {
                    self.form(init_form, inner, 0);
                }
                self.declare_variable_spec(view, inner, head, spec);
            }
        } else {
            for spec in &binding_form.children {
                if let Some(init_form) = variable_spec_child(spec, 1) {
                    self.form(init_form, scope, 0);
                }
            }
            for spec in &binding_form.children {
                self.declare_variable_spec(view, inner, head, spec);
            }
        }

        // Step forms are evaluated once per iteration with every variable
        // bound, so they belong to the inner scope for both `do` and `do*`.
        for spec in &binding_form.children {
            if let Some(step_form) = variable_spec_child(spec, 2) {
                self.form(step_form, inner, 0);
            }
        }

        self.body(&view.children[2..], inner);
        self.stack.rewind(depth);
    }

    /// `with-slots` and `with-accessors`.
    fn slot_binding(&mut self, view: &ExpressionView, scope: ScopeId, head: &str) {
        let Some(slot_specs) = view.children.get(1) else {
            return;
        };
        let Some(instance_form) = view.children.get(2) else {
            return;
        };

        self.form(instance_form, scope, 0);

        let depth = self.stack.depth();
        let inner = self.builder.open_scope(scope, view.span);
        for spec in &slot_specs.children {
            let Some(bound) = slot_spec_name(spec) else {
                continue;
            };
            self.declare(view, inner, head, &bound, BindingKind::Slot, None);
        }
        self.body(&view.children[3..], inner);
        self.stack.rewind(depth);
    }

    /// `flet`, `labels`, `macrolet`, and `compiler-macrolet`.
    fn local_callable(
        &mut self,
        view: &ExpressionView,
        scope: ScopeId,
        head: &str,
        form: CommonLispLocalCallableForm,
    ) {
        let Some(binding_form) = view.children.get(1) else {
            return;
        };

        let kind = match form {
            CommonLispLocalCallableForm::Flet | CommonLispLocalCallableForm::Labels => {
                BindingKind::Function
            }
            _ => BindingKind::Macro,
        };
        // `labels` (and the macro forms) make the whole group visible inside
        // each definition, so a local function can recurse and call its
        // siblings. `flet` does not: its definitions are closed over the
        // *enclosing* scope, which is the one difference between them.
        let group_is_self_visible = !matches!(form, CommonLispLocalCallableForm::Flet);

        let depth = self.stack.depth();
        let inner = self.builder.open_scope(scope, view.span);

        if group_is_self_visible {
            self.declare_callables(view, inner, head, binding_form, kind);
            self.walk_callable_specs(binding_form, inner, head);
        } else {
            self.walk_callable_specs(binding_form, inner, head);
            self.declare_callables(view, inner, head, binding_form, kind);
        }

        self.body(&view.children[2..], inner);
        self.stack.rewind(depth);
    }

    fn declare_callables(
        &mut self,
        view: &ExpressionView,
        scope: ScopeId,
        head: &str,
        binding_form: &ExpressionView,
        kind: BindingKind,
    ) {
        for spec in &binding_form.children {
            if spec.kind != ExpressionKind::List || spec.delimiter != Some(Delimiter::Paren) {
                continue;
            }
            let Some(bound) = spec.children.first().and_then(bare_name) else {
                continue;
            };
            self.declare(view, scope, head, &bound, kind, None);
        }
    }

    fn walk_callable_specs(&mut self, binding_form: &ExpressionView, scope: ScopeId, head: &str) {
        for spec in &binding_form.children {
            if spec.kind != ExpressionKind::List || spec.delimiter != Some(Delimiter::Paren) {
                continue;
            }
            let Some(parameter_form) = spec.children.get(1) else {
                continue;
            };
            self.lambda_scope(parameter_form, &spec.children[2..], scope, spec, head);
        }
    }

    /// `defun` and friends. The definition's own name is deliberately not
    /// registered: it names a *global*, and this table is the lexical binding
    /// context of one file.
    fn definition(
        &mut self,
        view: &ExpressionView,
        scope: ScopeId,
        head: &str,
        operator: CommonLispOperator,
    ) -> bool {
        let Some(shape) = definition_shape(self.dialect, view, head) else {
            return false;
        };

        if matches!(
            operator,
            CommonLispOperator::DefineSetfExpander | CommonLispOperator::DefineCompilerMacro
        ) {
            let Some(parameter_form) = shape.lambda_list(view) else {
                return true;
            };
            let depth = self.stack.depth();
            let inner = self.builder.open_scope(scope, view.span);
            self.classification_only = true;
            self.declare_lambda_list_from(parameter_form, inner, view, head, 0);
            self.body(shape.body_forms(view), inner);
            self.classification_only = false;
            self.stack.rewind(depth);
            return true;
        }
        let body_forms = shape.body_forms(view);

        match shape.lambda_list(view) {
            Some(parameter_form) => {
                self.lambda_scope(parameter_form, body_forms, scope, view, head);
            }
            None => self.body(body_forms, scope),
        }
        true
    }

    /// `defmethod` and `cl-defmethod` (as a Common Lisp form in its own
    /// right — not the Emacs Lisp handling in `emacs_lisp.rs`, which is an
    /// independent binder for a different dialect).
    ///
    /// Unlike `definition`, this does not fold into `is_defun_like`: a
    /// method's required parameters may each carry a specializer —
    /// `(obj my-type)` — and only the parameter name is a binding.
    /// `definition_shape` already finds the lambda list past any method
    /// qualifier (`:before`/`:after`/`:around`), so only the specializer
    /// split is this function's own concern.
    fn method_definition(&mut self, view: &ExpressionView, scope: ScopeId, head: &str) -> bool {
        let Some(shape) = definition_shape(self.dialect, view, head) else {
            return false;
        };
        let body_forms = shape.body_forms(view);

        match shape.lambda_list(view) {
            Some(parameter_form) => {
                self.common_lisp_method_scope(parameter_form, body_forms, scope, view, head);
            }
            None => self.body(body_forms, scope),
        }
        true
    }

    /// A `defmethod` arglist, whose required parameters may be specialized.
    ///
    /// `(defmethod handle ((obj my-type) arg) …)` binds `obj` and `arg`.
    /// `my-type` names the class the method dispatches on — it is read,
    /// never evaluated, and never bound, matching how `refactor rename-at`
    /// already treats the same shape. An `eql` specializer such as
    /// `(x (eql :foo))` has no symbol in specializer position, so it needs
    /// no special case: skipping the second element skips the whole list.
    ///
    /// Only the required section differs from an ordinary lambda list. Once
    /// `&optional`, `&rest`, or `&key` appears, specializers are no longer
    /// permitted and the rest of the list is handed to the same per-spec
    /// walk an ordinary lambda list uses.
    fn common_lisp_method_scope(
        &mut self,
        parameter_form: &ExpressionView,
        body_forms: &[ExpressionView],
        scope: ScopeId,
        target: &ExpressionView,
        head: &str,
    ) -> bool {
        if parameter_form.kind != ExpressionKind::List {
            return false;
        }

        let specialized_end = parameter_form
            .children
            .iter()
            .position(|child| head_text(child).is_some_and(|text| text.starts_with('&')))
            .unwrap_or(parameter_form.children.len());

        let depth = self.stack.depth();
        let inner = self.builder.open_scope(scope, target.span);

        for parameter in &parameter_form.children[..specialized_end] {
            // `(obj my-type)` — the name is the first element; `obj` alone is
            // an unspecialized parameter.
            let bound =
                bare_name(parameter).or_else(|| parameter.children.first().and_then(bare_name));
            if let Some(bound) = bound {
                self.declare(target, inner, head, &bound, BindingKind::Variable, None);
            }
        }

        self.declare_lambda_list_from(parameter_form, inner, target, head, specialized_end);

        self.body(body_forms, inner);
        self.stack.rewind(depth);
        true
    }

    fn declare_group(
        &mut self,
        view: &ExpressionView,
        scope: ScopeId,
        head: &str,
        group: &BindingGroup<'_>,
        kind: BindingKind,
    ) {
        let init_form = group.value.map(|value| value.span);
        for bound in &group.names {
            self.declare(view, scope, head, bound, kind, init_form);
        }
    }

    fn declare_variable_spec(
        &mut self,
        view: &ExpressionView,
        scope: ScopeId,
        head: &str,
        spec: &ExpressionView,
    ) {
        let Some(bound) = variable_spec_name(spec) else {
            return;
        };
        let init_form = variable_spec_child(spec, 1).map(|init| init.span);
        self.declare(view, scope, head, &bound, BindingKind::Variable, init_form);
    }
}

fn common_lisp_loop_names(pattern: &ExpressionView) -> Option<Vec<BoundName>> {
    let mut names = Vec::new();
    let mut pending = vec![pattern];
    while let Some(item) = pending.pop() {
        if !item.reader_prefixes.is_empty() {
            return None;
        }
        if item.kind == ExpressionKind::List && item.delimiter == Some(Delimiter::Paren) {
            pending.extend(item.children.iter().rev());
            continue;
        }
        let name = head_text(item)?;
        if name.eq_ignore_ascii_case("nil") {
            continue;
        }
        if name.is_empty() {
            return None;
        }
        let bytes = name.as_bytes();
        let numeric_prefix = bytes[0].is_ascii_digit()
            || (matches!(bytes[0], b'+' | b'-' | b'.')
                && bytes.get(1).is_some_and(u8::is_ascii_digit))
            || (matches!(bytes[0], b'+' | b'-')
                && bytes.get(1) == Some(&b'.')
                && bytes.get(2).is_some_and(u8::is_ascii_digit));
        if name == "."
            || name.eq_ignore_ascii_case("t")
            || name.contains(':')
            || name.starts_with('#')
            || numeric_prefix
        {
            return None;
        }
        SymbolName::new(name.to_owned()).ok()?;
        names.push(BoundName {
            name: name.to_owned(),
            span: atom_symbol_span(item)?,
        });
    }
    (!names.is_empty()).then_some(names)
}

/// Splits a `((name value) ...)` binding list, mirroring
/// `lexical_scope::bindings::generic_binding_groups` for Common Lisp's
/// paren shape.
///
/// `None` means a shape that parser rejects. The reference query then collects
/// nothing anywhere in the form, so the table must record nothing either.
fn binding_groups(binding_form: &ExpressionView) -> Option<Vec<BindingGroup<'_>>> {
    if binding_form.kind != ExpressionKind::List || binding_form.delimiter != Some(Delimiter::Paren)
    {
        return None;
    }

    binding_form
        .children
        .iter()
        .map(|pair| {
            if pair.kind != ExpressionKind::List || pair.delimiter != Some(Delimiter::Paren) {
                // `(let (rows) ...)` is CLHS shorthand for `((rows nil))`.
                if pair.kind != ExpressionKind::Atom {
                    return None;
                }
                let names = binding_pattern_bound_names(pair);
                return (names.len() == 1).then_some(BindingGroup { names, value: None });
            }
            if pair.children.is_empty() || pair.children.len() > 2 {
                return None;
            }
            let names = binding_pattern_bound_names(&pair.children[0]);
            (!names.is_empty()).then(|| BindingGroup {
                names,
                value: pair.children.get(1),
            })
        })
        .collect()
}

/// The name of a `do`/`prog` variable spec: `x` or `(x init step)`.
fn variable_spec_name(spec: &ExpressionView) -> Option<BoundName> {
    bare_name(spec).or_else(|| spec.children.first().and_then(bare_name))
}

fn variable_spec_child(spec: &ExpressionView, index: usize) -> Option<&ExpressionView> {
    (spec.kind == ExpressionKind::List)
        .then(|| spec.children.get(index))
        .flatten()
}

/// The name of a `with-slots` spec: `slot` or `(alias slot)`.
fn slot_spec_name(spec: &ExpressionView) -> Option<BoundName> {
    bare_name(spec).or_else(|| spec.children.first().and_then(bare_name))
}

/// A plain symbol atom read as a bound name.
fn bare_name(view: &ExpressionView) -> Option<BoundName> {
    Some(BoundName {
        name: head_text(view)?.to_owned(),
        span: atom_symbol_span(view)?,
    })
}
