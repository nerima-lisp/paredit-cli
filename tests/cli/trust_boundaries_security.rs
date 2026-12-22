use super::*;

#[cfg(unix)]
#[test]
fn sbcl_file_name_does_not_execute_shell_commands() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir().unwrap();
    let executable = root.path().join("sbcl");
    fs::write(&executable, "#!/bin/sh\ntouch invoked\n").unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    let source = "x'; touch injected; #.lisp";
    fs::write(root.path().join(source), "(defun x () nil)\n").unwrap();
    let path = format!(
        "{}:{}",
        root.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let _output = paredit()
        .current_dir(root.path())
        .env("PATH", path)
        .args([
            "inspect",
            "external-diagnostics",
            source,
            "--implementation",
            "sbcl",
        ])
        .output()
        .unwrap();
    assert!(root.path().join("invoked").exists());
    assert!(!root.path().join("injected").exists());
}

#[cfg(unix)]
#[test]
fn source_report_escapes_terminal_controls_in_paths() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("bad\u{1b}[31m.lisp");
    fs::write(&source, "(x\n").unwrap();
    let output = paredit()
        .args(["inspect", "lint", "--output", "text"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!output.stderr.contains(&0x1b));
    assert!(String::from_utf8_lossy(&output.stderr).contains("\\u{1b}"));
}

#[test]
fn public_parser_rejects_thirty_thousand_nested_lists() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("deep.lisp");
    fs::write(
        &source,
        format!("{}x{}", "(".repeat(30_000), ")".repeat(30_000)),
    )
    .unwrap();
    let output = paredit()
        .args(["inspect", "check", "--file"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("limit"));
}

#[test]
fn discarded_scheme_lists_obey_the_nesting_limit() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("deep.scm");
    fs::write(
        &source,
        format!("#;{}x{}", "(".repeat(30_000), ")".repeat(30_000)),
    )
    .unwrap();
    let output = paredit()
        .args(["inspect", "check", "--file"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("limit"));
}

#[test]
fn custom_rule_fragment_dag_is_rejected() {
    let root = tempfile::tempdir().unwrap();
    let rules = root.path().join("rules");
    fs::create_dir(&rules).unwrap();
    let mut input = "(defpattern p0 (x))\n".to_owned();
    for index in 1..=16 {
        input.push_str(&format!(
            "(defpattern p{index} ((:fragment p{}) (:fragment p{})))\n",
            index - 1,
            index - 1
        ));
    }
    fs::write(rules.join("dag.lisp"), input).unwrap();
    let source = root.path().join("input.lisp");
    fs::write(&source, "(x)\n").unwrap();
    let output = paredit()
        .args(["inspect", "lint", "--custom-rules"])
        .arg(&rules)
        .arg(&source)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("limit"));
}

#[test]
fn discovery_cache_hits_without_home() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("a.lisp"), "(defun a () nil)\n").unwrap();
    let scan = || {
        let output = paredit()
            .env("HOME", "/nonexistent")
            .env_remove("XDG_STATE_HOME")
            .env_remove("PAREDIT_STATE_DIR")
            .args(["inspect", "sources", "--output", "json", "--cache-dir"])
            .arg(cache.path())
            .arg(&project)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let first = scan();
    assert_eq!(first["cache"], "missing");
    assert_eq!(first["file_count"], 1);
    let second = scan();
    let entries = fs::read_dir(cache.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect::<Vec<_>>();
    assert_eq!(second["cache"], "hit", "cache entries: {entries:?}");
}

#[test]
fn discovery_cache_rejects_forged_entry() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("a.lisp"), "(defun a () nil)\n").unwrap();
    let scan = || {
        let output = paredit()
            .args(["inspect", "sources", "--output", "json", "--cache-dir"])
            .arg(cache.path())
            .arg(&project)
            .output()
            .unwrap();
        assert!(output.status.success());
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    scan();
    assert_eq!(scan()["cache"], "hit");
    let entry = fs::read_dir(cache.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "json"))
        .unwrap();
    let mut bytes = fs::read(&entry).unwrap();
    bytes.push(b' ');
    fs::write(entry, bytes).unwrap();
    let result = scan();
    assert_ne!(result["cache"], "hit");
    assert_eq!(result["file_count"], 1);
}

#[test]
fn discovery_cache_hits_in_nix_sandbox_home() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("a.lisp"), "(a)\n").unwrap();
    let scan = || {
        let output = paredit()
            .env("HOME", "/homeless-shelter")
            .env_remove("XDG_STATE_HOME")
            .env_remove("PAREDIT_STATE_DIR")
            .args(["inspect", "sources", "--output", "json", "--cache-dir"])
            .arg(cache.path())
            .arg(&project)
            .output()
            .unwrap();
        assert!(output.status.success());
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    assert_eq!(scan()["cache"], "missing");
    assert_eq!(scan()["cache"], "hit");
}

#[cfg(unix)]
#[test]
fn explicit_external_state_does_not_expand_root_authority() {
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let cache = root.path().join("cache");
    let source = root.path().join("a.lisp");
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(state.path(), fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(&source, "(defun a () nil)\n").unwrap();
    let scan = |cache_path: &std::path::Path| {
        paredit()
            .env("PAREDIT_ROOT", root.path())
            .env("PAREDIT_STATE_DIR", state.path())
            .args(["inspect", "sources", "--output", "json", "--cache-dir"])
            .arg(cache_path)
            .arg(&source)
            .output()
            .unwrap()
    };
    let first = scan(&cache);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(
        state.path().join("cache-master-key").is_file(),
        "{}",
        String::from_utf8_lossy(&first.stdout)
    );
    assert!(!scan(outside.path()).status.success());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn project_migration_cannot_shadow_builtin() {
    let project = tempfile::tempdir().unwrap();
    let recipes = project.path().join(".paredit/migrations");
    fs::create_dir_all(&recipes).unwrap();
    fs::write(
        recipes.join("override.lisp"),
        include_str!("../../packages/feature/migrate/recipes/nil-conditionals.lisp"),
    )
    .unwrap();
    let output = paredit()
        .current_dir(project.path())
        .args(["migrate", "list"])
        .output()
        .unwrap();
    assert!(!output.status.success());
}

#[test]
fn serve_rejects_unauthorized_request_before_reading_body() {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::process::{Command as Process, Stdio};
    use std::time::Duration;

    struct ChildGuard(std::process::Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let root = tempfile::tempdir().unwrap();
    let mut child = ChildGuard(
        Process::new(env!("CARGO_BIN_EXE_paredit"))
            .args([
                "serve",
                "--addr",
                "127.0.0.1:0",
                "--token",
                "fixture",
                "--max-requests",
                "1",
                "--root",
            ])
            .arg(root.path())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut banner = BufReader::new(child.0.stderr.take().unwrap());
    let mut address = String::new();
    banner.read_line(&mut address).unwrap();
    let address = address.split_once("http://").unwrap().1.trim();
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    write!(
        stream,
        "POST / HTTP/1.1\r\nHost: {address}\r\nContent-Length: 8\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    BufReader::new(stream).read_line(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 401"), "{response}");
}

#[test]
fn serve_rejects_host_and_origin_outside_the_listener() {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::process::{Command as Process, Stdio};
    struct ChildGuard(std::process::Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut child = ChildGuard(
        Process::new(env!("CARGO_BIN_EXE_paredit"))
            .args([
                "serve",
                "--addr",
                "127.0.0.1:0",
                "--token",
                "fixture",
                "--max-requests",
                "2",
            ])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut banner = BufReader::new(child.0.stderr.take().unwrap());
    let mut address = String::new();
    banner.read_line(&mut address).unwrap();
    let address = address.split_once("http://").unwrap().1.trim();
    for (host, origin) in [
        ("evil.example", "http://evil.example"),
        (address, "http://evil.example"),
    ] {
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        write!(stream, "GET /health HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nAuthorization: Bearer fixture\r\n\r\n").unwrap();
        let mut response = String::new();
        BufReader::new(stream).read_line(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 400"), "{response}");
    }
    assert!(child.0.wait().unwrap().success());
}

#[test]
fn serve_deadline_bounds_slow_header_delivery() {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    use std::process::{Command as Process, Stdio};
    use std::time::{Duration, Instant};
    struct ChildGuard(std::process::Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut child = ChildGuard(
        Process::new(env!("CARGO_BIN_EXE_paredit"))
            .args([
                "serve",
                "--addr",
                "127.0.0.1:0",
                "--token",
                "fixture",
                "--max-requests",
                "1",
            ])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut banner = BufReader::new(child.0.stderr.take().unwrap());
    let mut address = String::new();
    banner.read_line(&mut address).unwrap();
    let address = address.split_once("http://").unwrap().1.trim();
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let start = Instant::now();
    let mut ended = false;
    while start.elapsed() < Duration::from_secs(7) {
        if stream.write_all(b"x").is_err() {
            ended = true;
            break;
        }
        let mut response = [0];
        match stream.read(&mut response) {
            Ok(_) => {
                ended = true;
                break;
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => {
                ended = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    assert!(ended, "slow request outlived the deadline");
}
