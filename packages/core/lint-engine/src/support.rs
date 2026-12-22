//! Shared support for lint rules.

use std::cell::OnceCell;

use paredit_core_semantics::semantics::NodeKey;
use paredit_core_semantics::semantics::binding::{BindingTable, build_binding_table};
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::reader::atom_symbol_span;
use paredit_core_syntax::sexpr::{ByteSpan, ExpressionKind, ExpressionView, SyntaxTree};
use paredit_core_syntax::view_query::list_head;

use crate::engine::RuleContext;
use crate::view_eval::QuoteState;

#[must_use]
pub fn unwrap_form_replacement(
    context: &RuleContext<'_>,
    view: &ExpressionView,
    inner: Option<ByteSpan>,
    empty: &str,
) -> String {
    let source = context.source();
    let start = view.content_span.start().get();
    let end = view.content_span.end().get();
    let head_end = view.children[0].span.end().get();
    let (inner_start, inner_end, body) = inner.map_or((end - 1, end - 1, empty), |span| {
        (span.start().get(), span.end().get(), span.slice(source))
    });
    let leading = &source[head_end..inner_start];
    let trailing = &source[inner_end..end - 1];
    let trivia_span = ByteSpan::new(view.children[0].span.end(), view.content_span.end());
    let keep_trivia = context.tree().has_comment_in(trivia_span);
    let mut replacement = if keep_trivia && inner.is_some() {
        format!("{leading}{body}{trailing}")
    } else if keep_trivia {
        format!("{body}{leading}")
    } else {
        body.to_owned()
    };
    let boundary = |byte: u8| {
        byte.is_ascii_whitespace() || matches!(byte, b'(' | b')' | b'[' | b']' | b'{' | b'}' | b';')
    };
    if view.reader_prefixes.is_empty()
        && start > 0
        && replacement
            .as_bytes()
            .first()
            .is_some_and(|&byte| !boundary(byte))
        && !boundary(source.as_bytes()[start - 1])
    {
        replacement.insert(0, ' ');
    }
    if end < source.len()
        && replacement
            .as_bytes()
            .last()
            .is_some_and(|&byte| !boundary(byte))
        && !boundary(source.as_bytes()[end])
    {
        replacement.push(' ');
    }
    replacement
}

/// Resolves operator symbols using a lazily constructed binding table.
///
/// Two variants because the two callers of a rule's `examine` reach the
/// binding table differently, but both defer the (expensive, whole-file)
/// build until [`Self::head_is_locally_bound`] is first actually called — which
/// only happens once `examine` has already found a genuine syntactic
/// candidate. A file with nothing to flag must not pay for a binding table at
/// all: `Shared` holding `&RuleContext` rather than an already-fetched
/// `&BindingTable` is exactly what makes that true, since
/// [`RuleContext::binding_table`] is itself `OnceCell`-backed and building it
/// is what a naive "resolve it before scanning" construction would have
/// forced unconditionally on every file the lint suite touches, clean or not
/// — this shape shipped once, regressed `clean/forms/*` in the benchmark
/// suite by ~49%, and is the reason this doc paragraph exists.
#[derive(Debug)]
pub enum OperatorScope<'a> {
    /// Reuse the lint engine's per-file binding table.
    Shared(&'a RuleContext<'a>),
    /// Build a standalone command's table on first use.
    Standalone {
        dialect: Dialect,
        tree: &'a SyntaxTree,
        table: OnceCell<BindingTable>,
    },
}

impl<'a> OperatorScope<'a> {
    #[must_use]
    pub const fn shared(context: &'a RuleContext<'a>) -> Self {
        Self::Shared(context)
    }

    #[must_use]
    pub const fn standalone(dialect: Dialect, tree: &'a SyntaxTree) -> Self {
        Self::Standalone {
            dialect,
            tree,
            table: OnceCell::new(),
        }
    }

    fn table(&self) -> &BindingTable {
        match self {
            Self::Shared(context) => context.binding_table(),
            Self::Standalone {
                dialect,
                tree,
                table,
            } => table
                .get_or_init(|| build_binding_table(*dialect, &tree.root_view(), tree.source())),
        }
    }

    /// Whether the call's head resolves to a local binding.
    #[must_use]
    pub fn head_is_locally_bound(&self, call: &ExpressionView) -> bool {
        match call.children.first().and_then(atom_symbol_span) {
            Some(span) => self.symbol_span_is_locally_bound(span),
            None => false,
        }
    }

    /// Whether a symbol span resolves to a local binding.
    #[must_use]
    pub fn symbol_span_is_locally_bound(&self, span: ByteSpan) -> bool {
        self.table().resolve(NodeKey::atom(span)).is_some()
    }
}

/// Whether a flagged call form may be removed outright.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalSafety {
    /// A bare top-level form, or a non-last form of an implicit-progn/`cond`-
    /// clause body: removing it cannot change anything else's meaning.
    Safe,
    /// Anywhere else, including the last form of such a body: still worth
    /// reporting, but no fix is offered.
    ReportOnly,
}

/// Where a visited node sits among its siblings, for [`removal_span`] to turn
/// into the exact byte range a removal fix replaces with nothing.
#[derive(Debug, Clone, Copy)]
pub struct FormPosition<'a> {
    pub safety: RemovalSafety,
    siblings: &'a [ExpressionView],
    index: usize,
}

/// The exact byte span a removal fix should replace with `""`.
///
/// Absorbing one adjacent separator (whitespace/newline) is what keeps a
/// removal from leaving a double space or a blank line behind: extending
/// forward to the next sibling when one follows, or back to the previous
/// sibling when this is the last of the group. A lone sibling (no others to
/// absorb toward) removes just its own span, which can leave a blank body —
/// harmless and still valid source.
#[must_use]
pub fn removal_span(position: FormPosition<'_>, own_span: ByteSpan) -> ByteSpan {
    let FormPosition {
        siblings, index, ..
    } = position;
    if let Some(next) = siblings.get(index + 1) {
        ByteSpan::new(own_span.start(), next.span.start())
    } else if index > 0 {
        siblings.get(index - 1).map_or(own_span, |previous| {
            ByteSpan::new(previous.span.end(), own_span.end())
        })
    } else {
        own_span
    }
}

/// What a group of siblings a walk is currently descending into means for
/// each child's removal safety.
#[derive(Debug, Clone, Copy)]
enum BodyContext {
    /// Direct children of the file itself: always [`RemovalSafety::Safe`].
    TopLevel,
    /// Children at or after this index are an implicit-progn body; the last
    /// one is [`RemovalSafety::ReportOnly`], every earlier one is
    /// [`RemovalSafety::Safe`]. Children before this index (a lambda list, a
    /// lambda-form name, …) are [`RemovalSafety::ReportOnly`].
    Body(usize),
    /// No recognized body shape: every child is [`RemovalSafety::ReportOnly`].
    None,
}

/// The child index at which a form's implicit-progn body begins, keyed by its
/// own head — `None` when the head is not one of the recognized
/// implicit-progn forms.
///
/// Mirrors `paredit-feature-lint-control-flow::redundant_body_progn`'s table,
/// plus `progn` itself: that rule's siblings `nested-progn`/`redundant-progn`
/// own the *wrapper* of a `progn`, but a call form sitting directly in one is
/// a body-of-one exactly like the others.
fn body_start(head: &str) -> Option<usize> {
    let after_one = ["progn"];
    let after_two = [
        "when", "unless", "dolist", "dotimes", "block", "lambda", "let", "let*", "flet", "labels",
        "macrolet", "catch",
    ];
    let after_three = ["defun", "defmacro"];
    if after_one.iter().any(|name| head.eq_ignore_ascii_case(name)) {
        Some(1)
    } else if after_two.iter().any(|name| head.eq_ignore_ascii_case(name)) {
        Some(2)
    } else if after_three
        .iter()
        .any(|name| head.eq_ignore_ascii_case(name))
    {
        Some(3)
    } else {
        None
    }
}

/// The child index at which `head`'s clauses begin, for the `cond`-family
/// forms whose children are themselves `(test body...)` lists rather than
/// body forms directly. `None` for every other head.
///
/// Index 0 is always the head symbol itself (`view.children[0]` is the
/// `cond`/`case` atom, exactly as it is for [`body_start`]): `cond`'s clauses
/// start at index 1, and `case`/`typecase`/…'s at index 2 — one further in,
/// past the keyform they test.
fn clause_start(head: &str) -> Option<usize> {
    if head.eq_ignore_ascii_case("cond") {
        Some(1)
    } else if [
        "case",
        "ccase",
        "ecase",
        "typecase",
        "ctypecase",
        "etypecase",
    ]
    .iter()
    .any(|name| head.eq_ignore_ascii_case(name))
    {
        Some(2)
    } else {
        None
    }
}

/// Walks every node reachable as *evaluated code* from `root` (a file's
/// `tree.root_view()`), calling `on_node` once for each with the removal
/// safety its position implies.
///
/// A node inside unescaped quoted data is never visited at all — not "visited
/// but marked unsafe" — because it is not a call to flag in the first place.
pub fn walk_evaluated_forms<'a>(
    root: &'a ExpressionView,
    mut on_node: impl FnMut(&'a ExpressionView, FormPosition<'a>),
) {
    visit_children(
        &root.children,
        QuoteState::EVALUATED,
        BodyContext::TopLevel,
        &mut on_node,
    );
}

fn visit_children<'a>(
    siblings: &'a [ExpressionView],
    quote_state: QuoteState,
    context: BodyContext,
    on_node: &mut impl FnMut(&'a ExpressionView, FormPosition<'a>),
) {
    let last_index = siblings.len().saturating_sub(1);
    for (index, child) in siblings.iter().enumerate() {
        let child_state = quote_state.after_prefixes(child);

        let safety = if quote_state.is_data() {
            RemovalSafety::ReportOnly
        } else {
            match context {
                BodyContext::TopLevel => RemovalSafety::Safe,
                BodyContext::Body(start) if index >= start => {
                    if index < last_index {
                        RemovalSafety::Safe
                    } else {
                        RemovalSafety::ReportOnly
                    }
                }
                BodyContext::Body(_) | BodyContext::None => RemovalSafety::ReportOnly,
            }
        };

        if !child_state.is_data() {
            on_node(
                child,
                FormPosition {
                    safety,
                    siblings,
                    index,
                },
            );
        }

        recurse_into(child, child_state, on_node);
    }
}

/// Descends into `view`'s own children (if it has any), choosing the
/// [`BodyContext`] its head implies.
fn recurse_into<'a>(
    view: &'a ExpressionView,
    quote_state: QuoteState,
    on_node: &mut impl FnMut(&'a ExpressionView, FormPosition<'a>),
) {
    if view.kind != ExpressionKind::List {
        return;
    }
    let head = list_head(view);

    if head.is_some_and(|h| {
        ["quote", "quasiquote", "unquote", "unquote-splicing"]
            .iter()
            .any(|name| h.eq_ignore_ascii_case(name))
    }) && view.children.len() == 2
    {
        let quoted = &view.children[1];
        let quoted_state = quote_state.for_child(view, quoted).after_prefixes(quoted);
        if !quoted_state.is_data() {
            on_node(
                quoted,
                FormPosition {
                    safety: RemovalSafety::ReportOnly,
                    siblings: &view.children,
                    index: 1,
                },
            );
        }
        recurse_into(quoted, quoted_state, on_node);
        return;
    }

    if quote_state.is_data() {
        visit_children(&view.children, quote_state, BodyContext::None, on_node);
        return;
    }

    if let Some(start) = head.and_then(clause_start) {
        // Children before `start` (the keyform of `case`/`typecase`/…, none
        // for `cond`) are ordinary evaluated positions, not clauses.
        let keyform_end = start.min(view.children.len());
        visit_children(
            &view.children[..keyform_end],
            quote_state,
            BodyContext::None,
            on_node,
        );
        // Children at or after `start` are clause lists (`(test body...)`):
        // not themselves candidates (a clause's leading element is a key or
        // type designator, not a call, even when it happens to share a
        // debug-print function's name), but their own children from index 1
        // are the clause's implicit-progn body.
        for child in view.children.iter().skip(start) {
            let child_state = quote_state.after_prefixes(child);
            if !child_state.is_data() {
                visit_children(&child.children, child_state, BodyContext::Body(1), on_node);
            }
        }
        return;
    }

    if let Some((binding_idx, shape)) = head.and_then(binding_position) {
        // A lambda-list or bindings-list child is syntactically
        // indistinguishable from a call — `(step x)` reads the same as a
        // two-parameter lambda list and as a call unwrapping `x` after a
        // `step`. It must never reach the generic per-child dispatch below,
        // which would call `on_node` on it directly; [`visit_bindings`]
        // walks it with its own shape-aware rules instead.
        let body_context = head
            .and_then(body_start)
            .map_or(BodyContext::None, BodyContext::Body);
        let last_index = view.children.len().saturating_sub(1);
        for (index, child) in view.children.iter().enumerate() {
            let child_state = quote_state.after_prefixes(child);
            if index == binding_idx {
                if !child_state.is_data() {
                    visit_bindings(child, child_state, shape, on_node);
                }
                continue;
            }
            let safety = if quote_state.is_data() {
                RemovalSafety::ReportOnly
            } else {
                match body_context {
                    BodyContext::Body(start) if index >= start => {
                        if index < last_index {
                            RemovalSafety::Safe
                        } else {
                            RemovalSafety::ReportOnly
                        }
                    }
                    BodyContext::Body(_) | BodyContext::None | BodyContext::TopLevel => {
                        RemovalSafety::ReportOnly
                    }
                }
            };
            if !child_state.is_data() {
                on_node(
                    child,
                    FormPosition {
                        safety,
                        siblings: &view.children,
                        index,
                    },
                );
            }
            recurse_into(child, child_state, on_node);
        }
        return;
    }

    let context = head
        .and_then(body_start)
        .map_or(BodyContext::None, BodyContext::Body);
    visit_children(&view.children, quote_state, context, on_node);
}

/// The shape of a form's binding/lambda list, for [`binding_position`].
#[derive(Debug, Clone, Copy)]
enum BindingShape {
    /// A lambda list (`defun`/`defmacro`/`lambda`, and a `flet`/`labels`
    /// binding's own): deliberately never descended into at all.
    /// `&optional`/`&key` default-value forms can contain real evaluated
    /// code (`(x (compute-default))`), but this walker does not recognize that
    /// shape. This creates false negatives, not false positives or unsafe fixes.
    LambdaList,
    /// `let`/`let*`: each binding is a bare name or `(name init)`.
    LetBindings,
    /// `flet`/`labels`/`macrolet`: each binding is
    /// `(name lambda-list body...)`.
    DefBindings,
}

/// The child index holding a form's lambda-list or bindings-list, and its
/// shape, for the heads this walk models. `None` for a head with no such
/// position, or one this walk does not model — `do`/`do*`/`prog`/`prog*`/
/// `multiple-value-bind`/`destructuring-bind` all have the same
/// call-shaped-binding ambiguity and are not covered; a binding or parameter
/// there named after a target debug head (`step` is a common loop-variable
/// name) can still produce a false-positive *report*. Never a false-positive
/// *fix*: none of these heads is in [`body_start`], so nothing inside one is
/// ever [`RemovalSafety::Safe`].
fn binding_position(head: &str) -> Option<(usize, BindingShape)> {
    if head.eq_ignore_ascii_case("defun") || head.eq_ignore_ascii_case("defmacro") {
        Some((2, BindingShape::LambdaList))
    } else if head.eq_ignore_ascii_case("lambda") {
        Some((1, BindingShape::LambdaList))
    } else if head.eq_ignore_ascii_case("let") || head.eq_ignore_ascii_case("let*") {
        Some((1, BindingShape::LetBindings))
    } else if head.eq_ignore_ascii_case("flet")
        || head.eq_ignore_ascii_case("labels")
        || head.eq_ignore_ascii_case("macrolet")
    {
        Some((1, BindingShape::DefBindings))
    } else {
        None
    }
}

/// Walks a lambda-list or bindings-list per its [`BindingShape`], visiting
/// only the sub-positions that are genuinely evaluated code.
fn visit_bindings<'a>(
    bindings_list: &'a ExpressionView,
    quote_state: QuoteState,
    shape: BindingShape,
    on_node: &mut impl FnMut(&'a ExpressionView, FormPosition<'a>),
) {
    if bindings_list.kind != ExpressionKind::List {
        return;
    }
    match shape {
        BindingShape::LambdaList => {}
        BindingShape::LetBindings => {
            for binding in &bindings_list.children {
                let binding_state = quote_state.after_prefixes(binding);
                if binding_state.is_data() || binding.kind != ExpressionKind::List {
                    // A bare `name` binding (no init) has nothing to visit;
                    // a quoted binding form is data, not visited either.
                    continue;
                }
                // `(name init)` (or `(name)`): only `init`, at index 1, is
                // evaluated code — `name` never is, even when it is itself
                // shaped like a call.
                if let Some(init) = binding.children.get(1) {
                    let init_state = binding_state.after_prefixes(init);
                    if !init_state.is_data() {
                        on_node(
                            init,
                            FormPosition {
                                safety: RemovalSafety::ReportOnly,
                                siblings: &binding.children,
                                index: 1,
                            },
                        );
                    }
                    recurse_into(init, init_state, on_node);
                }
            }
        }
        BindingShape::DefBindings => {
            for binding in &bindings_list.children {
                let binding_state = quote_state.after_prefixes(binding);
                if binding_state.is_data() || binding.kind != ExpressionKind::List {
                    continue;
                }
                // `(name lambda-list body...)`: `name` (index 0) and the
                // local function's own lambda-list (index 1) are never
                // code — see `BindingShape::LambdaList`. The body
                // (index >= 2) is visited, report-only: this walk does not
                // track each local function's *own* body separately from
                // its enclosing form's (see the module doc).
                if binding.children.len() > 2 {
                    visit_children(
                        &binding.children[2..],
                        binding_state,
                        BodyContext::None,
                        on_node,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positioned_walk_skips_longhand_quasiquote_and_keeps_unquote_report_only() {
        let tree =
            SyntaxTree::parse("(quasiquote ((print 1) (unquote (print 2))))").expect("parse");
        let root = tree.root_view();
        let mut prints = Vec::new();
        walk_evaluated_forms(&root, |view, position| {
            if list_head(view) == Some("print") {
                prints.push((view.span, position.safety));
            }
        });
        assert_eq!(prints.len(), 1);
        assert_eq!(prints[0].1, RemovalSafety::ReportOnly);
        assert_eq!(
            &tree.source()[prints[0].0.start().get()..prints[0].0.end().get()],
            "(print 2)"
        );
    }

    #[test]
    fn unquote_in_template_binding_body_is_report_only() {
        let tree = SyntaxTree::parse("`(let () ,(print x) tail)").expect("parse");
        let mut safety = Vec::new();
        walk_evaluated_forms(&tree.root_view(), |view, position| {
            if list_head(view) == Some("print") {
                safety.push(position.safety);
            }
        });
        assert_eq!(safety, vec![RemovalSafety::ReportOnly]);
    }
}
