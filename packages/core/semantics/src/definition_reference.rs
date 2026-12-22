//! Shared reference scanning rules for definition reachability.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use paredit_core_syntax::common_lisp::{
    CommonLispLocalCallableForm, CommonLispPackageDeclarationForm, common_lisp_local_callable_form,
    common_lisp_operator_head_eq, common_lisp_symbol_reference_eq,
    common_lisp_symbol_reference_needle, local_callable_names,
};
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::reader::{atom_symbol_text, atom_text};
use paredit_core_syntax::sexpr::{
    ByteSpan, ExpressionKind, ExpressionView, ReaderPrefix, SymbolName,
};

thread_local! {
    static INDEX_VISITS: Cell<Option<usize>> = const { Cell::new(None) };
}

struct IndexVisitGuard(Option<usize>);

impl Drop for IndexVisitGuard {
    fn drop(&mut self) {
        INDEX_VISITS.with(|count| count.set(self.0));
    }
}

fn record_index_visits(visits: usize) {
    INDEX_VISITS.with(|count| {
        if let Some(current) = count.get() {
            count.set(Some(current.saturating_add(visits)));
        }
    });
}

pub fn measure_reference_index_visits<T>(build: impl FnOnce() -> T) -> (T, usize) {
    let previous = INDEX_VISITS.with(|count| count.replace(Some(0)));
    let _guard = IndexVisitGuard(previous);
    let result = build();
    let visits = INDEX_VISITS.with(|count| count.get().unwrap_or(0));
    (result, visits)
}

#[derive(Debug)]
pub struct ValueReferenceTargets {
    dialect: Dialect,
    names: HashMap<String, SymbolName>,
}

impl ValueReferenceTargets {
    #[must_use]
    pub fn new(dialect: Dialect, symbols: &[SymbolName]) -> Self {
        let mut names = HashMap::new();
        for symbol in symbols {
            names
                .entry(reference_key(dialect, symbol.as_str()))
                .or_insert_with(|| symbol.clone());
        }
        Self { dialect, names }
    }

    #[must_use]
    pub fn for_dialects(
        dialects: impl IntoIterator<Item = Dialect>,
        symbols: &[SymbolName],
    ) -> Vec<Self> {
        let mut targets: Vec<Self> = Vec::new();
        for dialect in dialects {
            if !targets.iter().any(|entry| entry.dialect == dialect) {
                targets.push(Self::new(dialect, symbols));
            }
        }
        targets
    }

    #[must_use]
    pub const fn dialect(&self) -> Dialect {
        self.dialect
    }
}

#[derive(Debug)]
pub struct ValueReferenceIndex {
    dialect: Dialect,
    spans: HashMap<String, Vec<ByteSpan>>,
    visited_nodes: usize,
}

impl ValueReferenceIndex {
    #[must_use]
    pub fn new(root: &ExpressionView, source: &str, targets: &ValueReferenceTargets) -> Self {
        assert_eq!(root.kind, ExpressionKind::Root);
        let mut visited_nodes = 1usize;
        let mut forms: HashMap<&str, Vec<usize>> = HashMap::new();
        for (index, form) in root.children.iter().enumerate() {
            let mut found = HashSet::new();
            let mut pending = vec![form];
            while let Some(view) = pending.pop() {
                visited_nodes += 1;
                if let Some(text) = atom_symbol_text(view) {
                    let key = reference_key(targets.dialect, text);
                    if let Some((stored, _)) = targets.names.get_key_value(&key) {
                        found.insert(stored.as_str());
                    }
                }
                pending.extend(view.children.iter());
            }
            for name in found {
                forms.entry(name).or_default().push(index);
            }
        }
        let mut spans = HashMap::with_capacity(forms.len());
        for (key, indexes) in forms {
            let symbol = &targets.names[key];
            let mut references = Vec::new();
            for index in indexes {
                visited_nodes += crate::lexical_scope::collect_unshadowed_symbol_references_counted(
                    targets.dialect,
                    &root.children[index],
                    symbol,
                    source,
                    &mut references,
                );
            }
            spans.insert(key.to_owned(), references);
        }
        record_index_visits(visited_nodes);
        Self {
            dialect: targets.dialect,
            spans,
            visited_nodes,
        }
    }

    #[must_use]
    pub fn spans(&self, symbol: &SymbolName) -> &[ByteSpan] {
        self.spans
            .get(&reference_key(self.dialect, symbol.as_str()))
            .map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub const fn visited_nodes(&self) -> usize {
        self.visited_nodes
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceReference {
    pub file_index: usize,
    pub span: ByteSpan,
}

#[derive(Debug, Default)]
pub struct WorkspaceReferenceIndex {
    folded: HashMap<String, Vec<WorkspaceReference>>,
    exact: HashMap<String, Vec<WorkspaceReference>>,
    last_file: Option<usize>,
}

impl WorkspaceReferenceIndex {
    pub fn add_file(
        &mut self,
        file_index: usize,
        value: &ValueReferenceIndex,
        callable: &CallableReferenceIndex,
        quoted: &QuotedReferenceIndex,
        package_spans: &[ByteSpan],
    ) {
        assert!(self.last_file.is_none_or(|last| last < file_index));
        assert_eq!(value.dialect, callable.dialect);
        assert_eq!(value.dialect, quoted.dialect);
        self.last_file = Some(file_index);
        let postings = if value.dialect == Dialect::CommonLisp {
            &mut self.folded
        } else {
            &mut self.exact
        };
        for (key, values) in &value.spans {
            let callable_spans = callable.spans.get(key).into_iter().flatten();
            let quoted_spans = quoted.spans.get(key).into_iter().flatten();
            for &span in values.iter().chain(callable_spans).chain(quoted_spans) {
                let index =
                    package_spans.partition_point(|package| package.start() <= span.start());
                if index > 0 && package_spans[index - 1].contains_span(span) {
                    continue;
                }
                postings
                    .entry(key.clone())
                    .or_default()
                    .push(WorkspaceReference { file_index, span });
            }
        }
    }

    #[must_use]
    pub fn references(&self, symbol: &SymbolName) -> WorkspaceReferences<'_> {
        let key = common_lisp_symbol_reference_needle(symbol.as_str());
        WorkspaceReferences {
            folded: self
                .folded
                .get(&key)
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter(),
            exact: self
                .exact
                .get(symbol.as_str())
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter(),
        }
    }
}

#[derive(Debug)]
pub struct WorkspaceReferences<'a> {
    folded: std::slice::Iter<'a, WorkspaceReference>,
    exact: std::slice::Iter<'a, WorkspaceReference>,
}

impl Iterator for WorkspaceReferences<'_> {
    type Item = WorkspaceReference;

    fn next(&mut self) -> Option<Self::Item> {
        match (
            self.folded.as_slice().first(),
            self.exact.as_slice().first(),
        ) {
            (Some(folded), Some(exact)) if folded.file_index <= exact.file_index => {
                self.folded.next().copied()
            }
            (Some(_), Some(_)) | (None, Some(_)) => self.exact.next().copied(),
            (Some(_), None) => self.folded.next().copied(),
            (None, None) => None,
        }
    }
}

pub fn collect_package_form_spans(
    dialect: Dialect,
    view: &ExpressionView,
    output: &mut Vec<ByteSpan>,
) {
    record_index_visits(1);
    if let Some(head) = list_head(view) {
        if dialect.common_lisp_package_declaration_form_for_head(head)
            == Some(CommonLispPackageDeclarationForm::Defpackage)
        {
            output.push(view.span);
            return;
        }
    }

    for child in &view.children {
        collect_package_form_spans(dialect, child, output);
    }
}

pub fn collect_function_quote_references(
    dialect: Dialect,
    view: &ExpressionView,
    symbol: &SymbolName,
    output: &mut Vec<ByteSpan>,
) {
    CallableReferenceWalk::new(dialect, Some(symbol), |_, span| output.push(span)).visit(view);
}

struct CallableReferenceWalk<'a, F> {
    dialect: Dialect,
    symbol: Option<&'a SymbolName>,
    bound: HashMap<String, usize>,
    blocked: HashMap<String, usize>,
    emit: F,
    visited_nodes: usize,
}

impl<'a, F: FnMut(&str, ByteSpan)> CallableReferenceWalk<'a, F> {
    fn new(dialect: Dialect, symbol: Option<&'a SymbolName>, emit: F) -> Self {
        Self {
            dialect,
            symbol,
            bound: HashMap::new(),
            blocked: HashMap::new(),
            emit,
            visited_nodes: 0,
        }
    }

    fn visit(&mut self, view: &ExpressionView) {
        self.visited_nodes += 1;
        if let Some(form) =
            list_head(view).and_then(|head| common_lisp_local_callable_form(self.dialect, head))
        {
            self.local_form(view, form);
            return;
        }
        let mut block = None;
        if let Some(target) = callable_reference_target(view) {
            let name = atom_symbol_text(target)
                .or_else(|| setf_callable_name_view(target).and_then(atom_symbol_text));
            if let Some(name) = name {
                let matches = self.symbol.is_none_or(|symbol| {
                    function_quote_symbol_matches(self.dialect, name, symbol.as_str())
                });
                if matches {
                    let bound_key = common_lisp_symbol_reference_needle(name);
                    let key = reference_key(self.dialect, name);
                    if !self.bound.contains_key(&bound_key) && !self.blocked.contains_key(&key) {
                        (self.emit)(name, target.span);
                        if self.symbol.is_some() {
                            return;
                        }
                        *self.blocked.entry(key.clone()).or_default() += 1;
                        block = Some(key);
                    }
                }
            }
        }
        for child in &view.children {
            self.visit(child);
        }
        if let Some(key) = block {
            decrement(&mut self.blocked, &key);
        }
    }

    fn local_form(&mut self, view: &ExpressionView, form: CommonLispLocalCallableForm) {
        let keys: Vec<_> = local_callable_names(view)
            .iter()
            .map(|name| common_lisp_symbol_reference_needle(name))
            .collect();
        if matches!(form, CommonLispLocalCallableForm::Labels) {
            self.bind(&keys);
        }
        if let Some(bindings) = view.children.get(1) {
            for binding in &bindings.children {
                for child in binding.children.iter().skip(2) {
                    self.visit(child);
                }
            }
        }
        if !matches!(form, CommonLispLocalCallableForm::Labels) {
            self.bind(&keys);
        }
        for child in view.children.iter().skip(2) {
            self.visit(child);
        }
        for key in &keys {
            decrement(&mut self.bound, key);
        }
    }

    fn bind(&mut self, keys: &[String]) {
        for key in keys {
            *self.bound.entry(key.clone()).or_default() += 1;
        }
    }
}

fn decrement(counts: &mut HashMap<String, usize>, key: &str) {
    if let Some(count) = counts.get_mut(key) {
        *count -= 1;
        if *count == 0 {
            counts.remove(key);
        }
    }
}

#[derive(Debug)]
pub struct CallableReferenceIndex {
    dialect: Dialect,
    spans: HashMap<String, Vec<ByteSpan>>,
}

impl CallableReferenceIndex {
    #[must_use]
    pub fn new(dialect: Dialect, view: &ExpressionView) -> Self {
        let mut spans: HashMap<String, Vec<ByteSpan>> = HashMap::new();
        let mut walk = CallableReferenceWalk::new(dialect, None, |name, span| {
            spans
                .entry(reference_key(dialect, name))
                .or_default()
                .push(span);
        });
        walk.visit(view);
        record_index_visits(walk.visited_nodes);
        drop(walk);
        Self { dialect, spans }
    }

    #[must_use]
    pub fn spans(&self, symbol: &SymbolName) -> &[ByteSpan] {
        self.spans
            .get(&reference_key(self.dialect, symbol.as_str()))
            .map_or(&[], Vec::as_slice)
    }
}

fn callable_reference_target(view: &ExpressionView) -> Option<&ExpressionView> {
    if view.reader_prefixes.contains(&ReaderPrefix::Function) {
        return Some(view);
    }

    let target = callable_accessor_target(view)?;
    Some(target)
}

fn callable_accessor_target(view: &ExpressionView) -> Option<&ExpressionView> {
    (view.kind == ExpressionKind::List).then_some(())?;
    let head = atom_text(view.children.first()?)?;
    let target = view.children.get(1)?;

    matches!(
        common_lisp_callable_accessor_kind(head),
        Some(CallableAccessorKind::Function | CallableAccessorKind::QuotedFunction)
    )
    .then_some(target)
}

fn setf_callable_name_view(view: &ExpressionView) -> Option<&ExpressionView> {
    (view.kind == ExpressionKind::List).then_some(())?;
    let head = view.children.first().and_then(atom_text)?;
    common_lisp_operator_head_eq(head, "setf").then_some(())?;
    view.children
        .get(1)
        .filter(|name| name.kind == ExpressionKind::Atom)
}

fn common_lisp_callable_accessor_kind(head: &str) -> Option<CallableAccessorKind> {
    if common_lisp_operator_head_eq(head, "function") {
        return Some(CallableAccessorKind::Function);
    }

    if matches!(
        head,
        "macro-function" | "compiler-macro-function" | "symbol-function" | "fdefinition"
    ) || common_lisp_operator_head_eq(head, "macro-function")
        || common_lisp_operator_head_eq(head, "compiler-macro-function")
        || common_lisp_operator_head_eq(head, "symbol-function")
        || common_lisp_operator_head_eq(head, "fdefinition")
    {
        return Some(CallableAccessorKind::QuotedFunction);
    }

    None
}

#[derive(Clone, Copy)]
enum CallableAccessorKind {
    Function,
    QuotedFunction,
}

fn list_head(view: &ExpressionView) -> Option<&str> {
    (view.kind == ExpressionKind::List)
        .then_some(view.children.first())
        .flatten()
        .and_then(atom_text)
}

fn function_quote_symbol_matches(dialect: Dialect, candidate: &str, symbol: &str) -> bool {
    match dialect {
        Dialect::CommonLisp => common_lisp_symbol_reference_eq(candidate, symbol),
        _ => candidate == symbol,
    }
}

pub fn collect_quoted_data_references(
    dialect: Dialect,
    view: &ExpressionView,
    symbol: &SymbolName,
    output: &mut Vec<ByteSpan>,
) {
    visit_quoted_data_references(view, &mut || {}, &mut |text, span| {
        if function_quote_symbol_matches(dialect, text, symbol.as_str()) {
            output.push(span);
        }
    });
}

#[derive(Debug)]
pub struct QuotedReferenceIndex {
    dialect: Dialect,
    spans: HashMap<String, Vec<ByteSpan>>,
    visited_nodes: usize,
}

impl QuotedReferenceIndex {
    #[must_use]
    pub fn new(dialect: Dialect, view: &ExpressionView) -> Self {
        let mut spans: HashMap<String, Vec<ByteSpan>> = HashMap::new();
        let mut visited_nodes = 0;
        visit_quoted_data_references(view, &mut || visited_nodes += 1, &mut |text, span| {
            spans
                .entry(reference_key(dialect, text))
                .or_default()
                .push(span);
        });
        record_index_visits(visited_nodes);
        Self {
            dialect,
            spans,
            visited_nodes,
        }
    }

    #[must_use]
    pub fn spans(&self, symbol: &SymbolName) -> &[ByteSpan] {
        self.spans
            .get(&reference_key(self.dialect, symbol.as_str()))
            .map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub const fn visited_nodes(&self) -> usize {
        self.visited_nodes
    }
}

fn reference_key(dialect: Dialect, text: &str) -> String {
    match dialect {
        Dialect::CommonLisp => common_lisp_symbol_reference_needle(text),
        _ => text.to_owned(),
    }
}

fn visit_quoted_data_references(
    view: &ExpressionView,
    visit_node: &mut impl FnMut(),
    visit: &mut impl FnMut(&str, ByteSpan),
) {
    fn walk(
        view: &ExpressionView,
        quoted: bool,
        visit_node: &mut impl FnMut(),
        visit: &mut impl FnMut(&str, ByteSpan),
    ) {
        visit_node();
        let quoted = quoted
            || view
                .reader_prefixes
                .iter()
                .any(|prefix| matches!(prefix, ReaderPrefix::Quote | ReaderPrefix::Quasiquote));
        if quoted && view.kind == ExpressionKind::Atom {
            if let Some(text) = atom_symbol_text(view) {
                visit(text, view.span);
            }
            return;
        }
        let skip_target = !quoted && callable_accessor_target(view).is_some();
        for (index, child) in view.children.iter().enumerate() {
            if !skip_target || index != 1 {
                walk(child, quoted, visit_node, visit);
            }
        }
    }
    walk(view, false, visit_node, visit);
}

pub fn collect_symbol_references(
    dialect: Dialect,
    view: &ExpressionView,
    symbol: &SymbolName,
    source: &str,
    output: &mut Vec<ByteSpan>,
) {
    crate::lexical_scope::collect_unshadowed_symbol_references(
        dialect, view, symbol, source, output,
    );
    collect_function_quote_references(dialect, view, symbol, output);
    collect_quoted_data_references(dialect, view, symbol, output);
}

#[cfg(test)]
mod quoted_index_tests {
    use super::*;
    use paredit_core_syntax::common_lisp::{
        is_local_callable_bound, local_callable_binding_body_scope, local_callable_body_scope,
    };
    use paredit_core_syntax::sexpr::SyntaxTree;

    fn original_quoted_scan(
        dialect: Dialect,
        view: &ExpressionView,
        symbol: &SymbolName,
        quoted: bool,
        output: &mut Vec<ByteSpan>,
    ) {
        let quoted = quoted
            || view
                .reader_prefixes
                .iter()
                .any(|prefix| matches!(prefix, ReaderPrefix::Quote | ReaderPrefix::Quasiquote));
        if quoted && view.kind == ExpressionKind::Atom {
            if atom_symbol_text(view)
                .is_some_and(|name| function_quote_symbol_matches(dialect, name, symbol.as_str()))
            {
                output.push(view.span);
            }
            return;
        }
        let accessor = !quoted && callable_accessor_target(view).is_some();
        for (index, child) in view.children.iter().enumerate() {
            if !accessor || index != 1 {
                original_quoted_scan(dialect, child, symbol, quoted, output);
            }
        }
    }

    fn original_callable_scan(
        dialect: Dialect,
        view: &ExpressionView,
        symbol: &SymbolName,
        local: &[String],
        output: &mut Vec<ByteSpan>,
    ) {
        if let Some(form) =
            list_head(view).and_then(|head| common_lisp_local_callable_form(dialect, head))
        {
            let body = local_callable_body_scope(local, view);
            let binding_body = local_callable_binding_body_scope(form, local, &body);
            if let Some(bindings) = view.children.get(1) {
                for binding in &bindings.children {
                    for child in binding.children.iter().skip(2) {
                        original_callable_scan(dialect, child, symbol, binding_body, output);
                    }
                }
            }
            for child in view.children.iter().skip(2) {
                original_callable_scan(dialect, child, symbol, &body, output);
            }
            return;
        }
        if let Some(target) = callable_reference_target(view) {
            let matches = atom_symbol_text(target)
                .or_else(|| setf_callable_name_view(target).and_then(atom_symbol_text))
                .is_some_and(|name| function_quote_symbol_matches(dialect, name, symbol.as_str()));
            if matches && !is_local_callable_bound(local, symbol.as_str()) {
                output.push(target.span);
                return;
            }
        }
        for child in &view.children {
            original_callable_scan(dialect, child, symbol, local, output);
        }
    }

    #[test]
    fn indexed_quotes_match_individual_scans() {
        let sources = [
            "'foo `(foo ,foo (bar 'foo)) (function 'foo) '(function foo) foo",
            "(let ((foo bar)) '(foo bar)) `(bar ,foo ,@bar) '(|foo| foo pkg:foo)",
        ];
        for dialect in [
            Dialect::CommonLisp,
            Dialect::EmacsLisp,
            Dialect::Scheme,
            Dialect::Clojure,
        ] {
            for source in sources {
                let tree = SyntaxTree::parse_with_dialect(source, dialect)
                    .unwrap_or_else(|error| panic!("{dialect:?}: {error}"));
                let view = tree.root_view();
                let index = QuotedReferenceIndex::new(dialect, &view);
                for name in ["foo", "bar", "FOO", "|foo|", "pkg:foo", "missing"] {
                    let symbol = SymbolName::new(name.to_owned()).unwrap();
                    let mut expected = Vec::new();
                    original_quoted_scan(dialect, &view, &symbol, false, &mut expected);
                    assert_eq!(
                        index.spans(&symbol),
                        expected,
                        "{dialect:?}: {source}: {name}"
                    );
                    let mut single = Vec::new();
                    collect_quoted_data_references(dialect, &view, &symbol, &mut single);
                    assert_eq!(single, expected, "{dialect:?}: {source}: {name}");
                }
            }
        }
    }

    #[test]
    fn indexed_callables_match_individual_scans() {
        let sources = [
            "#'foo (function #'foo) #'(setf foo) (function (setf foo)) #'bar",
            "(flet ((foo () #'foo) (bar () #'foo)) #'foo #'bar #'baz)",
            "(labels ((foo () #'foo) (bar () #'foo)) #'foo #'bar #'baz)",
            "(function (setf (function foo))) (macro-function 'foo)",
        ];
        for dialect in [
            Dialect::CommonLisp,
            Dialect::EmacsLisp,
            Dialect::Scheme,
            Dialect::Clojure,
        ] {
            for source in sources {
                let tree = SyntaxTree::parse_with_dialect(source, dialect)
                    .unwrap_or_else(|error| panic!("{dialect:?}: {error}"));
                let view = tree.root_view();
                let index = CallableReferenceIndex::new(dialect, &view);
                for name in ["foo", "bar", "baz", "FOO", "setf", "function", "missing"] {
                    let symbol = SymbolName::new(name.to_owned()).unwrap();
                    let mut expected = Vec::new();
                    original_callable_scan(dialect, &view, &symbol, &[], &mut expected);
                    assert_eq!(
                        index.spans(&symbol),
                        expected,
                        "{dialect:?}: {source}: {name}"
                    );
                    let mut single = Vec::new();
                    collect_function_quote_references(dialect, &view, &symbol, &mut single);
                    assert_eq!(single, expected, "{dialect:?}: {source}: {name}");
                }
            }
        }
    }
}
