use crate::error::InlineResult;

use paredit_core_syntax::sexpr::{Delimiter, ExpressionKind, ExpressionView};

pub fn render_unquoted_source(view: &ExpressionView, input: &str) -> InlineResult<String> {
    Ok(render_literal_expression_from(view, input, 1))
}

fn render_core_literal(view: &ExpressionView, input: &str) -> String {
    match view.kind {
        ExpressionKind::Atom => strip_reader_prefix_source(view),
        ExpressionKind::List => render_list(
            view.delimiter.unwrap_or(Delimiter::Paren),
            view.children
                .iter()
                .map(|child| render_literal_expression(child, input))
                .collect(),
        ),
        ExpressionKind::Root => String::new(),
    }
}

pub fn render_literal_expression(view: &ExpressionView, input: &str) -> String {
    render_literal_expression_from(view, input, 0)
}

fn render_literal_expression_from(
    view: &ExpressionView,
    input: &str,
    prefix_index: usize,
) -> String {
    let mut rendered = String::new();
    for span in view.reader_prefix_spans.iter().skip(prefix_index) {
        rendered.push_str(span.slice(input));
    }
    rendered.push_str(&render_core_literal(view, input));
    rendered
}

pub fn render_list(delimiter: Delimiter, children: Vec<String>) -> String {
    let (open, close) = match delimiter {
        Delimiter::Paren => ('(', ')'),
        Delimiter::Bracket => ('[', ']'),
        Delimiter::Brace => ('{', '}'),
    };
    format!("{}{}{}", open, children.join(" "), close)
}

fn strip_reader_prefix_source(view: &ExpressionView) -> String {
    let Some(text) = &view.text else {
        return String::new();
    };
    text.get(view.symbol_offset..).unwrap_or(text).to_owned()
}
