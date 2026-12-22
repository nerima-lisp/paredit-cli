use super::*;
use std::path::Path;

fn documentation_files(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read docs directory") {
        let path = entry.expect("read docs entry").path();
        if path.is_dir() {
            documentation_files(&path, files);
        } else if path
            .extension()
            .is_some_and(|ext| ext == "md" || ext == "org")
        {
            files.push(path);
        }
    }
}

fn examples(text: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut in_fence = false;
    let mut shell_fence = false;
    let mut pending = String::new();
    for line in text.lines() {
        let line = line.trim();
        let line = line.strip_prefix("$ ").unwrap_or(line);
        if let Some(language) = line.strip_prefix("#+begin_src ") {
            in_fence = true;
            shell_fence = matches!(language, "sh" | "bash" | "shell");
            continue;
        }
        if line == "#+end_src" {
            in_fence = false;
            shell_fence = false;
            continue;
        }
        if let Some(language) = line.strip_prefix("```") {
            if in_fence {
                in_fence = false;
                shell_fence = false;
            } else {
                in_fence = true;
                shell_fence = matches!(language, "" | "sh" | "bash" | "shell");
            }
            continue;
        }
        if !shell_fence {
            continue;
        }
        if !pending.is_empty() {
            pending.push(' ');
            pending.push_str(line);
        } else if line.starts_with("paredit ") {
            pending.push_str(line);
        } else if let Some((_, command)) = line.split_once("| paredit ") {
            pending.push_str("paredit ");
            pending.push_str(command);
        }
        if !pending.is_empty() && !pending.ends_with('\\') {
            let command = pending.split(" #").next().unwrap_or(&pending);
            let command = command.split(" | ").next().unwrap_or(command);
            if let Some((_, nested)) = command.split_once("$(paredit ") {
                if let Some((nested, _)) = nested.split_once(')') {
                    result.push(format!("paredit {nested}"));
                }
            }
            let command = command.split("$(paredit ").next().unwrap_or(command);
            let tokens: Vec<_> = command.split_whitespace().collect();
            if tokens.len() == 2
                || tokens
                    .get(2)
                    .is_some_and(|token| !token.starts_with('<') && !token.starts_with('['))
            {
                result.push(command.to_owned());
            }
            pending.clear();
        } else if pending.ends_with('\\') {
            pending.pop();
        }
    }
    result
}

fn inline_examples(text: &str, org: bool) -> Vec<String> {
    text.lines()
        .scan(false, |in_fence, line| {
            let trimmed = line.trim_start();
            if trimmed.starts_with("```")
                || trimmed.starts_with("#+begin_src ")
                || trimmed == "#+end_src"
            {
                *in_fence = !*in_fence;
                return Some("");
            }
            Some(if *in_fence { "" } else { line })
        })
        .flat_map(|line| line.split(if org { '=' } else { '`' }).skip(1).step_by(2))
        .filter(|part| part.starts_with("paredit "))
        .filter(|part| {
            let words: Vec<_> = part.split_whitespace().collect();
            words.len() >= 3
                && !words[1].contains('<')
                && !words[1].contains("...")
                && !words[2].contains('<')
                && !words[2].contains("...")
        })
        .flat_map(|part| {
            let Some(start) = part.find('{') else {
                return vec![part.to_owned()];
            };
            let Some(relative_end) = part[start..].find('}') else {
                return vec![part.to_owned()];
            };
            let end = start + relative_end;
            let alternatives = &part[start + 1..end];
            if !alternatives.contains(',') {
                return vec![part.to_owned()];
            }
            alternatives
                .split(',')
                .map(|item| format!("{}{item}{}", &part[..start], &part[end + 1..]))
                .collect()
        })
        .collect()
}

#[test]
fn shell_examples_after_other_fences_are_collected() {
    let text = "```nix\nparedit not-a-command\n```\n```sh\nparedit inspect check --help\n```\n```json\n{}\n```\n```sh\nparedit --help\n```\n";
    assert_eq!(
        examples(text),
        ["paredit inspect check --help", "paredit --help"]
    );
}

#[test]
fn org_examples_ignore_non_shell_blocks() {
    let text = "#+begin_src json\nparedit not-a-command\n#+end_src\n#+begin_src sh\nparedit inspect check --help\n#+end_src\nUse =paredit inspect sources= here.\n";
    assert_eq!(examples(text), ["paredit inspect check --help"]);
    assert_eq!(inline_examples(text, true), ["paredit inspect sources"]);
}

#[test]
fn root_help_and_version_are_valid_but_unknown_flags_are_not() {
    let capabilities = capability_map();
    let valid = ["paredit --help", "paredit --version"].map(str::to_owned);
    assert!(validate_paredit_command_strings(&valid, &capabilities).is_empty());
    let invalid = ["paredit --not-a-global --help".to_owned()];
    assert_eq!(
        validate_paredit_command_strings(&invalid, &capabilities).len(),
        1
    );
}

#[test]
fn documentation_examples_reference_real_commands_and_flags() {
    let mut files = vec![
        PathBuf::from("README.org"),
        PathBuf::from("skills/paredit-cli/SKILL.md"),
    ];
    documentation_files(Path::new("docs/src"), &mut files);
    let mut capabilities = capability_map();
    let mut problems = Vec::new();
    let mut count = 0;
    let mut collected = Vec::new();
    for path in files {
        let text = fs::read_to_string(&path).expect("read documentation");
        let mut lines = examples(&text);
        let org = path.extension().is_some_and(|ext| ext == "org");
        let current = if path == Path::new("docs/src/project/feature-candidates.org") {
            text.split_once("* Historical v1.3.0 planning snapshot")
                .expect("historical snapshot heading")
                .0
        } else {
            &text
        };
        lines.extend(inline_examples(current, org));
        count += lines.len();
        collected.push((path.display().to_string(), lines));
    }
    let mut help_paths: std::collections::BTreeSet<String> = capabilities
        .keys()
        .filter(|key| !key.is_empty() && !key.starts_with('\0'))
        .cloned()
        .collect();
    help_paths.insert(String::new());
    help_paths.extend(help_paths.clone().iter().filter_map(|key| {
        key.split_once(' ')
            .map(|(namespace, _)| namespace.to_owned())
    }));
    for path in help_paths {
        let mut args: Vec<_> = path.split_whitespace().collect();
        args.push("--help");
        let output = paredit()
            .args(&args)
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        let help = String::from_utf8(output).expect("UTF-8 help");
        if let Some(flags) = capabilities.get_mut(&path) {
            for line in help.lines() {
                let line = line.trim();
                if line.starts_with('-') {
                    if let Some((_, flag)) = line.split_once("--") {
                        let name = flag
                            .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                            .next()
                            .unwrap_or("");
                        if !name.is_empty() {
                            flags.insert(name.to_owned());
                        }
                    }
                }
            }
        }
        let mut lines = examples(&format!("```sh\n{help}\n```"));
        lines.extend(inline_examples(&help, false));
        count += lines.len();
        collected.push((format!("help for {path}"), lines));
    }
    for (source, lines) in collected {
        for problem in validate_paredit_command_strings(&lines, &capabilities) {
            problems.push(format!("{source}: {problem}"));
        }
    }
    assert!(count > 100, "too few documentation examples: {count}");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
