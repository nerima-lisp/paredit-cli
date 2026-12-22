use super::*;

fn skill_command_lines(skill: &str) -> Vec<String> {
    let mut commands = Vec::new();
    let mut in_fence = false;
    for line in skill.lines() {
        let line = line.trim();
        if line.starts_with("```") {
            in_fence = !in_fence;
        } else if in_fence && line.starts_with("paredit ") {
            commands.push(line.to_owned());
        }
    }
    assert!(!in_fence, "unclosed code fence");
    commands
}

#[test]
fn skill_examples_reference_real_commands_and_flags() {
    let skill = fs::read_to_string("skills/paredit-cli/SKILL.md").expect("read skill");
    let lines = skill_command_lines(&skill);
    assert!(
        lines.len() >= 6,
        "expected runnable paredit examples, found {}",
        lines.len()
    );
    let problems = validate_paredit_command_strings(&lines, &capability_map());
    assert!(
        problems.is_empty(),
        "SKILL.md drifted from the real CLI:\n{}",
        problems.join("\n")
    );
}

#[test]
fn skill_description_fits_activation_budget() {
    let skill = fs::read_to_string("skills/paredit-cli/SKILL.md").expect("read skill");
    let description = skill
        .lines()
        .find_map(|line| line.strip_prefix("description: "))
        .expect("description");
    assert!(
        description.len() <= 200,
        "description is {} bytes",
        description.len()
    );
}

#[test]
fn skill_command_validation_covers_single_level_and_global_flags() {
    let capabilities = capability_map();
    let valid = ["mcp", "serve", "lsp", "tui", "editor"]
        .map(|name| format!("paredit --compact-json {name} --help"));
    assert!(validate_paredit_command_strings(&valid, &capabilities).is_empty());
    let invalid = [
        "paredit --unknown-global mcp".to_owned(),
        "paredit serve --unknown-flag".to_owned(),
        "paredit --color mcp nonexistent".to_owned(),
    ];
    assert_eq!(
        validate_paredit_command_strings(&invalid, &capabilities).len(),
        3
    );
}
