//! The Model Context Protocol handler.
//!
//! MCP is JSON-RPC with a fixed method set: `initialize`, then `tools/list`,
//! `tools/call`, `resources/list`, `resources/read`. The framing is
//! newline-delimited rather than length-prefixed, which is the only wire-level
//! difference from the language server.

use serde_json::{Value, json};

use paredit_core_jsonrpc::{Handler, Outcome, Request, ResponseError, error_codes};

use super::tools;

/// The protocol revision this server implements.
///
/// Answered verbatim rather than echoing the client's: the specification says a
/// server that does not support the requested version replies with one it does,
/// and echoing would claim support for whatever a future client asks for.
const PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Default)]
pub(super) struct Server {
    /// Refuses every command that would write a file. For an agent given a
    /// repository it should analyse and not edit.
    pub read_only: bool,
    pub initialized: bool,
}

impl Handler for Server {
    fn handle(&mut self, request: Request, _notify: &mut dyn FnMut(&str, Value)) -> Outcome {
        match request.method.as_str() {
            "initialize" if request.is_notification() => Outcome::Silent,
            "initialize" => {
                self.initialized = true;
                Outcome::Reply(self.capabilities())
            }
            // The client's acknowledgement. A notification, so it is answered
            // with silence — replying to it is a protocol violation.
            "notifications/initialized" | "notifications/cancelled" => Outcome::Silent,
            "ping" => Outcome::Reply(json!({})),
            "tools/list" => Outcome::Reply(self.tool_list()),
            "tools/call" if !self.initialized => Outcome::Fail(ResponseError::new(
                error_codes::INVALID_REQUEST,
                "initialize must precede tools/call",
            )),
            "tools/call" => self.call(&request.params),
            "resources/list" => Outcome::Reply(resource_list()),
            "resources/read" => read_resource(&request.params),
            // Declared empty rather than unimplemented: a client that sees the
            // capability and gets a method error logs an error every session.
            "prompts/list" => Outcome::Reply(json!({ "prompts": [] })),
            "resources/templates/list" => Outcome::Reply(json!({ "resourceTemplates": [] })),
            other => {
                if request.is_notification() {
                    Outcome::Silent
                } else {
                    Outcome::Fail(ResponseError::method_not_found(other))
                }
            }
        }
    }
}

impl Server {
    fn capabilities(&self) -> Value {
        json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {
                "tools": { "listChanged": false },
                "resources": { "subscribe": false, "listChanged": false },
            },
            "serverInfo": { "name": "paredit", "version": env!("CARGO_PKG_VERSION") },
            "instructions": if self.read_only {
                "Structure-editing for Lisp source. This server is read-only: every command \
                 that would modify a file is refused. Use paredit_capabilities to discover \
                 the full command surface, then paredit_run to reach a command with no \
                 dedicated tool."
            } else {
                "Structure-editing for Lisp source. Prefer these tools to hand-editing \
                 balanced delimiters. Use paredit_capabilities to discover the full command \
                 surface, then paredit_run to reach a command with no dedicated tool. \
                 Commands that write take an explicit --write flag; without it they print \
                 the result and change nothing."
            },
        })
    }

    fn tool_list(&self) -> Value {
        let listed = tools::TOOLS
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "inputSchema": (tool.schema)(),
                    "annotations": {
                        // Under --read-only nothing writes, so saying otherwise
                        // would have a client warn about an operation this
                        // server will refuse.
                        "readOnlyHint": !tool.writes || self.read_only,
                        "destructiveHint": tool.writes && !self.read_only,
                        "idempotentHint": !tool.writes,
                        "openWorldHint": false,
                    },
                })
            })
            .collect::<Vec<_>>();
        json!({ "tools": listed })
    }

    fn call(&self, params: &Value) -> Outcome {
        let Some(name) = params["name"].as_str() else {
            return Outcome::Fail(ResponseError::invalid_params("name is required"));
        };
        let Some(tool) = tools::find(name) else {
            return Outcome::Fail(ResponseError::new(
                error_codes::INVALID_PARAMS,
                format!("unknown tool: {name}"),
            ));
        };
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));

        let mut argv = match tools::argv_for(tool, &arguments) {
            Ok(argv) => argv,
            Err(detail) => return Outcome::Fail(ResponseError::invalid_params(detail)),
        };
        if name == "paredit_lint" {
            let position = argv
                .iter()
                .position(|arg| arg == "--")
                .unwrap_or(argv.len());
            let mut flags = Vec::new();
            if arguments.get("include_zero_rules").and_then(Value::as_bool) != Some(true) {
                flags.push("--active-rules-only".to_owned());
            }
            if let Some(n) = arguments.get("max_findings").and_then(Value::as_u64) {
                flags.push(format!("--max-findings={n}"));
            }
            argv.splice(position..position, flags);
        }

        // Refused before the process starts, not after. `--read-only` is a
        // promise about the filesystem, and a check that ran afterwards would
        // be a report.
        let effects = paredit_core_safety::authority::classify_arguments(&argv);
        let nested_server =
            effects.contains(&paredit_core_safety::authority::CommandEffect::ResidentServer);
        let denied = effects.into_iter().any(|effect| {
            paredit_core_safety::authority::current()
                .check(effect, None)
                .is_err()
        });
        let dry_run_denied = if paredit_core_safety::authority::current().dry_run {
            let mut options = true;
            let preview = argv
                .iter()
                .filter(|arg| {
                    if arg.as_str() == "--" {
                        options = false;
                    }
                    !options || arg.as_str() != "--write"
                })
                .cloned()
                .collect::<Vec<_>>();
            paredit_core_safety::authority::classify_arguments(&preview)
                .into_iter()
                .any(|effect| {
                    paredit_core_safety::authority::current()
                        .check(effect, None)
                        .is_err()
                })
        } else {
            false
        };
        if nested_server
            || dry_run_denied
            || self.read_only
                && (tools::writes(&argv)
                    || denied
                    || !crate::presentation::cli::valid_invocation(&argv))
        {
            let reason = if nested_server {
                "nested servers are not permitted"
            } else if dry_run_denied {
                "refusal.dry-run"
            } else {
                "this server is read-only"
            };
            return Outcome::Reply(json!({
                "content": [{
                    "type": "text",
                    "text": format!(
                        "refused: {reason}: paredit {}",
                        argv.join(" "),
                    ),
                }],
                "isError": true,
            }));
        }

        argv.insert(0, "--compact-json".to_owned());
        match tools::run(&argv) {
            Ok(mut output) => {
                if name == "paredit_capabilities" && output.code == 0 {
                    if let Ok(mut catalog) = serde_json::from_str::<Value>(&output.stdout) {
                        if let Some(object) = catalog.as_object_mut() {
                            object.remove("global_args");
                            object.remove("about");
                        }
                        fn compact(commands: &mut Value) {
                            if let Some(commands) = commands.as_array_mut() {
                                for command in commands {
                                    if let Some(object) = command.as_object_mut() {
                                        object.remove("about");
                                        if let Some(args) =
                                            object.get_mut("args").and_then(Value::as_array_mut)
                                        {
                                            for arg in args {
                                                if let Some(arg) = arg.as_object_mut() {
                                                    arg.remove("help");
                                                    arg.remove("long_help");
                                                }
                                            }
                                        }
                                        if let Some(children) = object.get_mut("commands") {
                                            compact(children);
                                        }
                                    }
                                }
                            }
                        }
                        compact(&mut catalog["commands"]);
                        if arguments
                            .as_object()
                            .is_some_and(|object| object.is_empty())
                        {
                            fn count(commands: &Value) -> usize {
                                commands.as_array().map_or(0, |items| {
                                    items.iter().map(|item| 1 + count(&item["commands"])).sum()
                                })
                            }
                            let mut index = serde_json::Map::new();
                            if let Some(namespaces) = catalog["commands"].as_array() {
                                for namespace in namespaces {
                                    if let Some(name) = namespace["name"].as_str() {
                                        index.insert(
                                            name.to_owned(),
                                            json!(count(&namespace["commands"])),
                                        );
                                    }
                                }
                            }
                            catalog["commands"] = Value::Object(index);
                            catalog["instructions"] = json!(
                                "Specify namespace to list its commands; add summary for names only."
                            );
                        }
                        if let Ok(text) = serde_json::to_string(&catalog) {
                            output.stdout = text;
                        }
                    }
                }
                if name == "paredit_format"
                    && output.code == 0
                    && arguments
                        .get("mode")
                        .and_then(Value::as_str)
                        .unwrap_or("diff")
                        == "diff"
                    && output.stdout.is_empty()
                {
                    output.stdout = "{\"changed\":false}".to_owned();
                }
                if name == "paredit_format"
                    && arguments.get("mode").and_then(Value::as_str) == Some("check")
                    && output.stderr.contains(" is not formatted; drop --check")
                {
                    output.stderr = "File is not formatted; use mode diff to see changes or mode full for the formatted text.".to_owned();
                }
                Outcome::Reply(tools::call_result(&output, tools::writes(&argv)))
            }
            Err(detail) => Outcome::Fail(ResponseError::new(error_codes::INTERNAL_ERROR, detail)),
        }
    }
}

/// The resources a client can read without calling a tool.
///
/// The catalog is a resource rather than only a tool because it is *reference*:
/// a client can attach it to context once instead of spending a tool call on it
/// every session.
fn resource_list() -> Value {
    json!({
        "resources": [
            {
                "uri": "paredit://capabilities",
                "name": "Command catalog",
                "description": "Every command, flag, default, enum value, and the per-dialect \
                                support matrix, generated from the argument parser itself.",
                "mimeType": "application/json",
            },
            {
                "uri": "paredit://capabilities-schema",
                "name": "Command catalog JSON Schema",
                "description": "The draft 2020-12 schema the catalog conforms to.",
                "mimeType": "application/schema+json",
            },
            {
                "uri": "paredit://lint-rules",
                "name": "Lint rule reference",
                "description": "Every lint rule with its category, severity, dialects, \
                                rationale, and whether it can be fixed automatically.",
                "mimeType": "text/markdown",
            },
        ],
    })
}

fn read_resource(params: &Value) -> Outcome {
    let Some(uri) = params["uri"].as_str() else {
        return Outcome::Fail(ResponseError::invalid_params("uri is required"));
    };
    let (argv, mime): (&[&str], &str) = match uri {
        "paredit://capabilities" => (
            &[
                "inspect",
                "capabilities",
                "--output",
                "json",
                "--schema-version",
                "3",
            ],
            "application/json",
        ),
        "paredit://capabilities-schema" => (
            &[
                "inspect",
                "capabilities",
                "--emit",
                "schema",
                "--schema-version",
                "3",
            ],
            "application/schema+json",
        ),
        "paredit://lint-rules" => (&["inspect", "lint", "--docs"], "text/markdown"),
        other => {
            return Outcome::Fail(ResponseError::new(
                error_codes::INVALID_PARAMS,
                format!("unknown resource: {other}"),
            ));
        }
    };

    let argv: Vec<String> = argv.iter().map(|part| (*part).to_owned()).collect();
    match tools::run(&argv) {
        Ok(output) if output.code != 0 => Outcome::Fail(ResponseError::new(
            error_codes::INTERNAL_ERROR,
            format!("resource command failed with exit code {}", output.code),
        )),
        Ok(output) => Outcome::Reply(json!({
            "contents": [{ "uri": uri, "mimeType": mime, "text": output.stdout }],
        })),
        Err(detail) => Outcome::Fail(ResponseError::new(error_codes::INTERNAL_ERROR, detail)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(method: &str, params: Value) -> Request {
        Request {
            method: method.to_owned(),
            params,
            id: Some(json!(1)),
        }
    }

    fn call(server: &mut Server, method: &str, params: Value) -> Value {
        let mut notify = |_: &str, _: Value| {};
        match server.handle(request(method, params), &mut notify) {
            Outcome::Reply(value) => value,
            other => panic!("expected a reply from {method}, got {other:?}"),
        }
    }

    #[test]
    fn initialize_answers_the_version_this_server_implements() {
        let mut server = Server::default();
        // A client asking for a version this server does not speak must be told
        // what it does speak, not have its own version echoed back.
        let result = call(
            &mut server,
            "initialize",
            json!({ "protocolVersion": "2099-01-01" }),
        );
        assert_eq!(result["protocolVersion"], PROTOCOL_VERSION);
        assert!(result["capabilities"]["tools"].is_object(), "{result}");
        assert!(result["capabilities"]["resources"].is_object(), "{result}");
    }

    /// The catalogue is small on purpose. If it grows toward the command count,
    /// the reason for having a `run` tool has been forgotten.
    #[test]
    fn the_tool_catalogue_stays_small_enough_to_choose_from() {
        let mut server = Server::default();
        let listed = call(&mut server, "tools/list", json!({}));
        let count = listed["tools"].as_array().expect("tools").len();
        assert!(
            (1..=12).contains(&count),
            "{count} tools is past what a model should have to choose between; \
             reach the rest through paredit_run"
        );
    }

    #[test]
    fn a_read_only_server_reports_every_tool_as_read_only() {
        let mut server = Server {
            read_only: true,
            initialized: true,
        };
        let listed = call(&mut server, "tools/list", json!({}));
        for tool in listed["tools"].as_array().expect("tools") {
            assert_eq!(
                tool["annotations"]["readOnlyHint"], true,
                "{}",
                tool["name"]
            );
            assert_eq!(tool["annotations"]["destructiveHint"], false);
        }
    }

    /// The refusal has to happen before the process starts. A check that ran
    /// afterwards would be a report, not a promise.
    #[test]
    fn a_read_only_server_refuses_a_writing_command_without_running_it() {
        let mut server = Server {
            read_only: true,
            initialized: true,
        };
        let result = call(
            &mut server,
            "tools/call",
            json!({
                "name": "paredit_run",
                "arguments": { "args": ["edit", "format", "--file", "a.lisp", "--write"] },
            }),
        );
        assert_eq!(result["isError"], true);
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        assert!(text.contains("read-only"), "{text}");
    }

    #[test]
    fn an_unknown_tool_is_named_in_the_error() {
        let mut server = Server {
            initialized: true,
            ..Server::default()
        };
        let mut notify = |_: &str, _: Value| {};
        let outcome = server.handle(
            request("tools/call", json!({ "name": "paredit_telepathy" })),
            &mut notify,
        );
        match outcome {
            Outcome::Fail(error) => assert!(error.message.contains("telepathy"), "{error:?}"),
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn calls_before_initialize_are_rejected() {
        let mut server = Server::default();
        let mut notify = |_: &str, _: Value| {};
        let outcome = server.handle(
            request("tools/call", json!({"name": "paredit_capabilities"})),
            &mut notify,
        );
        assert!(
            matches!(outcome, Outcome::Fail(error) if error.code == error_codes::INVALID_REQUEST)
        );
    }

    #[test]
    fn the_resource_list_offers_the_catalog_and_the_rule_reference() {
        let mut server = Server::default();
        let listed = call(&mut server, "resources/list", json!({}));
        let uris: Vec<&str> = listed["resources"]
            .as_array()
            .expect("resources")
            .iter()
            .filter_map(|resource| resource["uri"].as_str())
            .collect();
        assert!(uris.contains(&"paredit://capabilities"), "{uris:?}");
        assert!(uris.contains(&"paredit://lint-rules"), "{uris:?}");
    }

    /// A client that sees a capability and gets a method error logs one every
    /// session. Declaring the empty list is cheaper than the noise.
    #[test]
    fn prompts_are_declared_empty_rather_than_unimplemented() {
        let mut server = Server::default();
        assert_eq!(
            call(&mut server, "prompts/list", json!({}))["prompts"],
            json!([])
        );
    }
}
