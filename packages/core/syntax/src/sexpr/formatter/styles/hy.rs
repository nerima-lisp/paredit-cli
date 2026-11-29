use super::{Formatter, ListStyle};

pub(super) fn indent_spec(head: &str) -> Option<(usize, usize)> {
    if matches!(
        head,
        "when" | "unless" | "for" | "for*" | "for/a" | "for/a*" | "while" | "except" | "catch"
    ) || ["def", "let", "with", "fn"]
        .iter()
        .any(|pattern| head.contains(pattern))
    {
        Some((1, 2))
    } else {
        None
    }
}

pub(super) fn style(head: &str) -> Option<ListStyle> {
    if head == "do" {
        return Some(ListStyle::Do);
    }
    indent_spec(head).map(|(distinguished_args, first_arg_offset)| {
        Formatter::distinguished_body_with_compact(
            distinguished_args,
            first_arg_offset,
            Formatter::common_lisp_style_for_head(head).can_compact(),
        )
    })
}
