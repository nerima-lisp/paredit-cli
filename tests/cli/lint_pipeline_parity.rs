use super::*;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command as Process, Stdio};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Server {
    child: Child,
    address: String,
    token: String,
}

impl Server {
    fn start(root: &Path) -> Self {
        let mut child = Process::new(env!("CARGO_BIN_EXE_paredit"))
            .current_dir(root)
            .args(["serve", "--addr", "127.0.0.1:0", "--max-requests", "100"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("serve");
        let mut stderr = BufReader::new(child.stderr.take().expect("stderr"));
        let mut address = String::new();
        let mut token = String::new();
        stderr.read_line(&mut address).expect("address");
        stderr.read_line(&mut token).expect("token");
        Self {
            child,
            address: address
                .rsplit_once("http://")
                .expect("address")
                .1
                .trim()
                .to_owned(),
            token: token
                .trim()
                .strip_prefix("token: ")
                .expect("token")
                .to_owned(),
        }
    }

    fn lint(&self, file: &Path) -> Value {
        self.request("paredit/lint", file)
    }

    fn request(&self, method: &str, file: &Path) -> Value {
        let body =
            json!({"jsonrpc":"2.0", "id":1, "method":method, "params":{"path":file}}).to_string();
        let mut stream = TcpStream::connect(&self.address).expect("connect");
        write!(stream, "POST / HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", self.address, self.token, body.len(), body).expect("request");
        let mut response = String::new();
        stream.read_to_string(&mut response).expect("response");
        serde_json::from_str(response.split_once("\r\n\r\n").expect("headers").1).expect("json")
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn lsp(file: &Path, text: &str) -> Vec<Value> {
    let uri = format!("file://{}", file.display());
    let messages = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"commonlisp","version":1,"text":text}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ];
    let mut input = Vec::new();
    for message in messages {
        let body = message.to_string();
        write!(input, "Content-Length: {}\r\n\r\n{}", body.len(), body).expect("frame");
    }
    let output = paredit()
        .arg("lsp")
        .write_stdin(input)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let mut bytes = output.as_slice();
    while !bytes.is_empty() {
        let split = bytes
            .windows(4)
            .position(|part| part == b"\r\n\r\n")
            .expect("header");
        let header = std::str::from_utf8(&bytes[..split]).expect("header text");
        let len: usize = header
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: "))
            .expect("length")
            .trim()
            .parse()
            .expect("number");
        let start = split + 4;
        let value: Value = serde_json::from_slice(&bytes[start..start + len]).expect("message");
        if value["method"] == "textDocument/publishDiagnostics" {
            return value["params"]["diagnostics"]
                .as_array()
                .expect("diagnostics")
                .clone();
        }
        bytes = &bytes[start + len..];
    }
    panic!("missing diagnostics")
}

fn cli(root: &Path, file: &Path) -> std::process::Output {
    Process::new(env!("CARGO_BIN_EXE_paredit"))
        .current_dir(root)
        .args(["inspect", "lint", "--output", "json"])
        .arg(file)
        .output()
        .expect("lint")
}

fn rules(values: &[Value], key: &str) -> Vec<String> {
    values
        .iter()
        .filter_map(|value| value[key].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn lint_pipeline_parity_projects_reload_and_errors() {
    let scratch = Scratch(fresh_temp_dir("lint-pipeline-parity"));
    let root = &scratch.0;
    fs::create_dir(root.join(".git")).expect("git boundary");
    fs::create_dir(root.join("child")).expect("child");
    fs::write(
        root.join("child/paredit.toml"),
        "[lint]\nenable = [\"self-assignment\"]\n",
    )
    .expect("child config");
    fs::write(root.join("top.lisp"), "(print 4)\n").expect("top source");
    let source = "; paredit:ignore no-a\n(print 1)\n(print 2)\n";
    let mut files = Vec::new();
    for (name, rule) in [("first", "no-a"), ("second", "no-b")] {
        let dir = root.join(name);
        fs::create_dir_all(dir.join(".paredit/rules")).expect("rules");
        fs::write(
            dir.join("paredit.toml"),
            format!("[lint]\nenable = [\"{rule}\"]\n"),
        )
        .expect("config");
        fs::write(
            dir.join(".paredit/rules/house.lisp"),
            format!("(defrule {rule} :pattern (print ?x) :message \"custom\")"),
        )
        .expect("rule");
        let file = dir.join("sample.lisp");
        fs::write(&file, source).expect("source");
        files.push((dir, file, rule));
    }
    let server = Server::start(root);
    let parent_path = server.lint(Path::new("child/../top.lisp"));
    assert!(
        rules(
            parent_path["result"].as_array().expect("parent path"),
            "rule"
        )
        .contains(&"leftover-print-debug".to_owned())
    );
    let relative = server.lint(Path::new("first/sample.lisp"));
    assert_eq!(
        rules(relative["result"].as_array().expect("relative"), "rule"),
        vec!["no-a"]
    );
    for (dir, file, rule) in &files {
        let output = cli(dir, file);
        assert!(output.status.success());
        let json: Value = serde_json::from_slice(&output.stdout).expect("CLI JSON");
        let cli_rules = rules(json["findings"].as_array().expect("CLI findings"), "rule");
        let lsp_rules = rules(&lsp(file, source), "code");
        let response = server.lint(file);
        let serve_rules = rules(
            response["result"].as_array().expect("serve findings"),
            "rule",
        );
        assert_eq!(cli_rules, lsp_rules);
        assert_eq!(cli_rules, serve_rules);
        assert!(cli_rules.contains(&rule.to_string()));
        if *rule == "no-a" {
            assert_eq!(cli_rules.len(), 1);
        }
    }
    let other = files[0].0.join("other.lisp");
    fs::write(&other, source).expect("other source");
    let other_before = server.lint(&other);
    assert_eq!(
        rules(other_before["result"].as_array().expect("other"), "rule"),
        vec!["no-a"]
    );
    let config = files[0].0.join("paredit.toml");
    let rule_file = files[0].0.join(".paredit/rules/house.lisp");
    for file in [&config, &rule_file] {
        let old = fs::read_to_string(file).expect("old text");
        let modified = fs::metadata(file)
            .expect("metadata")
            .modified()
            .expect("mtime");
        let new = old.replace("no-a", "no-c");
        assert_eq!(old.len(), new.len());
        fs::write(file, new).expect("rewrite");
        fs::OpenOptions::new()
            .write(true)
            .open(file)
            .expect("open")
            .set_times(fs::FileTimes::new().set_modified(modified))
            .expect("restore mtime");
    }
    let stale = server.lint(&files[0].1);
    assert_eq!(
        rules(stale["result"].as_array().expect("cached"), "rule"),
        vec!["no-a"]
    );
    assert!(
        server
            .request("paredit/invalidate", &files[0].1)
            .get("result")
            .is_some()
    );
    let refreshed = server.lint(&files[0].1);
    assert_eq!(
        rules(refreshed["result"].as_array().expect("refreshed"), "rule"),
        vec!["no-c", "no-c"]
    );
    let other_after = server.lint(&other);
    assert_eq!(
        rules(
            other_after["result"].as_array().expect("other refreshed"),
            "rule"
        ),
        vec!["no-c", "no-c"]
    );
    fs::write(
        files[0].0.join("paredit.toml"),
        "[lint]\nenable = [\"self-assignment\"]\n",
    )
    .expect("rewrite");
    assert!(
        server.lint(&files[0].1)["result"]
            .as_array()
            .expect("updated")
            .is_empty()
    );
    fs::write(files[0].0.join("paredit.toml"), "[lint\ninvalid").expect("invalid");
    assert!(!cli(&files[0].0, &files[0].1).status.success());
    let diagnostics = lsp(&files[0].1, source);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0]["severity"], 1);
    assert!(
        diagnostics[0]["message"]
            .as_str()
            .expect("message")
            .contains("lint configuration error")
    );
    assert!(server.lint(&files[0].1).get("error").is_some());
    drop(server);
}

#[test]
fn lint_pipeline_parity_fix_modes_match_baseline() {
    let scratch = Scratch(fresh_temp_dir("lint-fix-parity"));
    let file = scratch.0.join("sample.lisp");
    let run = |flags: &[&str]| {
        Process::new(env!("CARGO_BIN_EXE_paredit"))
            .current_dir(&scratch.0)
            .args(["inspect", "lint", "--output", "json"])
            .args(flags)
            .arg(&file)
            .output()
            .expect("lint fix")
    };
    let clean = "(setq x x)\n(print 1)\n";
    fs::write(&file, clean).expect("source");
    let dry = run(&["--fix", "--dry-run"]);
    assert!(
        dry.status.success(),
        "{}",
        String::from_utf8_lossy(&dry.stderr)
    );
    let report: Value = serde_json::from_slice(&dry.stdout).expect("dry report");
    assert_eq!(report["fixes_applied"], 0);
    assert_eq!(fs::read_to_string(&file).unwrap(), clean);

    let fixable = "(eq x nil)\n";
    fs::write(&file, fixable).expect("source");
    let dry = run(&["--fix", "--dry-run"]);
    assert!(!dry.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&dry.stderr).unwrap()["error"]["code"],
        "refusal.dry-run"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), fixable);
    let plan = run(&["--fix-plan"]);
    assert!(plan.status.success());
    assert!(String::from_utf8_lossy(&plan.stdout).contains("nil-comparison"));
    assert_eq!(fs::read_to_string(&file).unwrap(), fixable);
    let apply = run(&["--fix"]);
    assert!(
        apply.status.success(),
        "{}",
        String::from_utf8_lossy(&apply.stderr)
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "(null x)\n");
}

#[cfg(unix)]
#[test]
fn lint_pipeline_parity_rejects_escaping_extends_without_leaking() {
    use std::os::unix::fs::symlink;
    let scratch = Scratch(fresh_temp_dir("lint-boundary-parity"));
    let root = &scratch.0;
    let project = root.join("project");
    let outside = root.join("private");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("outside.toml"), "[lint]\nenable = []\n").unwrap();
    symlink(&outside, project.join("link")).unwrap();
    let file = project.join("sample.lisp");
    let text = "(print 1)\n";
    fs::write(&file, text).unwrap();
    let server = Server::start(root);
    let secret = "sensitive-configuration-value";
    for target in [
        "link/outside.toml".to_owned(),
        "../private/outside.toml".to_owned(),
        outside.join("outside.toml").display().to_string(),
    ] {
        fs::write(
            project.join("paredit.toml"),
            format!("extends = [{target:?}]\n# {secret}\n"),
        )
        .unwrap();
        let output = cli(&project, &file);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("input.unparsable"));
        let diagnostics = lsp(&file, text);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0]["severity"], 1);
        assert_eq!(diagnostics[0]["code"], "input.unparsable");
        let response = server.lint(&file);
        assert!(response.get("error").is_some());
        assert!(
            response["error"]["message"]
                .as_str()
                .unwrap()
                .contains("input.unparsable")
        );
        for rendered in [diagnostics[0].to_string(), response.to_string()] {
            assert!(!rendered.contains(secret));
            assert!(!rendered.contains(&root.display().to_string()));
            if let Some(home) = std::env::var_os("HOME") {
                assert!(!rendered.contains(&home.to_string_lossy().to_string()));
            }
        }
    }
    let explicit = Process::new(env!("CARGO_BIN_EXE_paredit"))
        .current_dir(&project)
        .env("PAREDIT_CONFIG", "paredit.toml")
        .args(["inspect", "lint", "--output", "json"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(!explicit.status.success());
    assert!(String::from_utf8_lossy(&explicit.stderr).contains("input.unparsable"));
    fs::write(
        project.join("paredit.toml"),
        format!("[lint\nsecret = {secret:?}\n"),
    )
    .unwrap();
    let diagnostics = lsp(&file, text);
    let response = server.lint(&file);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0]["severity"], 1);
    assert!(response.get("error").is_some());
    for rendered in [diagnostics[0].to_string(), response.to_string()] {
        assert!(!rendered.contains(secret));
        assert!(!rendered.contains(&root.display().to_string()));
        if let Some(home) = std::env::var_os("HOME") {
            assert!(!rendered.contains(&home.to_string_lossy().to_string()));
        }
    }
}

#[test]
fn lint_pipeline_parity_lru_reloads_evicted_project() {
    let scratch = Scratch(fresh_temp_dir("lint-project-lru"));
    let root = &scratch.0;
    let server = Server::start(root);
    let mut first = None;
    for index in 0..34 {
        let dir = root.join(format!("p{index}"));
        fs::create_dir_all(dir.join(".paredit/rules")).unwrap();
        let config = dir.join("paredit.toml");
        let rule = dir.join(".paredit/rules/house.lisp");
        fs::write(&config, "[lint]\nenable = [\"no-a\"]\n").unwrap();
        fs::write(
            &rule,
            "(defrule no-a :pattern (print ?x) :message \"custom\")",
        )
        .unwrap();
        let file = dir.join("sample.lisp");
        fs::write(&file, "(print 1)\n").unwrap();
        let response = server.lint(&file);
        assert_eq!(
            rules(response["result"].as_array().unwrap(), "rule"),
            vec!["no-a"]
        );
        if index == 0 {
            first = Some((file, config, rule));
        }
    }
    let (file, config, rule) = first.unwrap();
    for path in [&config, &rule] {
        let modified = fs::metadata(path).unwrap().modified().unwrap();
        let old = fs::read_to_string(path).unwrap();
        let new = old.replace("no-a", "no-b");
        assert_eq!(old.len(), new.len());
        fs::write(path, new).unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(modified))
            .unwrap();
    }
    let response = server.lint(&file);
    assert_eq!(
        rules(response["result"].as_array().unwrap(), "rule"),
        vec!["no-b"]
    );
}

#[test]
fn lint_pipeline_parity_invalidate_relative_and_absolute_aliases_without_project() {
    let scratch = Scratch(fresh_temp_dir("lint-invalidate-alias"));
    let root = &scratch.0;
    fs::create_dir(root.join(".git")).unwrap();
    let file = root.join("sample.lisp");
    fs::write(&file, "(print 1)\n").unwrap();
    let server = Server::start(root);
    let relative = Path::new("sample.lisp");
    assert!(
        !server.lint(relative)["result"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(!server.lint(&file)["result"].as_array().unwrap().is_empty());
    let modified = fs::metadata(&file).unwrap().modified().unwrap();
    fs::write(&file, "(progn 1)\n").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    assert_eq!(
        server.request("paredit/invalidate", &file)["result"]["cleared"],
        2
    );
    let result = server.lint(relative);
    assert!(
        !rules(result["result"].as_array().unwrap(), "rule")
            .contains(&"leftover-print-debug".to_owned())
    );
    let _ = server.lint(&file);
    fs::remove_file(&file).unwrap();
    assert_eq!(
        server.request("paredit/invalidate", relative)["result"]["cleared"],
        2
    );
    fs::write(&file, "(print 1)\n").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    let refreshed = server.lint(&file);
    assert!(
        rules(refreshed["result"].as_array().unwrap(), "rule")
            .contains(&"leftover-print-debug".to_owned())
    );
}

#[cfg(unix)]
#[test]
fn lint_pipeline_parity_symlink_alias_is_refused() {
    use std::os::unix::fs::symlink;
    let scratch = Scratch(fresh_temp_dir("lint-alias-dialect"));
    let root = &scratch.0;
    fs::create_dir(root.join(".git")).unwrap();
    let file = root.join("sample.lisp");
    let alias = root.join("sample.clj");
    fs::write(&file, "(print 1)\n").unwrap();
    symlink(&file, &alias).unwrap();
    let server = Server::start(root);
    let first = server.request("paredit/analyze", &file);
    let second = server.request("paredit/analyze", &alias);
    assert!(first.get("result").is_some());
    assert!(second.get("error").is_some());
    assert_eq!(
        server.request("paredit/invalidate", &file)["result"]["cleared"],
        1
    );
}

#[cfg(unix)]
#[test]
fn lint_pipeline_parity_invalidate_missing_directory_alias() {
    use std::os::unix::fs::symlink;
    let scratch = Scratch(fresh_temp_dir("lint-missing-directory-alias"));
    let root = &scratch.0;
    fs::create_dir(root.join(".git")).unwrap();
    fs::create_dir(root.join("actual")).unwrap();
    fs::write(root.join("actual/sample.lisp"), "(print 1)\n").unwrap();
    symlink(root.join("actual"), root.join("alias")).unwrap();
    symlink(root.join("actual"), root.join("other-alias")).unwrap();
    let server = Server::start(root);
    let path = Path::new("alias/sample.lisp");
    assert!(server.lint(path).get("result").is_some());
    assert!(
        server
            .lint(Path::new("other-alias/sample.lisp"))
            .get("result")
            .is_some()
    );
    fs::remove_file(root.join("alias")).unwrap();
    assert_eq!(
        server.request("paredit/invalidate", path)["result"]["cleared"],
        2
    );
}
