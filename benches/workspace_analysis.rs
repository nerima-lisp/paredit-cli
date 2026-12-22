use std::hint::black_box;
use std::path::PathBuf;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::SyntaxTree;
use paredit_feature_remove_unused::definition_report::domain::{
    build_parsed_definition_file, collect_unused_definition_candidates,
};

fn workspace_analysis(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("workspace_unused_definitions");
    for count in [50, 200, 800] {
        let source = (0..count)
            .map(|index| format!("(defun item-{index} () nil)\n"))
            .collect::<String>();
        let tree = SyntaxTree::parse_with_dialect(&source, Dialect::CommonLisp).unwrap();
        let file = build_parsed_definition_file(
            PathBuf::from("workspace.lisp"),
            Dialect::CommonLisp,
            &tree,
            &source,
        )
        .unwrap();
        group.bench_with_input(BenchmarkId::from_parameter(count), &file, |bench, file| {
            bench.iter(|| {
                black_box(collect_unused_definition_candidates(std::slice::from_ref(file)).unwrap())
            });
        });
    }
    group.finish();
}

criterion_group!(benches, workspace_analysis);
criterion_main!(benches);
