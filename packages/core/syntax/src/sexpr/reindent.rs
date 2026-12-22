//! Re-indentation that keeps the author's line breaks.
//!
//! This is deliberately not `edit format`. The formatter decides *where the
//! line breaks go*; this decides only *how far each existing line is pushed
//! in*, which is what `C-M-q` does in Emacs and what `paredit-newline` needs
//! after it inserts a break. Running the formatter instead would rewrap the
//! whole definition, so a one-character insertion would arrive in review as a
//! twenty-line diff.
//!
//! The convention implemented here is `lisp-indent-function`'s, and it is one
//! rule plus a table:
//!
//! - A form whose head is a **body form** — `defun`, `let`, `when`, … —
//!   indents its body one unit past the form's own column, and the
//!   distinguished arguments that precede the body two units past it.
//! - Any other form aligns its arguments under its **first argument** when
//!   that argument shares the head's line, and one column past the open
//!   delimiter when it does not.
//!
//! [`crate::sexpr::body_form_distinguished`] is the table, published so the
//! `inspect indentation` report measures deviation from the same convention
//! this command produces. Two copies of it would be two conventions.

use super::navigation::is_string_atom;
use super::tree::{NodeKind, SyntaxTree};
use super::types::{ByteOffset, ByteSpan, NodeId};

/// Heads whose body Emacs indents by one unit, paired with how many
/// distinguished arguments precede that body.
///
/// The count is what `lisp-indent-function` calls the form's "number of
/// distinguished arguments": `defun` has two (name and lambda list), `when` has
/// one (the test), `progn` has none.
const BODY_FORMS: [(&str, usize); 71] = [
    // ── Definition forms ──
    ("defun", 2),
    ("defmacro", 2),
    ("defmethod", 2),
    ("defgeneric", 2),
    ("defclass", 3),
    ("define-condition", 3),
    // ── Lambda ──
    ("lambda", 1),
    ("named-lambda", 2),
    // ── Binding forms ──
    ("let", 1),
    ("let*", 1),
    ("flet", 1),
    ("labels", 1),
    ("generic-flet", 1),
    ("generic-labels", 1),
    ("macrolet", 1),
    ("compiler-macrolet", 1),
    ("symbol-macrolet", 1),
    ("handler-bind", 1),
    ("restart-bind", 1),
    // ── Control flow ──
    ("when", 1),
    ("unless", 1),
    ("block", 1),
    ("catch", 1),
    ("unwind-protect", 1),
    ("eval-when", 1),
    ("locally", 1),
    // ── Iteration ──
    ("dolist", 1),
    ("dotimes", 1),
    ("do", 2),
    ("do*", 2),
    ("prog", 2),
    ("prog*", 2),
    // ── Clause forms ──
    ("case", 1),
    ("ecase", 1),
    ("ccase", 1),
    ("typecase", 1),
    ("etypecase", 1),
    ("ctypecase", 1),
    ("handler-case", 1),
    // ── progn-like ──
    ("progn", 0),
    ("prog1", 1),
    ("prog2", 2),
    // ── with-* macros ──
    ("with-open-file", 1),
    ("with-open-stream", 1),
    ("with-input-from-string", 1),
    ("with-output-to-string", 1),
    ("with-hash-table-iterator", 1),
    ("with-package-iterator", 1),
    ("with-slots", 2),
    ("with-accessors", 2),
    ("with-compilation-unit", 1),
    ("with-standard-io-syntax", 1),
    ("with-condition-restarts", 2),
    // ── Value binding ──
    ("multiple-value-bind", 2),
    ("destructuring-bind", 2),
    ("multiple-value-call", 1),
    ("multiple-value-prog1", 1),
    ("progv", 2),
    // ── Emacs Lisp ──
    ("defvar", 2),
    ("defconst", 2),
    ("defcustom", 2),
    ("defgroup", 2),
    ("defalias", 2),
    ("defvaralias", 2),
    ("save-excursion", 0),
    ("save-restriction", 0),
    ("save-current-buffer", 0),
    ("track-mouse", 0),
    ("while", 1),
    ("with-current-buffer", 1),
    ("condition-case", 2),
];

const IF_FORMS: [&str; 3] = ["if", "if-let", "if-let*"];

/// How many distinguished arguments `head` takes before its body, or `None`
/// when the Emacs convention gives it no special layout.
#[must_use]
pub fn body_form_distinguished(head: &str) -> Option<usize> {
    BODY_FORMS
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(head))
        .map(|(_, distinguished)| *distinguished)
}

impl SyntaxTree {
    /// Returns the document with every line inside `span` re-indented.
    ///
    /// The span's own first line is left where it is: its column is set by
    /// whatever encloses the span, which is outside what this is being asked to
    /// change.
    #[must_use]
    pub fn reindent(&self, span: ByteSpan, indent: usize) -> String {
        self.reindent_impl::<false>(span, indent).0
    }

    /// Returns the reindented source and the amount of traversal work performed.
    #[must_use]
    pub fn reindent_with_steps(&self, span: ByteSpan, indent: usize) -> (String, usize) {
        self.reindent_impl::<true>(span, indent)
    }

    fn reindent_impl<const COUNT: bool>(&self, span: ByteSpan, indent: usize) -> (String, usize) {
        let source = self.source();
        let indent = indent.max(1);
        let lines = LineIndex::new(source);
        let mut deltas = vec![0isize; lines.count()];
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        let mut locator = LineLocator::<COUNT>::new(self);

        for line in 0..lines.count() {
            if COUNT {
                locator.steps += 1;
            }
            let start = lines.start(line);
            let Some(content) = content_offset(source, start) else {
                continue;
            };
            // The first line of the span keeps its position; later lines that
            // begin past the span belong to whatever follows it.
            if content <= span.start().get() || content >= span.end().get() {
                continue;
            }
            let location = locator.at(content);
            let Some(column) = self.target_column(content, indent, &lines, &deltas, location)
            else {
                continue;
            };

            let current = source[start..content].chars().count();
            if column != current {
                edits.push((start, content, " ".repeat(column)));
            }
            deltas[line] = column as isize - current as isize;
        }

        let mut output = String::with_capacity(source.len());
        let mut cursor = 0;
        for (start, end, replacement) in edits {
            output.push_str(&source[cursor..start]);
            output.push_str(&replacement);
            cursor = end;
        }
        output.push_str(&source[cursor..]);
        if COUNT {
            locator.steps += source.len() + output.len();
        }
        (output, locator.steps)
    }

    /// Returns the document with the top-level form containing `offset`
    /// re-indented, or the document unchanged when the offset is between forms.
    #[must_use]
    pub fn reindent_form_at(&self, offset: usize, indent: usize) -> String {
        match self.top_level_span_containing(offset) {
            Some(span) => self.reindent(span, indent),
            None => self.source().to_owned(),
        }
    }

    /// The span of the root-level form containing `offset`.
    #[must_use]
    pub fn top_level_span_containing(&self, offset: usize) -> Option<ByteSpan> {
        self.root_children()
            .iter()
            .map(|node_id| self.node(*node_id).span)
            .find(|span| span.start().get() <= offset && offset <= span.end().get())
    }

    /// The column the Emacs convention puts the line beginning at `content` in,
    /// or `None` when the line is not the convention's to place.
    fn target_column(
        &self,
        content: usize,
        indent: usize,
        lines: &LineIndex,
        deltas: &[isize],
        location: LineLocation,
    ) -> Option<usize> {
        let offset = ByteOffset::new(content);
        if let Some(comment) = location
            .comment
            .and_then(|i| self.comments.get(i))
            .filter(|comment| comment.span.contains(offset))
        {
            if comment.span.start() != offset || comment.text.starts_with(";;;") {
                return None;
            }
        } else if let Some(literal) = location.innermost {
            let node = self.node(literal);
            if is_string_atom(node, self)
                && !location.reader_prefix
                && node.span.start().get() < content
            {
                return None;
            }
        }

        let list = location.enclosing?;
        let node = self.node(list);
        let open = node.open?;
        let base = column_at(open.get(), lines, deltas)?;

        let head_child = node.children.first().copied();
        let head = head_child.filter(|child| {
            let child = self.node(*child);
            child.kind == NodeKind::Atom
                && lines.line_of(child.span.start().get()) == lines.line_of(open.get())
        });
        let head_text = head.and_then(|child| {
            self.node(child)
                .span
                .slice(self.source())
                .get(self.node(child).symbol_offset as usize..)
        });

        if head_text.is_some_and(|head| {
            IF_FORMS
                .iter()
                .any(|if_form| if_form.eq_ignore_ascii_case(head))
        }) {
            return Some(match location.child_position {
                Some(1 | 2) => base + indent * 2,
                _ => base + indent,
            });
        }

        if let Some(distinguished) = head_text.and_then(body_form_distinguished) {
            return Some(match location.child_position {
                Some(index) if index >= 1 && index <= distinguished => base + indent * 2,
                _ => base + indent,
            });
        }

        // A form the table does not know aligns under its first argument, but
        // only when that argument shares the head's line; otherwise everything
        // sits one column past the open delimiter.
        if head.is_some() {
            if let Some(first_argument) = node.children.get(1) {
                let start = self.node(*first_argument).span.start().get();
                if lines.line_of(start) == lines.line_of(open.get()) {
                    return column_at(start, lines, deltas);
                }
            }
        }
        Some(base + 1)
    }
}

struct LineLocator<'a, const COUNT: bool> {
    tree: &'a SyntaxTree,
    pending: Vec<NodeId>,
    active: Vec<NodeId>,
    lists: Vec<usize>,
    positions: Vec<usize>,
    comment_cursor: usize,
    reader_prefixes: Vec<bool>,
    steps: usize,
}

#[derive(Debug, PartialEq, Eq)]
struct LineLocation {
    innermost: Option<NodeId>,
    enclosing: Option<NodeId>,
    child_position: Option<usize>,
    comment: Option<usize>,
    reader_prefix: bool,
}

impl<'a, const COUNT: bool> LineLocator<'a, COUNT> {
    fn new(tree: &'a SyntaxTree) -> Self {
        let mut positions = vec![0; tree.nodes.len()];
        let mut reader_prefixes = vec![false; tree.source().len()];
        for node in &tree.nodes {
            for (position, child) in node.children.iter().enumerate() {
                positions[child.get()] = position;
            }
            for span in node.reader_prefix_spans() {
                reader_prefixes[span.as_range()].fill(true);
            }
        }
        Self {
            tree,
            pending: tree.root_children().iter().rev().copied().collect(),
            active: Vec::new(),
            lists: Vec::new(),
            positions,
            comment_cursor: 0,
            reader_prefixes,
            steps: if COUNT { tree.nodes.len() * 2 } else { 0 },
        }
    }

    fn pop(&mut self) {
        if COUNT {
            self.steps += 1;
        }
        if self.active.pop().is_some() && self.lists.last() == Some(&self.active.len()) {
            self.lists.pop();
        }
    }

    fn at(&mut self, offset: usize) -> LineLocation {
        let offset = ByteOffset::new(offset);
        while self.comment_cursor < self.tree.comments.len()
            && self.tree.comments[self.comment_cursor].span.start() <= offset
        {
            self.comment_cursor += 1;
            if COUNT {
                self.steps += 1;
            }
        }
        while let Some(&id) = self.pending.last() {
            let node = self.tree.node(id);
            if node.span.start() > offset {
                break;
            }
            self.pending.pop();
            if COUNT {
                self.steps += 1;
            }
            if node.parent.is_some_and(|parent| {
                parent != NodeId::ROOT && !self.tree.node(parent).span.contains(offset)
            }) {
                continue;
            }
            while self.active.last().copied().unwrap_or(NodeId::ROOT)
                != node.parent.unwrap_or(NodeId::ROOT)
            {
                self.pop();
            }
            if !node.span.contains(offset) {
                continue;
            }
            self.active.push(id);
            if node.kind == NodeKind::List {
                self.lists.push(self.active.len() - 1);
            }
            self.pending.extend(node.children.iter().rev().copied());
        }
        while self
            .active
            .last()
            .is_some_and(|id| !self.tree.node(*id).span.contains(offset))
        {
            self.pop();
        }
        let list_index = self.lists.iter().rev().copied().find(|index| {
            if COUNT {
                self.steps += 1;
            }
            self.tree
                .node(self.active[*index])
                .open
                .is_some_and(|open| open < offset)
        });
        let enclosing = list_index.map(|index| self.active[index]);
        let child_position = list_index
            .and_then(|index| self.active.get(index + 1))
            .and_then(|child| {
                (self.tree.node(*child).span.start() == offset)
                    .then_some(self.positions[child.get()])
            });
        LineLocation {
            innermost: self.active.last().copied(),
            enclosing,
            child_position,
            comment: self.comment_cursor.checked_sub(1),
            reader_prefix: self
                .reader_prefixes
                .get(offset.get())
                .copied()
                .unwrap_or(false),
        }
    }
}

/// The offset of the first non-whitespace byte on the line beginning at
/// `start`, or `None` when the line is blank.
fn content_offset(source: &str, start: usize) -> Option<usize> {
    let rest = source.get(start..)?;
    let line = rest.split('\n').next().unwrap_or(rest);
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    (indent < line.trim_end_matches('\r').len()).then_some(start + indent)
}

/// The column of `offset` after the indentation changes recorded so far.
fn column_at(offset: usize, lines: &LineIndex, deltas: &[isize]) -> Option<usize> {
    let line = lines.line_of(offset);
    let original = lines.column_of(offset);
    usize::try_from(original as isize + deltas.get(line).copied().unwrap_or(0)).ok()
}

/// Line starts, so a column can be found without rescanning the document.
struct LineIndex {
    starts: Vec<usize>,
    line_at: Vec<usize>,
    column_at: Vec<usize>,
}

impl LineIndex {
    fn new(source: &str) -> Self {
        let mut starts = vec![0usize];
        starts.extend(
            source
                .bytes()
                .enumerate()
                .filter(|(_, byte)| *byte == b'\n')
                .map(|(index, _)| index + 1),
        );
        let mut line_at = vec![0; source.len() + 1];
        let mut column_at = vec![0; source.len() + 1];
        let mut line = 0;
        let mut column = 0;
        for (offset, ch) in source.char_indices() {
            for index in offset..offset + ch.len_utf8() {
                line_at[index] = line;
                column_at[index] = column;
            }
            if ch == '\n' {
                line += 1;
                column = 0;
            } else {
                column += 1;
            }
        }
        line_at[source.len()] = line;
        column_at[source.len()] = column;
        Self {
            starts,
            line_at,
            column_at,
        }
    }

    // Not `const`: `Vec::len` is only const from 1.87 and the MSRV is 1.85.
    fn count(&self) -> usize {
        self.starts.len()
    }

    fn start(&self, line: usize) -> usize {
        self.starts[line]
    }

    fn line_of(&self, offset: usize) -> usize {
        self.line_at[offset]
    }

    fn column_of(&self, offset: usize) -> usize {
        self.column_at[offset]
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn line_locator_matches_tree_navigation_at_every_boundary() {
        for source in [
            "(a (b c) d)\n(x y)\n",
            "(a\n #|inside\n  comment|#\n '((b\n c))\n \"long\n string\")",
            "(x)(y) ; comment\n z",
            "(λ 日本語\n  (😀\n   x))",
        ] {
            let tree = SyntaxTree::parse(source).unwrap();
            let mut locator = LineLocator::<false>::new(&tree);
            for offset in 0..=source.len() {
                if !source.is_char_boundary(offset) {
                    continue;
                }
                let expected = tree.innermost_node_at(offset);
                let mut current = expected;
                while let Some(id) = current {
                    let node = tree.node(id);
                    if node.kind == NodeKind::List
                        && node.open.is_some_and(|open| open.get() < offset)
                    {
                        break;
                    }
                    current = node.parent;
                }
                let location = locator.at(offset);
                assert_eq!(
                    (location.innermost, location.enclosing),
                    (expected, current),
                    "source {source:?}, offset {offset}"
                );
            }
        }
    }

    fn reindent(source: &str) -> String {
        let tree = SyntaxTree::parse(source).unwrap();
        tree.reindent_form_at(0, 2)
    }

    #[test]
    fn a_defun_body_lands_at_two_spaces() {
        assert_eq!(
            reindent("(defun f (x)\n        (list x))\n"),
            "(defun f (x)\n  (list x))\n"
        );
    }

    #[test]
    fn a_distinguished_argument_lands_at_four_spaces() {
        assert_eq!(
            reindent("(defun f\n  (x)\n      (list x))\n"),
            "(defun f\n    (x)\n  (list x))\n"
        );
    }

    #[test]
    fn emacs_lisp_buffer_and_conditional_forms_match_indent_region() {
        assert_eq!(
            reindent("(with-current-buffer buffer\n          (foo)\n          (bar))\n"),
            "(with-current-buffer buffer\n  (foo)\n  (bar))\n"
        );
        assert_eq!(
            reindent(
                "(if-let ((buffer (get-buffer \"x\")))\n        (move-overlay overlay 1 2 buffer)\n        (delete-overlay overlay))\n"
            ),
            "(if-let ((buffer (get-buffer \"x\")))\n    (move-overlay overlay 1 2 buffer)\n  (delete-overlay overlay))\n"
        );
        assert_eq!(
            reindent("(if-let* ((a 1) (b 2))\n        (foo)\n        (bar))\n"),
            "(if-let* ((a 1) (b 2))\n    (foo)\n  (bar))\n"
        );
    }

    #[test]
    fn a_call_aligns_under_its_first_argument() {
        assert_eq!(
            reindent("(list alpha\n  beta)\n"),
            "(list alpha\n      beta)\n"
        );
    }

    #[test]
    fn a_call_whose_head_stands_alone_indents_by_one() {
        assert_eq!(reindent("(list\n     alpha)\n"), "(list\n alpha)\n");
    }

    #[test]
    fn nesting_composes_because_the_outer_line_moves_first() {
        assert_eq!(
            reindent("(defun f (x)\n      (when x\n            (list x)))\n"),
            "(defun f (x)\n  (when x\n    (list x)))\n"
        );
    }

    #[test]
    fn an_already_conventional_form_is_returned_byte_identical() {
        let source = "(defun f (x)\n  (when x\n    (list x)))\n";
        assert_eq!(reindent(source), source);
    }

    #[test]
    fn a_multi_line_string_keeps_its_own_layout() {
        let source = "(defun f ()\n      \"line one\nline two\")\n";
        assert_eq!(reindent(source), "(defun f ()\n  \"line one\nline two\")\n");
    }

    #[test]
    fn an_own_line_comment_moves_with_the_body_but_a_heading_does_not() {
        assert_eq!(
            reindent("(defun f ()\n        ;; note\n  (list))\n"),
            "(defun f ()\n  ;; note\n  (list))\n"
        );
        let heading = "(defun f ()\n;;; heading\n  (list))\n";
        assert_eq!(reindent(heading), heading);
    }

    #[test]
    fn a_binding_list_aligns_under_its_first_element() {
        assert_eq!(
            reindent("(let ((x 1)\n            (y 2))\n  x)\n"),
            "(let ((x 1)\n      (y 2))\n  x)\n"
        );
    }

    #[test]
    fn reindent_is_idempotent() {
        let once = reindent("(defun f (x)\n   (when x\n       (list x)))\n");
        assert_eq!(reindent(&once), once);
    }

    #[test]
    fn a_form_the_offset_misses_leaves_the_document_alone() {
        let source = "(a)\n\n(b)\n";
        let tree = SyntaxTree::parse(source).unwrap();
        assert_eq!(tree.reindent_form_at(4, 2), source);
    }
}
