use std::io::Write;
use std::process::{Command, Stdio};

use beals::hooks::prepend;
use serde_json::{Value, json};

#[test]
fn prepend_changes_only_the_command() {
    let input = json!({"cwd": "x", "tool_input": {"command": "cargo 'é'\nls", "timeout": 5000}});
    let answer = prepend(&input, "$Env:A='1'\r\n$Env:B='2'\r\n")
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&answer).unwrap(),
        json!({"hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "updatedInput": {"command": "$Env:A='1'\n$Env:B='2'\ncargo 'é'\nls", "timeout": 5000},
        }})
    );
    assert!(prepend(&input, "\r\n").unwrap().is_none());
    assert!(prepend(&json!({}), "$Env:A='1'").is_err());
}

/// Exit code 2 would block the tool call.
#[test]
fn a_broken_hook_exits_1() {
    let mut child = Command::new(std::env::var("CARGO_BIN_EXE_beals").unwrap())
        .args(["hooks", "ai", "run", "mise-path-pwsh"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"not json").unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("hook's input"));
}
