//! Shared quote-state queries for lint rules.

use paredit_core_syntax::sexpr::{
    ByteSpan, ExpressionView, Path, ReaderPrefix, Selection, SyntaxTree,
};
use paredit_core_syntax::view_query::{list_head, symbol_in, symbol_is, unqualified};

/// How much of the surrounding reader syntax says "this is data".
///
/// Two independent counters, because `'` and `` ` `` are not the same thing. A
/// comma inside `'(…)` is a comma character in a literal list, so `hard` never
/// clears; a comma inside `` `(…) `` escapes back to code, so `quasi` counts up
/// and down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuoteState {
    hard: bool,
    quasi: u32,
    template_hard: Option<u32>,
}

impl QuoteState {
    /// Plain code: nothing above this node quotes it.
    pub const EVALUATED: Self = Self {
        hard: false,
        quasi: 0,
        template_hard: None,
    };

    /// Whether a node in this state is unevaluated data.
    #[must_use]
    pub const fn is_data(self) -> bool {
        self.hard || self.quasi > 0
    }

    /// Whether a `'` or `(quote …)` stands anywhere above this node.
    #[must_use]
    pub const fn is_hard_quoted(self) -> bool {
        self.hard || self.template_hard.is_some()
    }

    /// Whether quotation cannot be escaped by unquoting a template.
    #[must_use]
    pub const fn is_unescapably_quoted(self) -> bool {
        self.hard
    }

    /// Whether an unbalanced `` ` `` stands anywhere above this node, in which
    /// case a comma here is a template escape rather than a stray one.
    #[must_use]
    pub const fn is_inside_quasiquote(self) -> bool {
        self.quasi > 0
    }

    /// The state inside a node, given the state outside it and the node's own
    /// reader prefixes.
    ///
    /// `#'`, `#.`, `#+`, metadata and the rest are deliberately neutral: none
    /// of them turns code into data.
    #[must_use]
    pub fn after_prefixes(self, view: &ExpressionView) -> Self {
        self.after_reader_prefixes(&view.reader_prefixes)
    }

    /// Applies reader prefixes in their source order.
    #[must_use]
    pub fn after_reader_prefixes(mut self, prefixes: &[ReaderPrefix]) -> Self {
        for prefix in prefixes {
            match prefix {
                ReaderPrefix::Quote => self = self.quoted(),
                ReaderPrefix::Quasiquote => self.quasi += 1,
                ReaderPrefix::Unquote | ReaderPrefix::UnquoteSplicing => {
                    self = self.unquoted();
                }
                _ => {}
            }
        }
        self
    }

    /// Applies prefixes while treating every ordinary quote as absolute.
    #[must_use]
    pub fn after_prefixes_with_absolute_quote(mut self, view: &ExpressionView) -> Self {
        for prefix in &view.reader_prefixes {
            self = match prefix {
                ReaderPrefix::Quote => self.absolutely_quoted(),
                ReaderPrefix::Quasiquote => self.quasiquoted(),
                ReaderPrefix::Unquote | ReaderPrefix::UnquoteSplicing => self.unquoted(),
                _ => self,
            };
        }
        self
    }

    /// Marks a quote that cannot be escaped by an enclosing template.
    #[must_use]
    pub const fn absolutely_quoted(mut self) -> Self {
        self.hard = true;
        self
    }

    /// Applies prefixes where a hash literal is also a hard-quoted datum.
    #[must_use]
    pub fn after_prefixes_with_hash_literal(self, view: &ExpressionView) -> Self {
        let state = self.after_prefixes(view);
        if view.reader_prefixes.contains(&ReaderPrefix::HashLiteral) {
            Self {
                hard: true,
                ..state
            }
        } else {
            state
        }
    }

    /// Returns the number of enclosing quasiquotes not yet escaped.
    #[must_use]
    pub const fn quasi_depth(self) -> u32 {
        self.quasi
    }

    /// Marks descendants as hard-quoted data.
    #[must_use]
    pub const fn quoted(mut self) -> Self {
        if self.quasi == 0 {
            self.hard = true;
        } else {
            self.template_hard = Some(match self.template_hard {
                Some(depth) if depth < self.quasi => depth,
                _ => self.quasi,
            });
        }
        self
    }

    /// Enters one level of quasiquoted data.
    #[must_use]
    pub const fn quasiquoted(mut self) -> Self {
        self.quasi += 1;
        self
    }

    /// Leaves one level of quasiquoted data, if present.
    #[must_use]
    pub const fn unquoted(mut self) -> Self {
        self.quasi = self.quasi.saturating_sub(1);
        if let Some(depth) = self.template_hard {
            if self.quasi < depth {
                self.template_hard = None;
            }
        }
        self
    }

    /// Applies a hard quote when the enclosing form is a quote.
    #[must_use]
    pub const fn inside(self, quoted: bool) -> Self {
        if quoted { self.quoted() } else { self }
    }

    /// Applies a parent form's quote operator to one of its children.
    #[must_use]
    pub fn for_child(mut self, parent: &ExpressionView, child: &ExpressionView) -> Self {
        if is_quote_form(parent) {
            return self.quoted();
        }
        if parent
            .children
            .first()
            .is_some_and(|head| std::ptr::eq(head, child))
        {
            return self;
        }
        if let Some(head) = list_head(parent) {
            if symbol_in(head, &["quasiquote"]) {
                self.quasi += 1;
            } else if symbol_in(head, &["unquote", "unquote-splicing"]) {
                self = self.unquoted();
            }
        }
        self
    }

    /// Returns the states for the first child and for the remaining children.
    #[must_use]
    pub fn for_children(self, parent: &ExpressionView) -> (Self, Self) {
        let Some(head) = list_head(parent) else {
            return (self, self);
        };
        let head = unqualified(head);
        if head.eq_ignore_ascii_case("quote") {
            let quoted = self.quoted();
            return (quoted, quoted);
        }
        let rest = if head.eq_ignore_ascii_case("quasiquote") {
            self.quasiquoted()
        } else if head.eq_ignore_ascii_case("unquote")
            || head.eq_ignore_ascii_case("unquote-splicing")
        {
            self.unquoted()
        } else {
            self
        };
        (self, rest)
    }

    /// Applies case-sensitive dialect quote operators to a child.
    #[must_use]
    pub fn for_exact_child(
        self,
        parent: &ExpressionView,
        child: &ExpressionView,
        head: Option<&str>,
    ) -> Self {
        if head == Some("quote") {
            return self.quoted();
        }
        if parent
            .children
            .first()
            .is_some_and(|first| std::ptr::eq(first, child))
        {
            return self;
        }
        match head {
            Some("quasiquote") => self.quasiquoted(),
            Some("unquote" | "unquote-splicing") => self.unquoted(),
            _ => self,
        }
    }
}

/// The long-hand `(quote …)`, which the reader also produces for `'…` but which
/// hand-written code and macro output both spell out.
#[must_use]
pub fn is_quote_form(view: &ExpressionView) -> bool {
    list_head(view).is_some_and(|head| symbol_in(head, &["quote"]))
}

/// Whether the form is a longhand quasiquote.
#[must_use]
pub fn is_quasiquote_form(view: &ExpressionView) -> bool {
    list_head(view).is_some_and(|head| symbol_in(head, &["quasiquote"]))
}

/// Visits nodes in preorder, omitting each pruned node and its descendants.
pub fn for_each_unpruned_subview<'a>(
    root: &'a ExpressionView,
    mut prune: impl FnMut(&'a ExpressionView) -> bool,
    mut visit: impl FnMut(&'a ExpressionView),
) {
    let mut stack = vec![root];
    while let Some(view) = stack.pop() {
        if prune(view) {
            continue;
        }
        visit(view);
        stack.extend(view.children.iter().rev());
    }
}

/// Whether `outer` covers every byte of `inner`. Equal spans contain each
/// other, so a caller that means "strictly inside" compares the spans too.
#[must_use]
pub const fn span_contains(outer: ByteSpan, inner: ByteSpan) -> bool {
    outer.start().get() <= inner.start().get() && inner.end().get() <= outer.end().get()
}

/// Calls `visit` on every node of `root` that is reachable as evaluated code,
/// in the same pre-order the lint engine's own walk produces.
///
/// Quoted subtrees are still *descended* — `` `(a ,(f)) `` has code inside data
/// — but their data nodes are never visited.
pub fn for_each_evaluated_subview<'a>(
    root: &'a ExpressionView,
    mut visit: impl FnMut(&'a ExpressionView),
) {
    for_each_evaluated_subview_where(root, |_| true, &mut visit);
}

/// Visits evaluated nodes in preorder, pruning a visited node's children when
/// `descend` returns false.
pub fn for_each_evaluated_subview_where<'a>(
    root: &'a ExpressionView,
    descend: impl FnMut(&'a ExpressionView) -> bool,
    visit: impl FnMut(&'a ExpressionView),
) {
    walk_evaluated(root, |_| false, descend, visit);
}

/// Visits evaluated forms while pruning selected nodes, including data nodes.
pub fn for_each_evaluated_subview_pruning<'a>(
    root: &'a ExpressionView,
    prune: impl FnMut(&'a ExpressionView) -> bool,
    visit: impl FnMut(&'a ExpressionView),
) {
    walk_evaluated(root, prune, |_| true, visit);
}

fn walk_evaluated<'a>(
    root: &'a ExpressionView,
    mut prune: impl FnMut(&'a ExpressionView) -> bool,
    mut descend: impl FnMut(&'a ExpressionView) -> bool,
    mut visit: impl FnMut(&'a ExpressionView),
) {
    let mut stack = vec![(root, QuoteState::EVALUATED)];
    while let Some((view, outer)) = stack.pop() {
        if prune(view) {
            continue;
        }
        let state = outer.after_prefixes(view);
        if !state.is_data() {
            visit(view);
            if !descend(view) {
                continue;
            }
        }
        if view.children.is_empty() {
            continue;
        }
        let (first, rest) = state.for_children(view);
        for (index, child) in view.children.iter().enumerate().rev() {
            stack.push((child, if index == 0 { first } else { rest }));
        }
    }
}

/// The parent and child index of a node, absent for the traversal root.
pub type ParentSlot<'a> = Option<(&'a ExpressionView, usize)>;

/// Visits evaluated forms and their positions, allowing child pruning.
pub fn for_each_evaluated_positioned<'a>(
    root: &'a ExpressionView,
    visit: impl FnMut(ParentSlot<'a>, &'a ExpressionView) -> bool,
) {
    walk_positioned(root, false, visit);
}

/// Visits evaluated forms with children and their positions.
pub fn for_each_evaluated_branch_positioned<'a>(
    root: &'a ExpressionView,
    visit: impl FnMut(ParentSlot<'a>, &'a ExpressionView) -> bool,
) {
    walk_positioned(root, true, visit);
}

fn walk_positioned<'a>(
    root: &'a ExpressionView,
    branches_only: bool,
    mut visit: impl FnMut(ParentSlot<'a>, &'a ExpressionView) -> bool,
) {
    let mut stack = Vec::with_capacity(32);
    stack.push((None, root, QuoteState::EVALUATED));
    while let Some((parent, view, outer)) = stack.pop() {
        let state = outer.after_prefixes(view);
        if !state.is_data() && !visit(parent, view) {
            continue;
        }
        for (index, child) in view.children.iter().enumerate().rev() {
            if !branches_only || !child.children.is_empty() {
                stack.push((Some((view, index)), child, state.for_child(view, child)));
            }
        }
    }
}

/// Calls `visit(view, outer)` on every node of `root`, where `outer` is the
/// quote state established by everything *above* `view` — `view`'s own reader
/// prefixes have deliberately **not** been applied yet.
///
/// The un-applied prefixes are the point. A rule asking "is this node's own
/// comma a stray one?" has to know what the comma is standing *in*, and once
/// the prefix has been folded in, `,x` inside `'(…)` and `,x` inside `` `(…) ``
/// are no longer distinguishable from the node alone.
///
/// Iterative, so a deeply nested document cannot overflow the stack.
pub fn for_each_subview_with_outer_quote_state(
    root: &ExpressionView,
    mut visit: impl FnMut(&ExpressionView, QuoteState),
) {
    let mut stack = vec![(root, QuoteState::EVALUATED)];
    while let Some((view, outer)) = stack.pop() {
        visit(view, outer);
        let state = outer.after_prefixes(view);
        for child in view.children.iter().rev() {
            stack.push((child, state.for_child(view, child)));
        }
    }
}

/// Whether stepping into operand `index` of the form at `path` steps into a
/// spelled-out `(quote …)`, which is `'…` with letters instead of punctuation.
pub fn spelled_quote_step(
    tree: &SyntaxTree,
    parent: &Path,
    index: usize,
    state: QuoteState,
) -> QuoteState {
    if index == 0 {
        return state;
    }
    let head = tree
        .select_path(parent)
        .ok()
        .and_then(Selection::head)
        .unwrap_or_default();
    let mut next = state;
    if symbol_is(head, "quote") {
        next = next.quoted();
    } else if symbol_is(head, "quasiquote") || symbol_is(head, "backquote") {
        next = next.quasiquoted();
    } else if symbol_is(head, "unquote") || symbol_is(head, "unquote-splicing") {
        next = next.unquoted();
    }
    next
}

/// The child of `parent` (or of the virtual root) that contains `span`, with
/// the path that reaches it.
///
/// Siblings are in source order, so a child starting past the target ends the
/// search: the remaining ones cannot contain it either.
///
/// The root case reads [`SyntaxTree::root_child_span`], which is a slice index
/// and a field read; the `select_path` spelling would allocate an
/// [`Path`]'s `Vec` per sibling scanned.
#[must_use]
pub fn path_child_containing<'tree>(
    tree: &'tree SyntaxTree,
    parent: Option<&Path>,
    span: ByteSpan,
) -> Option<(usize, Path, ByteSpan, &'tree [ReaderPrefix])> {
    if parent.is_none() {
        let index = root_child_index_containing(tree, span)?;
        return Some((
            index,
            Path::root_child(index),
            tree.root_child_span(index)?,
            tree.root_child_reader_prefixes(index)?,
        ));
    }
    let mut index = 0usize;
    loop {
        let (child_span, prefixes) = match parent {
            None => (
                tree.root_child_span(index)?,
                tree.root_child_reader_prefixes(index)?,
            ),
            Some(path) => {
                let selection = tree.select_path(&path.child(index)).ok()?;
                (selection.span(), selection.reader_prefixes())
            }
        };
        if child_span.start().get() > span.start().get() {
            return None;
        }
        if span.end().get() <= child_span.end().get() {
            let child = parent.map_or_else(|| Path::root_child(index), |path| path.child(index));
            return Some((index, child, child_span, prefixes));
        }
        index += 1;
    }
}

/// Whether a head names `quote`.
///
/// The `ends_with` test is a pre-filter, not the answer: `symbol_is` goes
/// through `unqualified`, which is an `rsplit_once(':')` and therefore scans
/// the whole symbol, and this runs on **every list node** of every walk in this
/// package. A qualified spelling still ends in `quote`, so the pre-filter never
/// rejects something `symbol_is` would have accepted.
fn is_quote_head(head: &str) -> bool {
    head.len() >= 5
        && head.as_bytes()[head.len() - 5..].eq_ignore_ascii_case(b"quote")
        && symbol_is(head, "quote")
}

/// `case`, whose test constants the reader leaves as data.
const CASE_HEADS: &[&str] = &["case"];

/// `comment`, whose entire body is dropped.
const COMMENT_HEADS: &[&str] = &["comment"];

/// Whether a head names `case`.
fn is_case_head(head: &str) -> bool {
    head.len() >= 4
        && head.as_bytes()[head.len() - 4..].eq_ignore_ascii_case(b"case")
        && symbol_in(head, CASE_HEADS)
}

/// Whether a head names `comment`.
fn is_comment_head(head: &str) -> bool {
    head.len() >= 7
        && head.as_bytes()[head.len() - 7..].eq_ignore_ascii_case(b"comment")
        && symbol_in(head, COMMENT_HEADS)
}

/// Which of a form's children the reader and the compiler actually evaluate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClojureChildEvaluation {
    /// Ordinary code: every child is evaluated.
    Evaluated,
    /// Nothing below this form is evaluated — `(quote …)` and `(comment …)`.
    ///
    /// `comment` is a macro whose expansion is `nil`; its body is read, then
    /// discarded. A `(comment (go (>!! c v)))` scratch block interns nothing
    /// and runs nothing.
    None,
    /// `case`: the test constants are data, the result expressions are code.
    CaseTestConstants,
}

impl ClojureChildEvaluation {
    #[must_use]
    pub fn of(head: &str) -> Self {
        if is_quote_head(head) || is_comment_head(head) {
            Self::None
        } else if is_case_head(head) {
            Self::CaseTestConstants
        } else {
            Self::Evaluated
        }
    }

    #[must_use]
    pub const fn is_data_child(self, child_count: usize, index: usize) -> bool {
        match self {
            Self::Evaluated => false,
            Self::None => true,
            Self::CaseTestConstants => clojure_case_test_position(child_count, index),
        }
    }
}

/// Whether child `index` of a `case` form is a **test constant**.
///
/// `case` compares the test position against its expression as literal data,
/// so `(case tag (go thread) (handle tag))` is a two-element list of symbols
/// and **not** a `go` block.
///
/// The layout is `(case e t1 r1 t2 r2 … default?)`. Children 0 and 1 are the
/// head and the expression; the body is everything after. An **odd** body has
/// a trailing default, which is a result expression and therefore code — so
/// only the paired region holds test constants, at every other index from 2.
#[must_use]
pub const fn clojure_case_test_position(child_count: usize, index: usize) -> bool {
    if index < 2 || index >= child_count {
        return false;
    }
    let body = child_count - 2;
    let paired_end = if body % 2 == 1 {
        child_count - 1
    } else {
        child_count
    };
    index < paired_end && (index - 2) % 2 == 0
}

/// Visits evaluated Clojure forms in preorder.
pub fn for_each_evaluated_clojure_subview<'a>(
    root: &'a ExpressionView,
    visit: impl FnMut(&'a ExpressionView),
) {
    for_each_evaluated_clojure_subview_where(root, |_| true, visit);
}

/// Visits evaluated Clojure forms and permits pruning their children.
pub fn for_each_evaluated_clojure_subview_where<'a>(
    root: &'a ExpressionView,
    mut descend: impl FnMut(&'a ExpressionView) -> bool,
    mut visit: impl FnMut(&'a ExpressionView),
) {
    let mut stack = vec![(root, QuoteState::EVALUATED)];
    while let Some((view, outer)) = stack.pop() {
        let state = outer.after_prefixes(view);
        if !state.is_data() {
            visit(view);
            if !descend(view) {
                continue;
            }
        }
        let evaluation = list_head(view).map_or(
            ClojureChildEvaluation::Evaluated,
            ClojureChildEvaluation::of,
        );
        for (index, child) in view.children.iter().enumerate().rev() {
            let state = if evaluation.is_data_child(view.children.len(), index) {
                state.quoted()
            } else {
                state.for_child(view, child)
            };
            stack.push((child, state));
        }
    }
}

/// Whether a span in a Clojure form is unevaluated data.
#[must_use]
pub fn is_clojure_unevaluated_at(tree: &SyntaxTree, target: ByteSpan) -> bool {
    let Some(top_level) = root_child_containing(tree, target) else {
        return false;
    };
    let mut view = &top_level;
    let mut state = QuoteState::EVALUATED.after_prefixes(view);
    while view.span != target {
        let evaluation = list_head(view).map_or(
            ClojureChildEvaluation::Evaluated,
            ClojureChildEvaluation::of,
        );
        let Some(index) = child_index_containing(view, target) else {
            return state.is_data();
        };
        let child = &view.children[index];
        state = if evaluation.is_data_child(view.children.len(), index) {
            state.quoted()
        } else {
            state.for_child(view, child)
        }
        .after_prefixes(child);
        view = child;
    }
    state.is_data()
}

/// The one child of `view` whose span covers `target`, found without reading
/// the others.
///
/// A node's children are in document order and do not overlap, so the only
/// child that can contain `target` is the last one beginning at or before it —
/// which a binary search finds in `log₂ k` comparisons instead of `k`.
#[must_use]
pub fn child_containing(view: &ExpressionView, target: ByteSpan) -> Option<&ExpressionView> {
    view.children.get(child_index_containing(view, target)?)
}

/// The index of the child containing a target span.
#[must_use]
pub fn child_index_containing(view: &ExpressionView, target: ByteSpan) -> Option<usize> {
    let after = view
        .children
        .partition_point(|child| child.span.start().get() <= target.start().get());
    let index = after.checked_sub(1)?;
    span_contains(view.children.get(index)?.span, target).then_some(index)
}

/// Tests quote state inside a root view using a case-sensitive dialect head.
#[must_use]
pub fn is_unevaluated_in_with_head(
    root: &ExpressionView,
    target: ByteSpan,
    head: fn(&ExpressionView) -> Option<&str>,
) -> bool {
    let mut view = root;
    let mut state = QuoteState::EVALUATED;
    loop {
        let index = view
            .children
            .partition_point(|child| child.span.end().get() < target.end().get());
        let Some(child) = view
            .children
            .get(index)
            .filter(|child| span_contains(child.span, target))
        else {
            return state.is_data();
        };
        state = state
            .for_exact_child(view, child, head(view))
            .after_prefixes(child);
        view = child;
        if view.span == target {
            return state.is_data();
        }
    }
}

/// The index into `tree.root_children()` of the top-level form containing
/// `target`, or `None` when `target` lies inside no top-level form.
///
/// A binary search over the top level: each step is a node-id lookup and a span
/// read, and neither allocates. Deliberately *not* `tree.root_view()` followed
/// by a search — `root_view` builds an `ExpressionView` for every node in the
/// file, so asking it about one node costs the whole document, and a rule that
/// asks once per match then costs matches × document.
#[must_use]
pub fn root_child_index_containing(tree: &SyntaxTree, target: ByteSpan) -> Option<usize> {
    let start_of = |index: usize| tree.root_child_span(index).map(|span| span.start().get());
    // Top-level forms are in document order and do not overlap, so the only
    // candidate is the last one beginning at or before `target`.
    let mut low = 0;
    let mut high = tree.root_children().len();
    while low < high {
        let middle = low + (high - low) / 2;
        if start_of(middle)? <= target.start().get() {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    let index = low.checked_sub(1)?;
    span_contains(tree.root_child_span(index)?, target).then_some(index)
}

/// Finds the first root form ending strictly after the target begins.
#[must_use]
pub fn root_child_index_after_start(tree: &SyntaxTree, target: ByteSpan) -> Option<usize> {
    let mut low = 0;
    let mut high = tree.root_children().len();
    while low < high {
        let middle = low + (high - low) / 2;
        if tree.root_child_span(middle)?.end().get() <= target.start().get() {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    span_contains(tree.root_child_span(low)?, target).then_some(low)
}

/// The top-level form at `index`, materialized on its own.
#[must_use]
pub fn root_child_view(tree: &SyntaxTree, index: usize) -> Option<ExpressionView> {
    tree.select_path(&Path::root_child(index))
        .ok()
        .map(|selection| selection.view())
}

/// Materializes the top-level form containing `target`.
#[must_use]
pub fn root_child_containing(tree: &SyntaxTree, target: ByteSpan) -> Option<ExpressionView> {
    root_child_view(tree, root_child_index_containing(tree, target)?)
}

/// Whether the node at `target` is unevaluated data rather than code.
///
/// Descends to `target` through the one child at each level whose span contains
/// it, so the cost is the enclosing top-level form's size, and never the
/// file's.
///
/// The verdict is read *at* the target and nowhere shallower. An ancestor being
/// data does not settle it: `` `(a ,(with-slots () o)) `` has a quasiquoted
/// ancestor and an evaluated target. Being inside a hard `'` does settle it,
/// and that is already modelled by `hard` never clearing.
///
/// A span inside no top-level form at all — one a caller synthesized rather
/// than took from the tree — is evaluated, because nothing quotes it.
///
/// Every rule here calls this at most once per candidate finding, *after* its
/// cheap structural checks have already passed — never per visited node.
#[must_use]
pub fn is_unevaluated_at(tree: &SyntaxTree, target: ByteSpan) -> bool {
    quote_state_at(tree, target).is_data()
}

/// Whether the node at `target` sits inside a hard quote — `'(…)` or
/// `(quote …)` — and is therefore literal data in every expansion.
///
/// The guard a *rewriting* rule wants, where [`is_unevaluated_at`] is the guard
/// a *reporting* rule wants. The difference is the quasiquote, and it is not a
/// stylistic preference: `` `(setf ,p (1+ ,p)) `` is a template whose `setf`
/// really is emitted as code, so a rule that suppressed itself there would go
/// quiet on exactly the macro bodies it exists to read. `'(setf x (1+ x))` is a
/// three-element list of symbols, and rewriting it to `'(incf x)` edits a
/// user's *data literal* — which is why the verdict is read on the `hard`
/// counter alone, and never on [`QuoteState::is_data`].
///
/// The target's *own* reader prefixes count. A rule guarded by this rewrites
/// the **contents** of the form it matched — `manual-incf` replaces
/// `view.content_span`, which lies past that `'` — so the edited bytes are data
/// even when nothing above the node quotes it. A rule that instead rewrote the
/// node *including* its own prefix has to ask
/// [`is_enclosing_hard_quoted_at`] instead, because the prefix it is deleting
/// would otherwise answer the question about itself.
///
/// Costs one binary search over the top level plus one descent through the
/// enclosing top-level form — never `SyntaxTree::root_view` — and is meant to
/// be called only once a rule already holds a finding, so a file with no
/// findings never pays for it.
#[must_use]
pub fn is_hard_quoted_at(tree: &SyntaxTree, target: ByteSpan) -> bool {
    quote_state_at(tree, target).is_hard_quoted()
}

/// Whether the *context the node at `target` sits in* is hard-quoted, ignoring
/// the node's own reader prefixes.
///
/// The guard for a rule that rewrites a node **including** its own prefix.
/// `redundant-quote` is the whole reason this exists: its finding is a `'`, and
/// asking [`is_hard_quoted_at`] there answers "yes" for every finding the rule
/// can possibly make — the quote it is reporting is the quote it would read.
/// Guarding it that way suppresses the rule entirely rather than only inside
/// data. What settles `'5` → `5` is whether something *else* quotes it:
/// inside `'(a '5)` the inner `'` is a datum, in `(f '5)` it is redundant
/// sugar.
#[must_use]
pub fn is_enclosing_hard_quoted_at(tree: &SyntaxTree, target: ByteSpan) -> bool {
    enclosing_quote_state_at(tree, target).is_hard_quoted()
}

#[must_use]
pub fn is_enclosed_by_hash_literal(tree: &SyntaxTree, target: ByteSpan) -> bool {
    let Some(index) = root_child_index_containing(tree, target) else {
        return false;
    };
    let Some(top_level) = root_child_view(tree, index) else {
        return false;
    };
    let mut view = &top_level;
    while view.span != target {
        if view.reader_prefixes.contains(&ReaderPrefix::HashLiteral) {
            return true;
        }
        let Some(child) = child_containing(view, target) else {
            return false;
        };
        view = child;
    }
    false
}

/// The quote state established by everything *above* `target`, with `target`'s
/// own reader prefixes deliberately not applied.
///
/// [`quote_state_at`] with the last fold left off. The two differ on exactly
/// the nodes that carry a quote of their own, which is the set
/// `redundant-quote` reports.
#[must_use]
pub fn enclosing_quote_state_at(tree: &SyntaxTree, target: ByteSpan) -> QuoteState {
    let Some(index) = root_child_index_containing(tree, target) else {
        return QuoteState::EVALUATED;
    };
    let Some(top_level) = root_child_view(tree, index) else {
        return QuoteState::EVALUATED;
    };
    let mut view: &ExpressionView = &top_level;
    // The state outside `view`: what `view`'s own prefixes have not yet been
    // applied to. The root carries no prefix, so entering the top-level form
    // that is plain evaluated code.
    let mut outer = QuoteState::EVALUATED;

    while view.span != target {
        let state = outer.after_prefixes(view);
        // A span that names no node is judged by the innermost node that
        // contains it, which is the honest answer for a span the caller
        // synthesized rather than took from the tree.
        let Some(child) = child_containing(view, target) else {
            return if is_quote_form(view) {
                state.quoted()
            } else {
                state
            };
        };
        outer = state.for_child(view, child);
        view = child;
    }
    outer
}

/// The full quote state at `target`, for the one rule that needs to tell a
/// hard quote from a quasiquote rather than only "is this data".
#[must_use]
pub fn quote_state_at(tree: &SyntaxTree, target: ByteSpan) -> QuoteState {
    let Some(index) = root_child_index_containing(tree, target) else {
        return QuoteState::EVALUATED;
    };
    let Some(top_level) = root_child_view(tree, index) else {
        return QuoteState::EVALUATED;
    };
    let mut view: &ExpressionView = &top_level;
    // The root carries no reader prefix and is not a `(quote …)` form, so the
    // state entering the top-level form is whatever that form's own prefixes
    // say.
    let mut state = QuoteState::EVALUATED.after_prefixes(view);

    while view.span != target {
        // A span that names no node is judged by the innermost node that
        // contains it, which is the honest answer for a span the caller
        // synthesized rather than took from the tree.
        let Some(child) = child_containing(view, target) else {
            return state;
        };
        state = state.for_child(view, child).after_prefixes(child);
        view = child;
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    use paredit_core_syntax::dialect::Dialect;

    #[test]
    fn precomputed_child_states_match_individual_transitions() {
        let source = "(quote a b) (quasiquote a b) (unquote a b) (unquote-splicing a b) (other a b) (() a b) (CL:QUOTE a) (CL::QUASIQUOTE a) (:quote a)";
        let tree = SyntaxTree::parse(source).expect("parse");
        let root = tree.root_view();
        let states = [
            QuoteState::EVALUATED,
            QuoteState::EVALUATED.quoted(),
            QuoteState::EVALUATED.quasiquoted(),
            QuoteState::EVALUATED.quasiquoted().quoted(),
            QuoteState::EVALUATED.quasiquoted().quasiquoted().quoted(),
        ];
        for parent in std::iter::once(&root).chain(&root.children) {
            for state in states {
                let (first, rest) = state.for_children(parent);
                for (index, child) in parent.children.iter().enumerate() {
                    assert_eq!(
                        if index == 0 { first } else { rest },
                        state.for_child(parent, child)
                    );
                }
            }
        }
    }

    #[test]
    fn absolute_quote_transition_matches_legacy_prefix_sequences() {
        let tree = SyntaxTree::parse("x").expect("parse");
        let mut view = tree.root_view().children.remove(0);
        let prefixes = [
            ReaderPrefix::Quote,
            ReaderPrefix::Quasiquote,
            ReaderPrefix::Unquote,
            ReaderPrefix::UnquoteSplicing,
        ];
        for sequence in 0..4usize.pow(5) {
            let mut encoded = sequence;
            let mut hard = false;
            let mut quasi = 0u32;
            let mut state = QuoteState::EVALUATED;
            for _ in 0..5 {
                let prefix = prefixes[encoded % 4];
                encoded /= 4;
                match prefix {
                    ReaderPrefix::Quote => hard = true,
                    ReaderPrefix::Quasiquote => quasi += 1,
                    ReaderPrefix::Unquote | ReaderPrefix::UnquoteSplicing => {
                        quasi = quasi.saturating_sub(1);
                    }
                    _ => unreachable!(),
                }
                view.reader_prefixes = vec![prefix];
                state = state.after_prefixes_with_absolute_quote(&view);
                assert_eq!(state.is_data(), hard || quasi > 0, "sequence {sequence}");
            }
        }
    }

    fn evaluated_heads(source: &str) -> Vec<String> {
        let tree = SyntaxTree::parse_with_dialect(source, Dialect::CommonLisp).expect("parse");
        let root = tree.root_view();
        let mut heads = Vec::new();
        for_each_evaluated_subview(&root, |view| {
            if let Some(head) = list_head(view) {
                heads.push(head.to_owned());
            }
        });
        heads
    }

    #[test]
    fn an_evaluated_walk_visits_plain_code() {
        assert_eq!(evaluated_heads("(a (b) (c (d)))"), vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn clojure_walk_visits_plain_code() {
        let tree =
            SyntaxTree::parse_with_dialect("(a (b) (c (d)))", Dialect::Clojure).expect("parse");
        let mut heads = Vec::new();
        for_each_evaluated_clojure_subview(&tree.root_view(), |view| {
            if let Some(head) = list_head(view) {
                heads.push(head.to_owned());
            }
        });
        assert_eq!(heads, vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn clojure_case_test_positions_exclude_the_default() {
        assert!(clojure_case_test_position(4, 2));
        assert!(!clojure_case_test_position(4, 3));
        assert!(clojure_case_test_position(5, 2));
        for index in [0, 1, 3, 4] {
            assert!(!clojure_case_test_position(5, index));
        }
        assert!(!clojure_case_test_position(4, 9));
        assert!(!clojure_case_test_position(0, 0));
    }

    #[test]
    fn clojure_walk_prunes_descendants() {
        let tree =
            SyntaxTree::parse_with_dialect("(a (stop (b)) (c))", Dialect::Clojure).expect("parse");
        let mut heads = Vec::new();
        for_each_evaluated_clojure_subview_where(
            &tree.root_view(),
            |view| list_head(view).is_none_or(|head| head != "stop"),
            |view| {
                if let Some(head) = list_head(view) {
                    heads.push(head.to_owned());
                }
            },
        );
        assert_eq!(heads, vec!["a", "stop", "c"]);
    }

    #[test]
    fn quote_in_a_template_does_not_hide_unquote() {
        for source in [
            "`(quote ,(code))",
            "`'(,(code))",
            "(quasiquote (quote (unquote (code))))",
        ] {
            assert!(
                evaluated_heads(source).contains(&"code".to_owned()),
                "{source}"
            );
        }
    }

    #[test]
    fn nested_template_quotes_remain_protected_until_their_level_is_escaped() {
        let state = QuoteState::EVALUATED
            .quasiquoted()
            .quoted()
            .quasiquoted()
            .quoted();
        assert!(state.is_hard_quoted());
        let once = state.unquoted();
        assert!(once.is_hard_quoted());
        assert!(once.is_data());
        let twice = once.unquoted();
        assert!(!twice.is_hard_quoted());
        assert!(!twice.is_data());
        let hard = QuoteState::EVALUATED
            .quoted()
            .quasiquoted()
            .quoted()
            .unquoted();
        assert!(hard.is_hard_quoted());
        assert!(hard.is_data());
    }

    #[test]
    fn clojure_comment_in_a_template_does_not_hide_unquote() {
        let tree =
            SyntaxTree::parse_with_dialect("`(comment ~(code))", Dialect::Clojure).expect("parse");
        let mut heads = Vec::new();
        for_each_evaluated_clojure_subview(&tree.root_view(), |view| {
            if let Some(head) = list_head(view) {
                heads.push(head.to_owned());
            }
        });
        assert_eq!(heads, vec!["code"]);
    }

    #[test]
    fn a_node_one_level_inside_a_quote_is_still_data() {
        assert!(evaluated_heads("'(outer (inner))").is_empty());
    }

    #[test]
    fn exact_quote_heads_preserve_case_and_allow_unquote() {
        let tree = SyntaxTree::parse_with_dialect(
            "(quasiquote (unquote (code))) (Quasiquote (code))",
            Dialect::CommonLisp,
        )
        .expect("parse");
        let root = tree.root_view();
        let quasi = &root.children[0];
        let unquote = &quasi.children[1];
        let data = QuoteState::EVALUATED.for_exact_child(quasi, unquote, Some("quasiquote"));
        assert!(data.is_data());
        assert!(
            !data
                .for_exact_child(unquote, &unquote.children[1], Some("unquote"))
                .is_data()
        );
        let upper = &root.children[1];
        assert!(
            !QuoteState::EVALUATED
                .for_exact_child(upper, &upper.children[1], Some("Quasiquote"))
                .is_data()
        );
    }

    #[test]
    fn fennel_hard_quote_and_quasiquote_have_distinct_escape_behavior() {
        for (source, expected) in [("'(a ,(b))", true), ("`(a ,(b))", false)] {
            let tree = SyntaxTree::parse_with_dialect(source, Dialect::Fennel).expect("parse");
            let root = tree.root_view();
            let target = root.children[0].children[1].span;
            assert_eq!(
                is_unevaluated_in_with_head(&root, target, list_head),
                expected
            );
        }
    }

    #[test]
    fn janet_tilde_quasiquote_and_unquote_have_the_same_state() {
        let tree = SyntaxTree::parse_with_dialect("~(a ,(b))", Dialect::Janet).expect("parse");
        let root = tree.root_view();
        let quoted = root.children[0].children[0].span;
        let unquoted = root.children[0].children[1].span;
        assert!(is_unevaluated_in_with_head(&root, quoted, list_head));
        assert!(!is_unevaluated_in_with_head(&root, unquoted, list_head));
    }

    #[test]
    fn exact_descent_preserves_the_first_child_at_an_empty_boundary() {
        let tree = SyntaxTree::parse_with_dialect("'(a)(b)", Dialect::CommonLisp).expect("parse");
        let root = tree.root_view();
        let boundary = root.children[0].span.end();
        assert_eq!(boundary, root.children[1].span.start());
        let target = ByteSpan::new(boundary, boundary);
        assert!(is_unevaluated_in_with_head(&root, target, list_head));
    }

    #[test]
    fn a_pruned_walk_stops_below_the_node_it_refuses_to_descend() {
        let tree = SyntaxTree::parse_with_dialect("(a (stop (b)) (c))", Dialect::CommonLisp)
            .expect("parse");
        let mut heads = Vec::new();
        for_each_evaluated_subview_where(
            &tree.root_view(),
            |view| list_head(view).is_none_or(|head| head != "stop"),
            |view| {
                if let Some(head) = list_head(view) {
                    heads.push(head.to_owned());
                }
            },
        );
        assert_eq!(heads, vec!["a", "stop", "c"]);
    }

    #[test]
    fn longhand_quasiquote_and_unquote_classify_descendants() {
        let tree = SyntaxTree::parse_with_dialect(
            "(quasiquote ((data) (unquote (code)) (quasiquote ((nested) (unquote (still-data))))))",
            Dialect::CommonLisp,
        )
        .expect("parse");
        let root = tree.root_view();
        let mut positions = Vec::new();
        for_each_subview_with_outer_quote_state(&root, |view, state| {
            if let Some(head) = list_head(view)
                .filter(|head| ["data", "code", "nested", "still-data"].contains(head))
            {
                let visited_as_data = state.after_prefixes(view).is_data();
                assert_eq!(is_unevaluated_at(&tree, view.span), visited_as_data);
                positions.push((head.to_owned(), visited_as_data));
            }
        });
        assert_eq!(
            positions,
            [
                ("data".into(), true),
                ("code".into(), false),
                ("nested".into(), true),
                ("still-data".into(), true)
            ]
        );
    }
}
