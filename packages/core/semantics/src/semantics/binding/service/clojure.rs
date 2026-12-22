use crate::lexical_scope::{BoundName, binding_pattern_bound_names};
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::reader::atom_symbol_text;
use paredit_core_syntax::sexpr::{Delimiter, ExpressionKind, ExpressionView, ReaderPrefix};

use super::super::model::{BindingKind, ScopeId};
use super::builder::{Walk, head_text};

impl Walk<'_> {
    pub(super) fn simple_binder(&mut self, view: &ExpressionView, scope: ScopeId) -> bool {
        let Some(head) = view.children.first().and_then(head_text) else {
            return false;
        };
        let lambda_head = if self.dialect == Dialect::Lfe {
            "lambda"
        } else {
            "fn"
        };
        if head == lambda_head {
            return self.simple_lambda(view, scope, head);
        }
        if head != "let" {
            return false;
        }
        let Some(bindings) = view.children.get(1) else {
            return false;
        };
        if self.dialect == Dialect::Lfe {
            if bindings.delimiter != Some(Delimiter::Paren) {
                return false;
            }
            self.let_binding(view, scope, head, BindingKind::Variable, false);
            return true;
        }
        if bindings.delimiter != Some(Delimiter::Bracket) {
            return false;
        }

        let mut pairs = Vec::new();
        let mut index = 0;
        while index < bindings.children.len() {
            while bindings
                .children
                .get(index)
                .is_some_and(|item| item.reader_prefixes.contains(&ReaderPrefix::Metadata))
            {
                index += 1;
            }
            let Some(name) = bindings.children.get(index) else {
                return false;
            };
            let Some(value) = bindings.children.get(index + 1) else {
                return false;
            };
            if !name.reader_prefixes.is_empty() {
                return false;
            }
            let names = binding_pattern_bound_names(name);
            if names.is_empty() {
                return false;
            }
            pairs.push((names, value));
            index += 2;
        }
        let depth = self.stack.depth();
        let inner = self.builder.open_scope(scope, view.span);
        for (names, value) in pairs {
            self.form(value, inner, 0);
            for name in names {
                self.declare(
                    view,
                    inner,
                    head,
                    &name,
                    BindingKind::Variable,
                    Some(value.span),
                );
            }
        }
        self.body(&view.children[2..], inner);
        self.stack.rewind(depth);
        true
    }

    fn simple_lambda(&mut self, view: &ExpressionView, scope: ScopeId, head: &str) -> bool {
        let Some(first) = view.children.get(1) else {
            return false;
        };
        let named = self.dialect == Dialect::Clojure
            && first.kind == ExpressionKind::Atom
            && first.reader_prefixes.is_empty()
            && atom_symbol_text(first).is_some();
        let start = if named { 2 } else { 1 };
        let Some(parameters) = view.children.get(start) else {
            return false;
        };
        let delimiter = if self.dialect == Dialect::Lfe {
            Delimiter::Paren
        } else {
            Delimiter::Bracket
        };
        let arms: Vec<_> =
            if self.dialect == Dialect::Clojure && parameters.delimiter == Some(Delimiter::Paren) {
                view.children[start..]
                    .iter()
                    .map(|arm| {
                        (arm.delimiter == Some(Delimiter::Paren) && arm.children.len() >= 2)
                            .then(|| (&arm.children[0], &arm.children[1..]))
                    })
                    .collect()
            } else {
                vec![Some((parameters, &view.children[start + 1..]))]
            };
        let mut parsed = Vec::with_capacity(arms.len());
        for arm in arms {
            let Some((parameters, body)) = arm else {
                return false;
            };
            let Some(names) = Self::simple_parameters(parameters, delimiter) else {
                return false;
            };
            parsed.push((names, body));
        }
        let depth = self.stack.depth();
        let inner = self.builder.open_scope(scope, view.span);
        if named {
            for name in binding_pattern_bound_names(first) {
                self.declare(view, inner, head, &name, BindingKind::Variable, None);
            }
        }
        let outer_depth = self.stack.depth();
        for (names, body) in parsed {
            let arm_scope = self.builder.open_scope(inner, view.span);
            for name in names {
                self.declare(view, arm_scope, head, &name, BindingKind::Variable, None);
            }
            self.body(body, arm_scope);
            self.stack.rewind(outer_depth);
        }
        self.stack.rewind(depth);
        true
    }

    fn simple_parameters(
        parameters: &ExpressionView,
        delimiter: Delimiter,
    ) -> Option<Vec<BoundName>> {
        if parameters.delimiter != Some(delimiter) {
            return None;
        }
        let mut names = Vec::new();
        for parameter in &parameters.children {
            if !parameter.reader_prefixes.is_empty() {
                return None;
            }
            if parameter.kind == ExpressionKind::Atom
                && atom_symbol_text(parameter).is_some_and(|name| name.starts_with(['&', ':', '#']))
            {
                return None;
            }
            let bound = binding_pattern_bound_names(parameter);
            if bound.is_empty() {
                return None;
            }
            names.extend(bound);
        }
        Some(names)
    }
}
