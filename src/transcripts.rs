//! Reads the commands AI agents ran out of their session files, for
//! `aka suggest --agents`. Local and read-only, like the shell history.

use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::agent::Agent;
use crate::paths::Paths;

/// Session folders that exist on this machine.
pub fn folders(paths: &Paths) -> Vec<PathBuf> {
    [
        Agent::Claude.dir(paths).join("projects"),
        Agent::Codex.dir(paths).join("sessions"),
        Agent::Codex.dir(paths).join("archived_sessions"),
    ]
    .into_iter()
    .filter(|d| d.is_dir())
    .collect()
}

/// Each command, in the forms worth a name: as it ran, and without its `| grep ...`.
pub fn read_commands(folders: &[PathBuf]) -> Vec<Vec<String>> {
    let mut files = Vec::new();
    for folder in folders {
        find_sessions(folder, &mut files, 0);
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for file in files {
        let Ok(file) = fs::File::open(file) else {
            continue;
        };
        // One line can hold a whole file an agent read, so stream them.
        for line in BufReader::new(file).split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&line);
            // Parsing every line would be slow, and most have no command.
            if !line.contains("\"tool_use\"") && !line.contains("_call\"") {
                continue;
            }
            if let Ok(value) = serde_json::from_str::<Value>(&line) {
                for (id, command) in commands_in(&value) {
                    // The same call can be saved more than once.
                    if id.is_empty() || seen.insert(id) {
                        out.extend(steps_worth_naming(&command));
                    }
                }
            }
        }
    }
    out
}

fn find_sessions(dir: &Path, files: &mut Vec<PathBuf>, depth: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // file_type doesn't follow symlinks, so this can't go in circles
        match entry.file_type() {
            Ok(t) if t.is_dir() && depth < 6 => find_sessions(&path, files, depth + 1),
            Ok(t) if t.is_file() && path.extension().is_some_and(|e| e == "jsonl") => {
                files.push(path);
            }
            _ => {}
        }
    }
}

/// The shell commands in one line of a session file, each with its call id.
fn commands_in(line: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    // Claude Code: message.content[] has {type: tool_use, name: Bash, input: {command}}
    for block in line
        .pointer("/message/content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if block["type"] == "tool_use"
            && matches!(block["name"].as_str(), Some("Bash" | "PowerShell"))
            && let Some(command) = block["input"]["command"].as_str()
        {
            out.push((text(&block["id"]), command.to_string()));
        }
    }
    // Codex: payload is a function_call whose arguments are JSON text, or a
    // local_shell_call with the command under action.
    let payload = &line["payload"];
    let found = match payload["type"].as_str() {
        Some("function_call") => payload["arguments"]
            .as_str()
            .and_then(|a| serde_json::from_str::<Value>(a).ok())
            .and_then(|a| codex_command(&a["cmd"]).or_else(|| codex_command(&a["command"]))),
        Some("local_shell_call") => codex_command(&payload["action"]["command"]),
        _ => None,
    };
    if let Some(command) = found {
        out.push((text(&payload["call_id"]), command));
    }
    out
}

/// Either a string, or a list like `["bash", "-lc", "git status"]`.
fn codex_command(value: &Value) -> Option<String> {
    if let Some(s) = value.as_str() {
        return Some(s.to_string());
    }
    let words: Vec<&str> = value.as_array()?.iter().filter_map(Value::as_str).collect();
    match words.as_slice() {
        [_, flag, script] if flag.starts_with('-') && flag.ends_with('c') => {
            Some(script.to_string())
        }
        [] => None,
        words => Some(words.join(" ")),
    }
}

/// Agents often write `cd /some/project && cargo test 2>&1 | tail -5`. The
/// part worth a name is `cargo test`, together with any `| grep ...` after it.
fn steps_worth_naming(command: &str) -> Vec<Vec<String>> {
    if command.contains('\n') || command.contains("<<") {
        return Vec::new();
    }
    let Some(steps) = split_outside_quotes(command, &["&&", "||", ";"]) else {
        return Vec::new();
    };
    // A loop or condition is a small script for one moment, and so are its pieces.
    if steps.iter().any(|s| is_script(s)) {
        return Vec::new();
    }
    steps.iter().filter_map(|s| forms(s)).collect()
}

/// Moving around, and how agents read files. Nobody needs a short name for
/// `sed -n 1,80p src/main.rs`.
const NOT_FOR_PEOPLE: &[&str] = &[
    "cd", "echo", "export", "sleep", "kill", "printf", "cat", "sed", "head", "tail", "ls", "grep",
    "rg", "find", "wc", "awk", "true", "pwd", "which", "mkdir", "rm", "cp", "mv", "touch",
];

/// A step as it was written, and without what its output went through.
fn forms(step: &str) -> Option<Vec<String>> {
    let first = step.split_whitespace().next()?;
    let assigns_only = split_outside_quotes(step, &[" "])?
        .iter()
        .all(|w| w.contains('='));
    if NOT_FOR_PEOPLE.contains(&first) || assigns_only {
        return None;
    }
    // Made for one session: temporary files, other processes, and variables
    // that only existed in that command.
    const ONE_OFF: &[&str] = &[
        "/tmp/",
        "/private/",
        "/var/folders/",
        "/.claude/",
        "\\Temp\\",
        "$",
        "`",
    ];
    if ONE_OFF.iter().any(|p| step.contains(p)) {
        return None;
    }
    let mut pipeline = split_outside_quotes(step, &["|"])?;
    // Agents cut long output short to save room. A person can scroll.
    let trims = |s: &String| matches!(s.split(' ').next(), Some("head" | "tail" | "cut"));
    while pipeline.len() > 1 && pipeline.last().is_some_and(trims) {
        pipeline.pop();
    }
    let quiet = |s: &str| {
        s.trim_end_matches("2>&1")
            .trim_end_matches("2>/dev/null")
            .trim()
            .to_string()
    };
    let bare = quiet(&pipeline[0]);
    let whole = quiet(&pipeline.join(" | "));
    // `> out.log` is a file someone wanted once
    let writes = |s: &str| {
        let s = s.replace("2>&1", "").replace("2>/dev/null", "");
        split_outside_quotes(&s, &[">"]).is_none_or(|parts| parts.len() > 1)
    };
    let mut out = Vec::new();
    for form in [whole, bare] {
        if !form.is_empty() && !writes(&form) && !out.contains(&form) {
            out.push(form);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn is_script(step: &str) -> bool {
    let first = step.split_whitespace().next().unwrap_or("");
    matches!(
        first,
        "for"
            | "while"
            | "until"
            | "if"
            | "case"
            | "do"
            | "done"
            | "then"
            | "fi"
            | "break"
            | "function"
    ) || first.starts_with(['(', '{', '!'])
}

/// Splits on any of `marks`, ignoring the ones inside quotes. Nothing if a quote never closes.
fn split_outside_quotes(text: &str, marks: &[&str]) -> Option<Vec<String>> {
    let mut parts = vec![String::new()];
    let mut quote = None;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if quote.is_none()
            && let Some(mark) = marks.iter().find(|m| rest.starts_with(**m))
        {
            parts.push(String::new());
            rest = &rest[mark.len()..];
            continue;
        }
        let mut taken = c.len_utf8();
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            // The next character is only text, except inside single quotes
            (None | Some('"'), '\\') => {
                taken += rest[1..].chars().next().map_or(0, char::len_utf8);
            }
            _ => {}
        }
        parts.last_mut()?.push_str(&rest[..taken]);
        rest = &rest[taken..];
    }
    let parts = parts.iter().map(|p| p.trim().to_string());
    quote.is_none().then(|| parts.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_claude_and_codex() {
        let claude = json!({"message": {"content": [
            {"type": "text", "text": "hi"},
            {"type": "tool_use", "id": "a", "name": "Bash", "input": {"command": "git status"}},
            {"type": "tool_use", "id": "b", "name": "Read", "input": {"file_path": "x"}}
        ]}});
        assert_eq!(commands_in(&claude), [("a".into(), "git status".into())]);
        let exec = json!({"payload": {"type": "function_call", "call_id": "c", "name": "exec_command",
            "arguments": "{\"cmd\":\"cargo test\"}"}});
        assert_eq!(commands_in(&exec), [("c".into(), "cargo test".into())]);
        let shell = json!({"payload": {"type": "function_call", "call_id": "d", "name": "shell",
            "arguments": "{\"command\":[\"bash\",\"-lc\",\"ls -la\"]}"}});
        assert_eq!(commands_in(&shell), [("d".into(), "ls -la".into())]);
        assert!(commands_in(&json!({"message": {"content": "plain"}})).is_empty());
    }

    #[test]
    fn keeps_the_part_worth_naming() {
        assert_eq!(
            steps_worth_naming("cd /x && cargo test --all 2>&1 | tail -5"),
            [["cargo test --all"]]
        );
        assert_eq!(
            steps_worth_naming(
                "git add -A; npm test 2>&1 | grep -E \"FAIL|a && b; c\" | head -20 || true"
            ),
            [
                vec!["git add -A"],
                vec!["npm test 2>&1 | grep -E \"FAIL|a && b; c\"", "npm test"],
            ]
        );
        assert!(steps_worth_naming("cat <<EOF\nx\nEOF").is_empty());
    }

    #[test]
    fn leaves_out_one_offs() {
        for command in [
            "for i in 1 2 3; do cargo test; sleep 5; done; cat out.log",
            "until grep -q done out.log; do sleep 5; done",
            "cat /private/tmp/x/out.log | tail -5",
            "D=/x; ls $D/full.log",
            "sed -n 1,80p src/main.rs",
            "APP=\"/Applications/My App\"",
            "swift build > build.log 2>&1",
            "echo \"never closed",
        ] {
            assert!(steps_worth_naming(command).is_empty(), "{command}");
        }
    }
}
