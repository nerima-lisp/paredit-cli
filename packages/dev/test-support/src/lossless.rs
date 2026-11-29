use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{Delimiter, ExpressionKind, ExpressionView, SyntaxTree};

/// Reconstructs a tree from node text, delimiters and recorded trivia.
///
/// Prefix regions and parser-classified comments are copied from the source:
/// the public tree does not expose a complete token stream for either region.
pub fn emit(tree: &SyntaxTree, dialect: Dialect) -> Result<String, String> {
    let source = tree.source();
    let comments: Vec<_> = tree
        .comments()
        .map(|comment| comment.span().as_range())
        .collect();
    let mut output = String::new();
    emit_node(&tree.root_view(), source, dialect, &comments, &mut output)?;
    Ok(output)
}

fn emit_trivia(
    source: &str,
    dialect: Dialect,
    comments: &[std::ops::Range<usize>],
    range: std::ops::Range<usize>,
    output: &mut String,
) -> Result<(), String> {
    let mut pos = range.start;
    while pos < range.end {
        if let Some(comment) = comments.iter().find(|comment| comment.start == pos) {
            if comment.end > range.end || comment.end <= pos {
                return Err(format!("comment crosses trivia boundary at {pos}"));
            }
            output.push_str(&source[pos..comment.end]);
            pos = comment.end;
        } else {
            let byte = source.as_bytes()[pos];
            if !byte.is_ascii_whitespace()
                && !(byte == b',' && matches!(dialect, Dialect::Clojure | Dialect::Carp))
            {
                return Err(format!(
                    "non-trivia byte at {pos}: {:?}",
                    &source[range.clone()]
                ));
            }
            output.push(char::from(byte));
            pos += 1;
        }
    }
    Ok(())
}

fn emit_node(
    node: &ExpressionView,
    source: &str,
    dialect: Dialect,
    comments: &[std::ops::Range<usize>],
    output: &mut String,
) -> Result<(), String> {
    node.span
        .validate_against(source)
        .map_err(|error| error.to_string())?;
    if node.kind == ExpressionKind::Atom {
        output.push_str(node.text.as_deref().ok_or("atom has no text")?);
        return Ok(());
    }
    let (start, end) = if node.kind == ExpressionKind::Root {
        (node.span.start().get(), node.span.end().get())
    } else {
        let (open, close) = match node.delimiter.ok_or("list has no delimiter")? {
            Delimiter::Paren => (b'(', b')'),
            Delimiter::Bracket => (b'[', b']'),
            Delimiter::Brace => (b'{', b'}'),
        };
        let open_at = node.content_span.start().get();
        let close_at = node
            .span
            .end()
            .get()
            .checked_sub(1)
            .ok_or("empty list span")?;
        if open_at < node.span.start().get()
            || open_at >= close_at
            || source.as_bytes().get(open_at) != Some(&open)
            || source.as_bytes().get(close_at) != Some(&close)
        {
            return Err(format!("invalid delimiters in {:?}", node.span));
        }
        output.push_str(&source[node.span.start().get()..=open_at]);
        (open_at + 1, close_at)
    };
    let mut cursor = start;
    for child in &node.children {
        child
            .span
            .validate_against(source)
            .map_err(|error| error.to_string())?;
        let child_start = child.span.start().get();
        let child_end = child.span.end().get();
        if child_start < cursor || child_end > end {
            return Err(format!(
                "invalid child span {:?} in {:?}",
                child.span, node.span
            ));
        }
        emit_trivia(source, dialect, comments, cursor..child_start, output)?;
        emit_node(child, source, dialect, comments, output)?;
        cursor = child_end;
    }
    emit_trivia(source, dialect, comments, cursor..end, output)?;
    if node.kind == ExpressionKind::List {
        output.push(char::from(source.as_bytes()[end]));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_a_dropped_child_instead_of_copying_it_as_trivia() {
        let tree = SyntaxTree::parse_with_dialect("(a b)", Dialect::CommonLisp).unwrap();
        let mut root = tree.root_view();
        root.children[0].children.remove(0);
        let error = emit_node(
            &root,
            tree.source(),
            Dialect::CommonLisp,
            &[],
            &mut String::new(),
        )
        .unwrap_err();
        assert!(error.contains("non-trivia byte"), "{error}");
    }

    #[test]
    fn rejects_child_span_inside_utf8_character() {
        use paredit_core_syntax::sexpr::{ByteOffset, ByteSpan};
        let tree = SyntaxTree::parse_with_dialect("(é)", Dialect::CommonLisp).unwrap();
        let mut root = tree.root_view();
        root.children[0].children[0].span = ByteSpan::new(ByteOffset::new(2), ByteOffset::new(3));
        assert!(
            emit_node(
                &root,
                tree.source(),
                Dialect::CommonLisp,
                &[],
                &mut String::new()
            )
            .is_err()
        );
    }
}
