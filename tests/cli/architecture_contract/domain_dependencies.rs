use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use syn::visit::{self, Visit};
use syn::{Item, UseTree};

type Name = Vec<String>;

#[derive(Default)]
struct Module {
    imports: Vec<(String, Name)>,
    definitions: BTreeSet<String>,
    paths: Vec<Name>,
    inline_domain: bool,
}

type Modules = BTreeMap<Name, Module>;

fn ident(ident: &syn::Ident) -> String {
    ident.to_string().trim_start_matches("r#").to_owned()
}

fn flatten_use(tree: &UseTree, prefix: &mut Name, output: &mut Vec<(String, Name)>) {
    match tree {
        UseTree::Path(path) => {
            prefix.push(ident(&path.ident));
            flatten_use(&path.tree, prefix, output);
            prefix.pop();
        }
        UseTree::Name(name) => {
            let name = ident(&name.ident);
            let mut target = prefix.clone();
            if name != "self" {
                target.push(name.clone());
            }
            let binding = if name == "self" {
                prefix.last().cloned().unwrap_or(name)
            } else {
                name
            };
            output.push((binding, target));
        }
        UseTree::Rename(rename) => {
            let mut target = prefix.clone();
            let name = ident(&rename.ident);
            if name != "self" {
                target.push(name);
            }
            output.push((ident(&rename.rename), target));
        }
        UseTree::Glob(_) => output.push(("*".to_owned(), prefix.clone())),
        UseTree::Group(group) => {
            for item in &group.items {
                flatten_use(item, prefix, output);
            }
        }
    }
}

struct Collector<'a> {
    module: &'a mut Module,
    block_depth: usize,
}

struct InlineFinder(bool);

impl<'ast> Visit<'ast> for InlineFinder {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if item.content.is_some() && ident(&item.ident) == "domain" {
            self.0 = true;
        }
        visit::visit_item_mod(self, item);
    }
}

impl<'ast> Visit<'ast> for Collector<'_> {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if self.block_depth > 0 {
            if item.content.is_some() && ident(&item.ident) == "domain" {
                self.module.inline_domain = true;
            }
            visit::visit_item_mod(self, item);
        }
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        self.block_depth += 1;
        visit::visit_block(self, block);
        self.block_depth -= 1;
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        let mut imports = Vec::new();
        flatten_use(&item.tree, &mut Vec::new(), &mut imports);
        if self.block_depth == 0 {
            self.module.imports.extend(imports);
        } else {
            self.module
                .paths
                .extend(imports.into_iter().map(|(_, path)| path));
        }
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        self.module.paths.push(
            path.segments
                .iter()
                .map(|part| ident(&part.ident))
                .collect(),
        );
        visit::visit_path(self, path);
    }

    fn visit_macro(&mut self, item: &'ast syn::Macro) {
        fn tokens(stream: proc_macro2::TokenStream, paths: &mut Vec<Name>) {
            let mut path = Vec::new();
            for token in stream {
                match token {
                    proc_macro2::TokenTree::Ident(name) => {
                        path.push(name.to_string().trim_start_matches("r#").to_owned());
                    }
                    proc_macro2::TokenTree::Punct(punct) if punct.as_char() == ':' => {}
                    proc_macro2::TokenTree::Group(group) => {
                        if !path.is_empty() {
                            paths.push(std::mem::take(&mut path));
                        }
                        tokens(group.stream(), paths);
                    }
                    _ => {
                        if !path.is_empty() {
                            paths.push(std::mem::take(&mut path));
                        }
                    }
                }
            }
            if !path.is_empty() {
                paths.push(path);
            }
        }
        tokens(item.tokens.clone(), &mut self.module.paths);
        visit::visit_macro(self, item);
    }
}

fn collect_items(modules: &mut Modules, name: &Name, items: &[Item]) {
    let module = modules.entry(name.clone()).or_default();
    for item in items {
        let definition = match item {
            Item::Mod(item) => Some(&item.ident),
            Item::Struct(item) => Some(&item.ident),
            Item::Enum(item) => Some(&item.ident),
            Item::Union(item) => Some(&item.ident),
            Item::Fn(item) => Some(&item.sig.ident),
            Item::Type(item) => Some(&item.ident),
            Item::Trait(item) => Some(&item.ident),
            Item::Const(item) => Some(&item.ident),
            Item::Static(item) => Some(&item.ident),
            _ => None,
        };
        if let Some(definition) = definition {
            module.definitions.insert(ident(definition));
        }
    }
    if name
        .iter()
        .skip(1)
        .any(|part| part == "domain" || part.starts_with("domain_"))
    {
        let mut collector = Collector {
            module,
            block_depth: 0,
        };
        for item in items {
            collector.visit_item(item);
        }
    } else {
        let mut inline = InlineFinder(false);
        for item in items {
            inline.visit_item(item);
            if let Item::Use(item) = item {
                flatten_use(&item.tree, &mut Vec::new(), &mut module.imports);
            }
        }
        module.inline_domain |= inline.0;
    }
    for item in items {
        if let Item::Mod(item) = item {
            if let Some((_, children)) = &item.content {
                let mut child = name.clone();
                child.push(ident(&item.ident));
                if ident(&item.ident) == "domain" {
                    modules.entry(child.clone()).or_default().inline_domain = true;
                }
                collect_items(modules, &child, children);
            }
        }
    }
}

fn module_name(crate_name: &str, relative: &Path) -> Name {
    let mut name = vec![crate_name.to_owned()];
    let mut parts = relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    let file = parts.pop().expect("source file");
    name.extend(parts);
    let stem = file.strip_suffix(".rs").expect("Rust file");
    if !matches!(stem, "lib" | "main" | "mod") {
        name.push(stem.to_owned());
    }
    name
}

fn absolute(modules: &Modules, module: &[String], path: &[String]) -> Name {
    let mut base = module.to_vec();
    let mut index = 0;
    if path.first().is_some_and(|part| part == "crate") {
        base.truncate(1);
        index = 1;
    } else if path.first().is_some_and(|part| part == "self") {
        index = 1;
    } else if path.first().is_some_and(|part| {
        part.starts_with("paredit_")
            || matches!(part.as_str(), "std" | "core" | "alloc" | "proptest")
            || modules.contains_key(&vec![part.clone()])
    }) {
        base.clear();
    }
    while path.get(index).is_some_and(|part| part == "super") {
        if base.len() > 1 {
            base.pop();
        }
        index += 1;
    }
    base.extend_from_slice(&path[index..]);
    base
}

fn reaches_usecase(
    modules: &Modules,
    module: &[String],
    path: &[String],
    max_depth: usize,
) -> bool {
    let initial = absolute(modules, module, path);
    let limit = initial.len() + max_depth + 8;
    let mut queue = VecDeque::from([initial]);
    let mut visited = BTreeSet::new();
    while let Some(current) = queue.pop_front() {
        if !visited.insert(current.clone()) {
            continue;
        }
        if visited.len() > 512 || current.len() > limit {
            return true;
        }
        if current.iter().any(|part| part == "usecase") {
            return true;
        }
        for split in 1..current.len() {
            let scope = &current[..split];
            let Some(definitions) = modules.get(scope) else {
                continue;
            };
            let component = &current[split];
            if definitions.definitions.contains(component) {
                continue;
            }
            let has_explicit = definitions
                .imports
                .iter()
                .any(|(binding, _)| binding == component);
            for (binding, target) in &definitions.imports {
                if binding == component || (binding == "*" && !has_explicit) {
                    let mut expanded = absolute(modules, scope, target);
                    if binding == "*" {
                        expanded.extend_from_slice(&current[split..]);
                    } else {
                        expanded.extend_from_slice(&current[split + 1..]);
                    }
                    queue.push_back(expanded);
                }
            }
        }
    }
    false
}

fn violations(modules: &Modules) -> Vec<String> {
    let mut result = Vec::new();
    let max_depth = modules.keys().map(Vec::len).max().unwrap_or(0);
    for (name, module) in modules {
        if module.inline_domain {
            result.push(format!("inline domain: {}", name.join("::")));
        }
        if !name
            .iter()
            .skip(1)
            .any(|part| part == "domain" || part.starts_with("domain_"))
        {
            continue;
        }
        let mut glob_sources = VecDeque::from([name.clone()]);
        let mut glob_seen = BTreeSet::new();
        let mut glob_names = BTreeSet::new();
        while let Some(scope) = glob_sources.pop_front() {
            if !glob_seen.insert(scope.clone()) {
                continue;
            }
            if let Some(current) = modules.get(&scope) {
                if scope != *name {
                    if current.definitions.contains("usecase") {
                        result.push(format!("{} imports usecase through glob", name.join("::")));
                    }
                    for (binding, target) in &current.imports {
                        if binding != "*" && reaches_usecase(modules, &scope, target, max_depth) {
                            result.push(format!(
                                "{} imports {} through glob",
                                name.join("::"),
                                binding
                            ));
                        }
                    }
                }
                glob_names.extend(
                    current
                        .imports
                        .iter()
                        .filter(|(binding, _)| binding != "*")
                        .map(|(binding, _)| binding.clone()),
                );
                for (_, target) in current.imports.iter().filter(|(binding, _)| binding == "*") {
                    glob_sources.push_back(absolute(modules, &scope, target));
                }
            }
        }
        let paths = module
            .paths
            .iter()
            .filter(|path| {
                path.len() > 1
                    && path.first().is_some_and(|first| {
                        matches!(first.as_str(), "crate" | "self" | "super" | "usecase")
                            || first.starts_with("paredit_")
                            || module.imports.iter().any(|(binding, _)| binding == first)
                            || glob_names.contains(first)
                    })
            })
            .chain(module.imports.iter().map(|(_, path)| path))
            .collect::<BTreeSet<_>>();
        for path in paths {
            if reaches_usecase(modules, name, path, max_depth) {
                result.push(format!("{} -> {}", name.join("::"), path.join("::")));
            }
        }
    }
    result
}

pub(super) fn inspect(members: &[PathBuf]) -> Vec<String> {
    let mut modules = Modules::new();
    for member in members {
        let manifest = fs::read_to_string(member.join("Cargo.toml")).expect("read manifest");
        let crate_name = manifest
            .lines()
            .find_map(|line| line.strip_prefix("name = \""))
            .and_then(|line| line.split('"').next())
            .expect("package name")
            .replace('-', "_");
        let root = member.join("src");
        for source in super::rust_sources(&root) {
            let body = fs::read_to_string(&source).expect("read Rust source");
            let parsed = syn::parse_file(&body)
                .unwrap_or_else(|error| panic!("{}: {error}", source.display()));
            let name = module_name(
                &crate_name,
                source.strip_prefix(&root).expect("source under root"),
            );
            collect_items(&mut modules, &name, &parsed.items);
        }
    }
    assert!(
        modules
            .keys()
            .any(|name| name.iter().any(|part| part == "domain")),
        "no domain modules found"
    );
    violations(&modules)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inspect_sources(files: &[(&str, &str)]) -> Vec<String> {
        let mut modules = Modules::new();
        for (name, text) in files {
            let file = syn::parse_file(text).expect("valid fixture");
            collect_items(
                &mut modules,
                &module_name("example", Path::new(name)),
                &file.items,
            );
        }
        violations(&modules)
    }

    #[test]
    fn detects_inline_raw_domain_with_block_comment() {
        assert!(!inspect_sources(&[("lib.rs", "mod /* gap */ r#domain { } ")]).is_empty());
    }

    #[test]
    fn detects_parent_reexport_through_super() {
        assert!(
            !inspect_sources(&[
                ("lib.rs", "mod feature;"),
                (
                    "feature/mod.rs",
                    "pub use crate::feature::usecase::Thing as Alias;"
                ),
                ("feature/domain.rs", "use super::Alias;")
            ])
            .is_empty()
        );
    }

    #[test]
    fn detects_chained_reexports_through_crate() {
        assert!(
            !inspect_sources(&[
                ("lib.rs", "pub use crate::feature::Alias as Root;"),
                ("feature/mod.rs", "pub use self::usecase::Thing as Alias;"),
                ("feature/domain.rs", "use crate::Root;")
            ])
            .is_empty()
        );
    }

    #[test]
    fn ignores_comment_and_string_tokens() {
        assert!(
            inspect_sources(&[("domain.rs", "// usecase\nconst TEXT: &str = \"usecase\";")])
                .is_empty()
        );
    }

    #[test]
    fn detects_paths_in_macro_input_and_function_modules() {
        assert!(
            !inspect_sources(&[(
                "domain.rs",
                "fn f() { let _ = vec![crate::feature::usecase::Thing]; }"
            )])
            .is_empty()
        );
        assert!(
            !inspect_sources(&[(
                "domain.rs",
                "fn f() { mod inner { use crate::feature::usecase::Thing; } }"
            )])
            .is_empty()
        );
    }

    #[test]
    fn local_import_does_not_reexport_from_parent() {
        assert!(
            inspect_sources(&[
                (
                    "lib.rs",
                    "pub struct Alias; fn f() { use crate::feature::usecase::Thing as Alias; }"
                ),
                ("domain.rs", "use crate::Alias;")
            ])
            .is_empty()
        );
    }

    #[test]
    fn cyclic_globs_terminate_and_still_find_reexports() {
        assert!(
            !inspect_sources(&[
                ("lib.rs", "mod a; mod domain;"),
                (
                    "a/mod.rs",
                    "pub mod b; pub use self::b::*; pub use self::usecase::Thing;"
                ),
                ("a/b.rs", "pub use super::*;"),
                ("domain.rs", "use crate::a::b::Thing;")
            ])
            .is_empty()
        );
        assert!(
            inspect_sources(&[
                ("lib.rs", "mod a; mod domain;"),
                (
                    "a/mod.rs",
                    "pub mod b; pub use self::b::*; pub struct Thing;"
                ),
                ("a/b.rs", "pub use super::*;"),
                ("domain.rs", "use crate::a::b::Thing;")
            ])
            .is_empty()
        );
    }

    #[test]
    fn resolves_repeated_module_aliases() {
        assert!(!inspect_sources(&[("lib.rs", "pub mod a { pub use crate::a as b; pub use crate::feature::usecase::Thing as T; } mod domain;"), ("domain.rs", "use crate::a::b::b::T;")]).is_empty());
    }

    #[test]
    fn detects_inline_domain_inside_function() {
        assert!(!inspect_sources(&[("lib.rs", "fn f() { mod /* gap */ r#domain {} }")]).is_empty());
    }

    #[test]
    fn detects_alias_imported_by_glob() {
        assert!(!inspect_sources(&[("lib.rs", "mod feature;"), ("feature/mod.rs", "pub mod usecase { pub struct Thing; } pub use self::usecase::Thing as Alias; mod domain;"), ("feature/domain.rs", "use super::*; fn f() { Alias::new(); }")]).is_empty());
    }

    #[test]
    fn detects_glob_even_without_a_later_reference() {
        assert!(!inspect_sources(&[("lib.rs", "mod feature;"), ("feature/mod.rs", "pub mod usecase { pub struct Thing; } pub use self::usecase::Thing as Alias; mod domain;"), ("feature/domain.rs", "use super::*;")]).is_empty());
    }

    #[test]
    fn resolves_another_workspace_crate() {
        let mut modules = Modules::new();
        for (crate_name, source, body) in [
            (
                "other",
                "lib.rs",
                "pub mod usecase { pub struct Thing; } pub use crate::usecase::Thing as Alias;",
            ),
            ("example", "domain.rs", "use other::Alias;"),
        ] {
            let file = syn::parse_file(body).unwrap();
            collect_items(
                &mut modules,
                &module_name(crate_name, Path::new(source)),
                &file.items,
            );
        }
        assert!(!violations(&modules).is_empty());
    }
}
