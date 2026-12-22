//! Explicit construction of test trees without invoking the input parser, and
//! the comparison of what two trees say.

use super::reader_policy::DialectReaderPolicy;
use super::tree::{CommentKind, Node, NodeKind, ReaderPrefixes};
use super::{ByteOffset, ByteSpan, Delimiter, NodeId, ReaderPrefix, SyntaxTree};

const fn span(start: usize, end: usize) -> ByteSpan {
    ByteSpan::new(ByteOffset::new(start), ByteOffset::new(end))
}

/// What a formatter must not change about `tree`: every expression in preorder
/// with its delimiter, reader prefixes, atom text and child count, followed by
/// the comment bodies in order.
///
/// Positions and layout are left out. A line comment is compared as the reader
/// policy trims it; other comments are compared byte for byte. The newline
/// that ends a Racket here string delimits it, and is left out as well.
#[must_use]
pub fn reading(tree: &SyntaxTree) -> Vec<String> {
    let root = tree.root_view();
    let mut pending = vec![&root];
    let mut reading = Vec::new();
    let policy = DialectReaderPolicy::new(tree.dialect);
    while let Some(view) = pending.pop() {
        let atom = view.text.as_deref().map(|text| {
            let atom = &text[view.symbol_offset..];
            if policy.has_here_strings() && atom.starts_with("#<<") {
                atom.strip_suffix('\n').unwrap_or(atom)
            } else {
                atom
            }
        });
        reading.push(format!(
            "{:?} {:?} {:?} {atom:?} {}",
            view.kind,
            view.delimiter,
            view.reader_prefixes,
            view.children.len()
        ));
        pending.extend(view.children.iter().rev());
    }
    reading.extend(tree.comments.iter().map(|comment| {
        let text = if comment.kind == CommentKind::Line {
            policy.trim_line_comment(&comment.text)
        } else {
            &comment.text
        };
        format!("comment {text:?}")
    }));
    reading
}

/// Builds a tree from explicit list and atom operations.
#[derive(Debug)]
pub struct TreeBuilder {
    nodes: Vec<Node>,
    stack: Vec<NodeId>,
    source: String,
}

impl Default for TreeBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl TreeBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self {
            nodes: vec![Node {
                kind: NodeKind::Root,
                delimiter: None,
                reader: None,
                parent: None,
                children: Vec::new(),
                span: span(0, 0),
                open: None,
                close: None,
                symbol_offset: 0,
                opaque_reader_form: false,
            }],
            stack: vec![NodeId::ROOT],
            source: String::new(),
        }
    }

    fn push_node(&mut self, kind: NodeKind, text: &str, prefix: bool) -> NodeId {
        let parent = *self.stack.last().expect("root exists");
        if !self.nodes[parent.get()].children.is_empty() {
            self.source.push(' ');
        }
        let start = self.source.len();
        self.source.push_str(text);
        let id = NodeId::new(self.nodes.len());
        self.nodes[parent.get()].children.push(id);
        self.nodes.push(Node {
            kind,
            delimiter: (kind == NodeKind::List).then_some(Delimiter::Paren),
            reader: if prefix {
                ReaderPrefixes::boxed(vec![ReaderPrefix::Function], vec![span(start, start + 2)])
            } else {
                None
            },
            parent: Some(parent),
            children: Vec::new(),
            span: span(start, self.source.len()),
            open: (kind == NodeKind::List).then_some(ByteOffset::new(start)),
            close: None,
            symbol_offset: if prefix { 2 } else { 0 },
            opaque_reader_form: false,
        });
        id
    }

    pub fn open(&mut self) {
        let id = self.push_node(NodeKind::List, "(", false);
        self.stack.push(id);
    }
    pub fn atom(&mut self, text: &str) {
        self.push_node(NodeKind::Atom, text, false);
    }
    pub fn function_atom(&mut self, text: &str) {
        self.push_node(NodeKind::Atom, &format!("#'{text}"), true);
    }
    pub fn close(&mut self) {
        assert!(self.stack.len() > 1, "no list to close");
        let id = self.stack.pop().expect("open list");
        let end = self.source.len();
        self.source.push(')');
        self.nodes[id.get()].close = Some(ByteOffset::new(end));
        self.nodes[id.get()].span = span(self.nodes[id.get()].span.start().get(), end + 1);
    }
    #[must_use]
    pub fn finish(mut self) -> SyntaxTree {
        assert_eq!(self.stack.len(), 1, "unclosed list");
        self.nodes[0].span = span(0, self.source.len());
        SyntaxTree {
            dialect: crate::dialect::Dialect::Unknown,
            nodes: self.nodes,
            comments: Vec::new(),
            source: self.source,
        }
    }
}

/// Builds a chain of lists containing one atom.
#[must_use]
pub fn nested(depth: usize, leaf: &str) -> SyntaxTree {
    let mut builder = TreeBuilder::new();
    for _ in 0..depth {
        builder.open();
    }
    builder.atom(leaf);
    for _ in 0..depth {
        builder.close();
    }
    builder.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builder_matches_shallow_parser() {
        let mut builder = TreeBuilder::new();
        builder.open();
        builder.atom("flet");
        builder.open();
        builder.close();
        builder.function_atom("foo");
        builder.close();
        assert_eq!(
            builder.finish(),
            SyntaxTree::parse("(flet () #'foo)").expect("parse")
        );
    }
}
