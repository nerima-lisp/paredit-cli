use super::*;
use serde_json::{Value, json};

fn call_wire(name: &str, arguments: Value) -> (Value, usize) {
    let messages = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":name,"arguments":arguments}}),
    ];
    let input = messages
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let output = paredit()
        .arg("mcp")
        .write_stdin(input)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output = String::from_utf8(output).unwrap();
    output
        .split_inclusive('\n')
        .find_map(|line| {
            let response: Value = serde_json::from_str(line).unwrap();
            (response["id"] == 2).then_some((response, line.len()))
        })
        .unwrap()
}

fn call(name: &str, arguments: Value) -> Value {
    call_wire(name, arguments).0
}

fn content(response: &Value) -> &str {
    assert_eq!(response["result"]["isError"], false, "{response}");
    response["result"]["content"][0]["text"].as_str().unwrap()
}

#[test]
fn capabilities_budgets() {
    for (args, limit) in [
        (json!({}), 8192),
        (
            json!({"namespace":"refactor","command":"rename-function"}),
            4096,
        ),
    ] {
        let (response, wire_len) = call_wire("paredit_capabilities", args);
        let text = content(&response);
        assert!(wire_len <= limit, "{wire_len} > {limit}");
        let _: Value = serde_json::from_str(text).unwrap();
    }
}

#[test]
fn lint_and_format_budgets_and_modes() {
    let dir = fresh_temp_dir("mcp-token-budget");
    let path = dir.join("core.lisp");
    let head = "(defun f (x) (if (not x) 1 2))\n;";
    let source = format!(
        "{head}{}\n{}",
        "x".repeat(268 - head.len() - 10),
        "\n".repeat(9)
    );
    assert_eq!(source.len(), 268);
    assert_eq!(source.lines().count(), 11);
    fs::write(&path, source).unwrap();
    let path = path.to_string_lossy().to_string();
    let (result, wire_len) = call_wire("paredit_lint", json!({"paths":[path]}));
    assert!(wire_len <= 3000);
    assert!(!content(&result).trim_end().contains('\n'));
    let limited = call(
        "paredit_lint",
        json!({"paths":[path],"include_zero_rules":true,"max_findings":0}),
    );
    assert!(content(&limited).len() > content(&result).len());
    let limited_json: Value = serde_json::from_str(content(&limited)).unwrap();
    assert!(
        limited_json["truncated"]["omitted"]
            .as_u64()
            .is_some_and(|n| n > 0)
    );
    assert!(
        limited_json["per_rule"]
            .as_array()
            .unwrap()
            .iter()
            .any(|rule| rule["count"] == 0)
    );
    let changed_diff = call("paredit_format", json!({"path":path,"mode":"diff"}));
    assert!(content(&changed_diff).contains("@@"));
    let changed_stat = call("paredit_format", json!({"path":path,"mode":"diff_stat"}));
    assert_eq!(
        serde_json::from_str::<Value>(content(&changed_stat)).unwrap()["changed"],
        true
    );
    let check = call("paredit_format", json!({"path":path,"mode":"check"}));
    assert_eq!(check["result"]["isError"], true);
    let check_text = check["result"]["content"][0]["text"].as_str().unwrap();
    assert!(check_text.contains("mode diff"));
    assert!(!check_text.contains("--check"));
    fs::write(&path, "(defun f (x) x)\n").unwrap();
    let formatted = call("paredit_format", json!({"path":path,"mode":"full"}));
    assert!(content(&formatted).contains("defun"));
    fs::write(&path, content(&formatted)).unwrap();
    let (clean, clean_wire_len) = call_wire("paredit_lint", json!({"paths":[path]}));
    content(&clean);
    assert!(clean_wire_len <= 512);
    let (diff, diff_wire_len) = call_wire("paredit_format", json!({"path":path}));
    content(&diff);
    assert!(diff_wire_len <= 256);
    for mode in ["check", "diff_stat", "full"] {
        let result = call("paredit_format", json!({"path":path,"mode":mode}));
        content(&result);
    }
    assert!(call("paredit_format", json!({"path":path,"mode":"invalid"}))["error"].is_object());
}

#[test]
fn namespace_index_matches_cli_catalog() {
    fn count(nodes: &Value) -> usize {
        nodes.as_array().map_or(0, |items| {
            items.iter().map(|node| 1 + count(&node["commands"])).sum()
        })
    }
    let output = paredit()
        .args([
            "inspect",
            "capabilities",
            "--output",
            "json",
            "--schema-version",
            "4",
            "--summary",
            "--compact-json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let catalog: Value = serde_json::from_slice(&output).unwrap();
    let (index_response, wire_len) = call_wire("paredit_capabilities", json!({}));
    assert!(wire_len <= 1024, "{wire_len}");
    let index: Value = serde_json::from_str(content(&index_response)).unwrap();
    let entries = index["commands"].as_object().unwrap();
    let namespaces = catalog["commands"].as_array().unwrap();
    assert_eq!(entries.len(), namespaces.len());
    for namespace in namespaces {
        let name = namespace["name"].as_str().unwrap();
        assert_eq!(
            entries[name].as_u64().unwrap() as usize,
            count(&namespace["commands"])
        );
    }
    let filtered = call(
        "paredit_capabilities",
        json!({"namespace":"refactor","summary":true}),
    );
    let names: Value = serde_json::from_str(content(&filtered)).unwrap();
    assert!(
        names["commands"][0]["commands"]
            .as_array()
            .unwrap()
            .iter()
            .any(|command| command["name"] == "rename-function")
    );
}

#[test]
fn json_tool_payloads_are_compact() {
    let dir = fresh_temp_dir("mcp-compact-tools");
    let file = dir.join("core.lisp");
    fs::write(&file, "(defun f (x) (if (not x) 1 2))\n").unwrap();
    let path = file.to_string_lossy().to_string();
    for (name, args) in [
        ("paredit_check", json!({"path":path})),
        ("paredit_outline", json!({"path":path})),
        ("paredit_diff", json!({"old":path,"new":path})),
        ("paredit_lint", json!({"paths":[path]})),
        ("paredit_format", json!({"path":path,"mode":"diff_stat"})),
        (
            "paredit_capabilities",
            json!({"namespace":"refactor","command":"rename-function"}),
        ),
        (
            "paredit_run",
            json!({"args":["inspect","check","--output","json","--file",path]}),
        ),
    ] {
        let response = call(name, args);
        let text = content(&response).trim_end();
        let _: Value = serde_json::from_str(text).unwrap();
        assert!(!text.contains('\n'), "{name}: {text}");
    }
}
