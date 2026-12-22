use super::*;
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{Edit, Path, SyntaxTree};
use paredit_dev_test_support::generate::DIALECTS;

fn fixture(dialect: Dialect, suffix: u16) -> (String, String) {
    let marker = if dialect == Dialect::Janet { "#" } else { ";" };
    let comment = format!("{marker} keep{suffix}\n");
    (
        format!("(left{suffix}(inner{suffix} {comment})right{suffix} tail{suffix})"),
        comment,
    )
}

fn broken_fusing_splice(source: &str, tree: &SyntaxTree) -> String {
    let root = tree.root_view();
    let node = &root.children[0].children[1];
    let open = node.content_span.start().get();
    let close = node.content_span.end().get() - 1;
    format!(
        "{}{}{}",
        &source[..open],
        &source[open + 1..close],
        &source[close + 1..]
    )
}

fn broken_comment_dropping_splice(source: &str, tree: &SyntaxTree) -> String {
    let root = tree.root_view();
    let node = &root.children[0].children[1];
    let children = node
        .children
        .iter()
        .map(|child| child.span.slice(source))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "{} {} {}",
        &source[..node.span.start().get()],
        children,
        &source[node.span.end().get()..]
    )
}

fn retains_forms_and_comment(source: &str, dialect: Dialect, suffix: u16, comment: &str) -> bool {
    let Ok(tree) = SyntaxTree::parse_with_dialect(source, dialect) else {
        return false;
    };
    let root = tree.root_view();
    let Some(form) = root.children.first() else {
        return false;
    };
    let actual: Vec<_> = form
        .children
        .iter()
        .map(|child| child.span.slice(source))
        .collect();
    let expected = [
        format!("left{suffix}"),
        format!("inner{suffix}"),
        format!("right{suffix}"),
        format!("tail{suffix}"),
    ];
    actual == expected && source.contains(comment)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn all_ten_dialects_preserve_adjacent_forms_and_comments(suffix in 0u16..1000) {
        let mut reached = [0usize; 10];
        for (index, dialect) in DIALECTS.into_iter().enumerate() {
            let (source, comment) = fixture(dialect, suffix);
            let tree = SyntaxTree::parse_with_dialect(&source, dialect).unwrap();
            let selection = tree.select_path(&"0.1".parse::<Path>().unwrap()).unwrap();
            let rewritten = Edit::splice(&source, &tree, selection).unwrap();
            prop_assert!(retains_forms_and_comment(&rewritten, dialect, suffix, &comment), "{dialect:?}: {rewritten:?}");
            let broken_fused = broken_fusing_splice(&source, &tree);
            prop_assert!(broken_fused.contains(&comment));
            prop_assert!(SyntaxTree::parse_with_dialect(&broken_fused, dialect).is_ok());
            prop_assert!(!retains_forms_and_comment(&broken_fused, dialect, suffix, &comment));
            let broken_drop_comment = broken_comment_dropping_splice(&source, &tree);
            let restored_comment = format!("{broken_drop_comment}\n{comment}");
            prop_assert!(retains_forms_and_comment(&restored_comment, dialect, suffix, &comment));
            prop_assert!(!retains_forms_and_comment(&broken_drop_comment, dialect, suffix, &comment));
            reached[index] += 1;
        }
        prop_assert_eq!(reached, [1; 10]);
    }

    #[test]
    fn cli_wrapper_fix_preserves_comments_and_adjacent_forms(suffix in 0u16..1000) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("input.lisp");
        let comment = format!("; keep{suffix}\n");
        let source = format!("(left{suffix}(progn {comment} value{suffix})right{suffix})\n");
        fs::write(&file, source).unwrap();
        let output = paredit().args(["inspect", "lint", "--fix", "--rule", "redundant-progn"])
            .arg(&file).output().unwrap();
        prop_assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let rewritten = fs::read_to_string(&file).unwrap();
        let tree = SyntaxTree::parse(&rewritten).unwrap();
        let root = tree.root_view();
        let actual: Vec<_> = root.children[0].children.iter().map(|child| child.span.slice(&rewritten)).collect();
        prop_assert_eq!(actual, vec![format!("left{suffix}"), format!("value{suffix}"), format!("right{suffix}")]);
        prop_assert!(rewritten.contains(&comment));
    }
}

#[test]
fn cli_splice_reaches_all_ten_dialects() {
    let mut reached = [0usize; 10];
    for (index, dialect) in DIALECTS.into_iter().enumerate() {
        let (source, comment) = fixture(dialect, 7);
        let output = paredit()
            .args([
                "edit",
                "splice",
                "--dialect",
                dialect.label(),
                "--path",
                "0.1",
            ])
            .write_stdin(source)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{dialect:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let rewritten = String::from_utf8(output.stdout).unwrap();
        assert!(
            retains_forms_and_comment(&rewritten, dialect, 7, &comment),
            "{dialect:?}: {rewritten:?}"
        );
        reached[index] += 1;
    }
    assert_eq!(reached, [1; 10]);
}

#[test]
fn broken_other_structural_edits_fuse_adjacent_symbols() {
    let source = "(a(b c)d)";
    let tree = SyntaxTree::parse(source).unwrap();
    let first = tree.select_path(&"0.1.0".parse::<Path>().unwrap()).unwrap();
    let last = tree.select_path(&"0.1.1".parse::<Path>().unwrap()).unwrap();
    assert_eq!(Edit::raise(source, &tree, first).unwrap(), "(a b d)");
    assert_eq!(
        Edit::splice_killing_backward(source, &tree, last).unwrap(),
        "(a c d)"
    );
    assert_eq!(
        Edit::splice_killing_forward(source, &tree, last).unwrap(),
        "(a b d)"
    );
}
