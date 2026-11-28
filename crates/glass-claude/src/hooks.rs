//! The two small jobs Claude Code calls this program for: reporting a hook event, and the status line. Both read JSON
//! on standard input and write into the window's run folder. They never fail the session: errors are silent.
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const MAX: usize = 400;

fn lines(s: &Value) -> (Vec<String>, usize) {
    let s = s.as_str().unwrap_or("");
    let all = s.lines().count();
    (s.lines().take(MAX).map(|l| l.chars().take(400).collect()).collect(), all)
}

/// The events worth keeping from one hook call.
pub fn events(v: &Value) -> Vec<Value> {
    let state = |s: &str, msg: &str| json!({"e": "state", "s": s, "msg": msg});
    match v["hook_event_name"].as_str().unwrap_or("") {
        "SessionStart" if v["source"] != "compact" => vec![json!({"e": "start"})],
        "UserPromptSubmit" => vec![state("working", "")],
        "Stop" | "StopFailure" => vec![state("idle", "")],
        "SessionEnd" => vec![state("ended", "")],
        "Notification" if v["notification_type"] != "idle_prompt" => vec![state("attention", v["message"].as_str().unwrap_or("Claude is waiting for you"))],
        "PostToolUse" => {
            let (tool, input, said) = (v["tool_name"].as_str().unwrap_or(""), &v["tool_input"], &v["tool_response"]);
            // it is working again once a tool has run
            let mut out = vec![state("working", "")];
            let edit = |old: &Value, new: &Value, created: bool| {
                let ((del, removed), (add, added)) = (lines(old), lines(new));
                json!({"e": "edit", "file": input["file_path"], "new": created, "del": del, "add": add, "added": added, "removed": removed})
            };
            match tool {
                "Edit" => out.push(edit(&input["old_string"], &input["new_string"], false)),
                "Write" => out.push(edit(&Value::Null, &input["content"], said["type"] == "create")),
                "MultiEdit" => out.extend(input["edits"].as_array().into_iter().flatten().take(40).map(|e| edit(&e["old_string"], &e["new_string"], false))),
                "TodoWrite" => {
                    let list: Vec<Value> = input["todos"].as_array().into_iter().flatten().map(|t| json!([t["content"], t["status"]])).collect();
                    out.push(json!({"e": "todos", "list": list}));
                }
                "TaskCreate" => {
                    let id = said["task"]["id"].as_str().or_else(|| said["taskId"].as_str()).or_else(|| said["id"].as_str());
                    if let Some(id) = id {
                        out.push(json!({"e": "task", "id": id, "subject": input["subject"], "status": "pending"}));
                    }
                }
                "TaskUpdate" => out.push(json!({"e": "task", "id": input["taskId"], "subject": input["subject"], "status": input["status"]})),
                _ => {}
            }
            out
        }
        _ => vec![],
    }
}

fn input() -> Option<Value> {
    let mut text = String::new();
    std::io::stdin().take(8 << 20).read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}
/// `--hook RUN`: add the event to the run folder.
pub fn hook(run: &Path) {
    let Some(v) = input() else { return };
    let text: String = events(&v).iter().map(|e| format!("{e}\n")).collect();
    if !text.is_empty() {
        // one write, so lines from calls running at the same time do not mix
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(run.join("events.jsonl")) {
            let _ = f.write_all(text.as_bytes());
        }
    }
}
/// `--statusline RUN`: keep what the status line is told, and print a short line for the terminal.
pub fn statusline(run: &Path) {
    let Some(v) = input() else { return };
    let part = run.join(format!("status.{}", std::process::id()));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).truncate(true).write(true).mode(0o600).open(&part) {
        if f.write_all(v.to_string().as_bytes()).is_ok() {
            let _ = std::fs::rename(&part, run.join("status.json"));
        }
    }
    println!("{}", v["model"]["display_name"].as_str().unwrap_or(""));
}

/// The settings given to the session on its command line: hooks and a status line that report to this window. The
/// user's own settings files are not touched.
pub fn settings(program: &Path, run: &Path) -> Value {
    let quote = |p: &Path| format!("'{}'", p.display().to_string().replace('\'', "'\\''"));
    let command = |what: &str| json!({"type": "command", "command": format!("{} {what} {}", quote(program), quote(run))});
    let all = json!([{"hooks": [command("--hook")]}]);
    json!({
        "statusLine": command("--statusline"),
        "hooks": {
            "SessionStart": all, "UserPromptSubmit": all, "Stop": all, "StopFailure": all, "SessionEnd": all, "Notification": all,
            "PostToolUse": [{"matcher": "Edit|Write|MultiEdit|TodoWrite|TaskCreate|TaskUpdate", "hooks": [command("--hook")]}],
        }
    })
}
