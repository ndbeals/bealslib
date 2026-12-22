//! Hooks that AI coding tools run: JSON on stdin, their answer on stdout.

use std::io::ErrorKind;
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use serde_json::{Value, json};
use usage_rs::ValueEnum;

#[derive(Clone, Copy, ValueEnum)]
pub enum AiHook {
    /// `PreToolUse` for PowerShell: puts mise's environment, PATH included, before the command
    MisePathPwsh,
}

/// The hook's answer to `input`, or `None` if it has nothing to change.
pub fn run(hook: AiHook, input: &str) -> Result<Option<String>> {
    let input: Value = serde_json::from_str(input).context("reading the hook's input")?;
    match hook {
        AiHook::MisePathPwsh => {
            let env = mise_env(input["cwd"].as_str())?;
            prepend(&input, &env)
        }
    }
}

/// What `mise env` prints for PowerShell in `cwd`; empty without mise, or if mise fails.
fn mise_env(cwd: Option<&str>) -> Result<String> {
    let mut mise = Command::new("mise");
    mise.args(["env", "-s", "pwsh"]).stderr(Stdio::inherit());
    if let Some(cwd) = cwd.filter(|cwd| !cwd.is_empty()) {
        mise.args(["-C", cwd]);
    }
    match mise.output() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        out => {
            let out = out.context("running mise")?;
            String::from_utf8(out.stdout).context("reading mise's output")
        }
    }
}

/// Answers with the tool's input, `env` put before its command.
pub fn prepend(input: &Value, env: &str) -> Result<Option<String>> {
    let env = env.replace('\r', "");
    let env = env.trim_end();
    if env.is_empty() {
        return Ok(None);
    }
    let mut tool_input = input["tool_input"].clone();
    let command = tool_input["command"]
        .as_str()
        .context("the hook's input has no tool_input.command")?;
    tool_input["command"] = format!("{env}\n{command}").into();
    let answer = json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "updatedInput": tool_input,
    }});
    Ok(Some(answer.to_string()))
}
