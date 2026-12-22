use super::*;

mod edit;
mod error;
mod format_idempotence;
mod formatter;
mod janet_indent;
mod parser;
mod property;
mod tree;

fn parse_path(path: &str) -> ExpressionPath {
    path.parse().expect("valid path")
}

fn deep_tree(depth: usize, comb: bool, quoted: bool, leaf: &str) -> SyntaxTree {
    use super::tree::{Node, NodeKind, ReaderPrefixes};
    use super::types::{ByteOffset, ByteSpan, Delimiter, NodeId};

    let open = if comb { "(target " } else { "(" };
    let prefix = if quoted { "'" } else { "" };
    let source = format!("{}{prefix}{leaf}{}", open.repeat(depth), ")".repeat(depth));
    let span = |start, end| ByteSpan::new(ByteOffset::new(start), ByteOffset::new(end));
    let mut nodes = vec![Node {
        kind: NodeKind::Root,
        delimiter: None,
        reader: None,
        parent: None,
        children: Vec::new(),
        span: span(0, source.len()),
        open: None,
        close: None,
        symbol_offset: 0,
        opaque_reader_form: false,
    }];
    let mut parent = NodeId::ROOT;
    for index in 0..depth {
        let start = index * open.len();
        let close = source.len() - 1 - index;
        let id = NodeId::new(nodes.len());
        nodes[parent.get()].children.push(id);
        nodes.push(Node {
            kind: NodeKind::List,
            delimiter: Some(Delimiter::Paren),
            reader: None,
            parent: Some(parent),
            children: Vec::new(),
            span: span(start, close + 1),
            open: Some(ByteOffset::new(start)),
            close: Some(ByteOffset::new(close)),
            symbol_offset: 0,
            opaque_reader_form: false,
        });
        parent = id;
        if comb {
            let atom = NodeId::new(nodes.len());
            nodes[parent.get()].children.push(atom);
            nodes.push(Node {
                kind: NodeKind::Atom,
                delimiter: None,
                reader: None,
                parent: Some(parent),
                children: Vec::new(),
                span: span(start + 1, start + 7),
                open: None,
                close: None,
                symbol_offset: 0,
                opaque_reader_form: false,
            });
        }
    }
    let start = depth * open.len();
    let id = NodeId::new(nodes.len());
    nodes[parent.get()].children.push(id);
    nodes.push(Node {
        kind: NodeKind::Atom,
        delimiter: None,
        reader: if quoted {
            ReaderPrefixes::boxed(vec![ReaderPrefix::Quote], vec![span(start, start + 1)])
        } else {
            None
        },
        parent: Some(parent),
        children: Vec::new(),
        span: span(start, start + prefix.len() + leaf.len()),
        open: None,
        close: None,
        symbol_offset: u32::from(quoted),
        opaque_reader_form: false,
    });
    SyntaxTree {
        dialect: crate::dialect::Dialect::Unknown,
        nodes,
        comments: Vec::new(),
        source,
    }
}
