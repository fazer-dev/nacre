//! Claude Studio around a stand-in `claude` (a small script): nothing here starts the real one or reads your files.
//! The stand-in calls the window's real hook and status-line commands from the settings it is given.
use glass_app::{Button, Program, Request};
use glass_claude::app::{App, Confirm, Pane};
use glass_claude::data::{self, State};
use glass_ui::edit::{Key, Mods};
use glass_ui::Canvas;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const STAND_IN: &str = r##"#!/usr/bin/env python3
import json, os, subprocess, sys
args = sys.argv[1:]
if args[:2] == ["auth", "status"]:
    print(json.dumps({"loggedIn": True})); sys.exit(0)
settings = json.load(open(args[args.index("--settings") + 1]))
project = os.getcwd()
def hook(event):
    cmd = settings["hooks"][event["hook_event_name"]][0]["hooks"][0]["command"]
    subprocess.run(cmd, shell=True, input=json.dumps(event).encode(), check=True)
hook({"hook_event_name": "SessionStart", "source": "startup"})
status = {"model": {"id": "claude-sonnet-5-5", "display_name": "Sonnet 5.5"}, "effort": {"level": "high"}, "version": "2.1.0",
          "context_window": {"context_window_size": 200000, "used_percentage": 31, "current_usage": {"input_tokens": 12000, "cache_read_input_tokens": 50000}},
          "rate_limits": {"five_hour": {"used_percentage": 42, "resets_at": 4102444800}, "seven_day": {"used_percentage": 83, "resets_at": 4102444800}}}
out = subprocess.run(settings["statusLine"]["command"], shell=True, input=json.dumps(status).encode(), capture_output=True, check=True).stdout.decode()
w = 56
print("\x1b[38;5;209m╭" + "─" * w + "╮\x1b[0m")
for line in ["Welcome to the stand-in", "args: " + " ".join(a for a in args if a != args[args.index("--settings") + 1]), "status line: " + out.strip(), "folder: " + os.path.basename(project)]:
    print("\x1b[38;5;209m│\x1b[0m " + line.ljust(w - 2) + " \x1b[38;5;209m│\x1b[0m")
print("\x1b[38;5;209m╰" + "─" * w + "╯\x1b[0m")
print("\x1b[1mbold\x1b[0m \x1b[32mgreen\x1b[0m \x1b[38;2;255;120;200mtruecolor\x1b[0m \x1b[7minverse\x1b[0m ▀▄█▌▐░▒▓ ┌┬┐├┼┤└┴┘ 中文 ✓")
sys.stdout.write("> "); sys.stdout.flush()
for line in sys.stdin:
    line = line.rstrip("\n")
    if line == "work":
        hook({"hook_event_name": "UserPromptSubmit"})
        hook({"hook_event_name": "PostToolUse", "tool_name": "Edit", "tool_input": {"file_path": project + "/src/main.rs", "old_string": "fn main() {}\n", "new_string": "fn main() {\n    println!(\"hello\");\n}\n"}, "tool_response": {}})
        hook({"hook_event_name": "PostToolUse", "tool_name": "Write", "tool_input": {"file_path": project + "/NOTES.md", "content": "# Notes\nit's \"quoted\"\n"}, "tool_response": {"type": "create"}})
        for i, (s, st) in enumerate([("Read the code", "completed"), ("Print a greeting from the main function and check it builds", "in_progress"), ("Write notes", "pending")]):
            hook({"hook_event_name": "PostToolUse", "tool_name": "TaskCreate", "tool_input": {"subject": s}, "tool_response": {"task": {"id": str(i + 1)}}})
            hook({"hook_event_name": "PostToolUse", "tool_name": "TaskUpdate", "tool_input": {"taskId": str(i + 1), "status": st}, "tool_response": {}})
        print("working on it")
    elif line == "ask":
        hook({"hook_event_name": "Notification", "message": "May I run the tests?"})
    elif line == "done":
        hook({"hook_event_name": "Stop"})
        print("finished")
    elif line == "exit":
        sys.exit(0)
    else:
        print("got [" + line + "]")
    sys.stdout.write("> "); sys.stdout.flush()
"##;

struct T {
    a: App,
    c: Canvas,
    d: PathBuf,
}
impl T {
    fn wait(&mut self, what: &str, until: impl Fn(&App) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            self.a.tick();
            self.a.render(&mut self.c);
            if until(&self.a) {
                return;
            }
            assert!(Instant::now() < end, "timed out waiting for {what}\nscreen:\n{}\nerror: {:?}", self.a.term.as_ref().map(|t| t.screen()).unwrap_or_default(), self.a.error);
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn screen(&mut self, has: &str) {
        let has = has.to_string();
        self.wait(&has.clone(), move |a| a.term.as_ref().is_some_and(|t| t.screen().contains(&has)));
    }
    fn click(&mut self, name: &str) {
        self.a.render(&mut self.c);
        let r = self.a.control(name).unwrap_or_else(|| panic!("no control {name}"));
        self.a.press(Button::Left, r.x + r.w / 2.0, r.y + r.h / 2.0, Mods::default());
        self.a.release(Button::Left, r.x, r.y);
        self.a.render(&mut self.c);
    }
    fn typed(&mut self, s: &str) {
        for ch in s.chars() {
            self.a.key(Key::Char(ch), Mods::default());
        }
        self.a.key(Key::Enter, Mods::default());
    }
    fn shot(&mut self, name: &str) {
        for _ in 0..3 {
            self.a.tick();
            self.a.render(&mut self.c);
            std::thread::sleep(Duration::from_millis(40));
        }
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&shots).unwrap();
            self.c.save_png(&Path::new(&shots).join(name)).unwrap();
        }
    }
}

#[test]
fn the_studio_follows_a_session() {
    // a folder with a space and a quote: the commands given to the session must survive it
    let d = std::env::temp_dir().join(format!("glass studio's {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let project = d.join("project");
    let claude = d.join("claude");
    let run = d.join("run");
    for p in [project.join("src"), project.join(".claude/commands"), claude.join("projects/p"), claude.join("skills/tidy"), run.clone()] {
        std::fs::create_dir_all(p).unwrap();
    }
    std::fs::write(project.join("CLAUDE.md"), "# Project\nrules\n").unwrap();
    std::fs::write(project.join(".claude/commands/deploy.md"), "deploy").unwrap();
    std::fs::write(claude.join("skills/tidy/SKILL.md"), "tidy").unwrap();
    let other = d.join("other-project");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(claude.join("projects/p/abc-123.jsonl"), format!("{{\"type\":\"user\",\"cwd\":\"{}\",\"message\":{{\"content\":\"Fix the login bug please\"}}}}\n{{\"type\":\"ai-title\",\"aiTitle\":\"Login bug fix\"}}\n", other.display())).unwrap();
    std::fs::write(claude.join("projects/p/def-456.jsonl"), format!("{{\"type\":\"user\",\"cwd\":\"{}\",\"message\":{{\"content\":[{{\"type\":\"text\",\"text\":\"Draw me a diagram of the system\"}}]}}}}\n", project.display())).unwrap();
    let fake = d.join("claude-stand-in");
    std::fs::write(&fake, STAND_IN).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    unsafe {
        std::env::set_var("GLASS_CONFIG_DIR", d.join("config"));
        std::env::set_var("CLAUDE_CONFIG_DIR", &claude);
        std::env::set_var("GLASS_SOUNDS", "off");
    }
    let program = PathBuf::from(env!("CARGO_BIN_EXE_glass-claude"));
    let mut a = App::new(fake.display().to_string(), program, run.clone(), Some(project.clone()));
    a.start(vec![]);
    let mut t = T { a, c: Canvas::new(1240, 740), d };
    t.screen("Welcome to the stand-in");
    t.screen("status line: Sonnet 5.5");
    t.wait("the status", |a| a.live.status.context.is_some() && a.signed_in == Some(true));
    let s = t.a.live.status.clone();
    assert_eq!((s.effort.as_str(), s.context.unwrap().1, s.session.clone().unwrap().used, s.week.clone().unwrap().used), ("high", 62000, 42.0, 83.0));
    // typing reaches the program
    t.typed("hello there");
    t.screen("got [hello there]");
    t.typed("work");
    t.wait("the edits and tasks", |a| a.live.edits.len() == 2 && a.live.tasks.len() == 3 && a.live.tasks[2].status == "pending" && a.live.state == State::Working);
    assert!(t.a.live.edits[0].created && t.a.live.edits[0].file.ends_with("NOTES.md"));
    assert_eq!((t.a.live.edits[1].added, t.a.live.edits[1].removed), (3, 1));
    t.shot("161-claude-studio.png");
    // closing a busy session asks first
    assert!(!t.a.close() && t.a.confirm == Some(Confirm::Close));
    t.click("no");
    assert!(t.a.confirm.is_none());
    t.click(&format!("edit:{}", project.join("src/main.rs").display()));
    assert_eq!(t.a.tab.as_deref(), Some(project.join("src/main.rs").as_path()));
    t.shot("162-claude-diff.png");
    t.click(&format!("open:{}", project.join("src/main.rs").display()));
    assert!(t.a.requests().iter().any(|r| matches!(r, Request::Spawn(v) if v[0].ends_with("glass-editor"))));
    t.click("tab:terminal");
    t.typed("ask");
    t.wait("the question", |a| a.live.state == State::Attention("May I run the tests?".into()));
    t.typed("done");
    t.wait("idle", |a| a.live.state == State::Idle);
    // commands are typed into the session
    t.click("pane:Commands");
    assert!(t.a.pane == Pane::Commands && t.a.commands.iter().any(|c| c.0 == "/deploy") && t.a.commands.iter().any(|c| c.0 == "/tidy"));
    t.shot("163-claude-commands.png");
    t.click("command:/compact");
    t.screen("got [/compact]");
    t.click("command:/rename");
    t.typed("tidy up");
    t.screen("got [/rename tidy up]");
    // the filter narrows the list
    t.click("field:filter");
    for ch in "deploy".chars() {
        t.a.key(Key::Char(ch), Mods::default());
    }
    t.a.render(&mut t.c);
    assert!(t.a.control("command:/compact").is_none());
    t.click("pin:/deploy");
    t.a.key(Key::Escape, Mods::default());
    t.a.filter.set("");
    assert!(t.a.pinned.contains(&"/deploy".to_string()));
    // model and effort
    t.click("models");
    t.click("model:0");
    t.screen("got [/model claude-opus-5-5]");
    t.click("effort:max");
    t.screen("got [/effort max]");
    // selection copies
    let r = t.a.control("models").unwrap();
    assert!(r.x > 900.0);
    // past sessions
    t.click("pane:Sessions");
    t.wait("sessions", |a| a.sessions.as_ref().is_some_and(|s| s.len() == 2));
    let titles: Vec<String> = t.a.sessions.as_ref().unwrap().iter().map(|s| s.title.clone()).collect();
    assert!(titles.contains(&"Login bug fix".to_string()) && titles.contains(&"Draw me a diagram of the system".to_string()), "{titles:?}");
    t.shot("164-claude-sessions.png");
    t.click("session:abc-123");
    t.screen("args: --settings --resume abc-123");
    t.screen("folder: other-project");
    assert!(t.a.live.edits.is_empty() && t.a.folder == other);
    t.typed("exit");
    t.wait("the end", |a| a.term.as_ref().is_some_and(|t| t.exited == Some(Some(0))));
    assert!(t.a.close());
    t.shot("165-claude-ended.png");
    t.click("again");
    t.screen("Welcome to the stand-in");
    // small windows still work
    for (w, h) in [(500, 360), (800, 520), (1900, 1100)] {
        t.c = Canvas::new(w, h);
        // the screen is re-flowed to the new size; the prompt stays
        t.screen(">");
        if w == 800 {
            t.shot("166-claude-narrow.png");
        }
    }
    // not installed: said plainly
    let mut a = App::new("glass-no-such-claude".into(), "x".into(), run, Some(project));
    a.start(vec![]);
    assert!(a.term.is_none() && a.error.as_ref().is_some_and(|e| e.contains("not installed")));
    let _ = std::fs::remove_dir_all(&t.d);
}

#[test]
fn reports_are_read_with_care() {
    let v: serde_json::Value = serde_json::from_str(r#"{"hook_event_name":"PostToolUse","tool_name":"TodoWrite","tool_input":{"todos":[{"content":"a","status":"completed"},{"content":"b","status":"pending"}]}}"#).unwrap();
    let events = glass_claude::hooks::events(&v);
    let mut live = data::Live::default();
    events.iter().for_each(|e| live.event(e));
    assert_eq!(live.tasks.len(), 2);
    assert!(glass_claude::hooks::events(&serde_json::json!({"hook_event_name": "SessionStart", "source": "compact"})).is_empty(), "compacting keeps the lists");
    assert!(glass_claude::hooks::events(&serde_json::json!({"hook_event_name": "Notification", "notification_type": "idle_prompt"})).is_empty());
    assert_eq!(data::parse_status(&serde_json::json!({})), data::Status::default());
    let s = data::parse_status(&serde_json::json!({"rate_limits": {"session": {"utilization": 250}}, "context_window": {"context_window_size": 100, "current_usage": {"input_tokens": 50}}}));
    assert_eq!((s.session.unwrap().used, s.context.unwrap().0), (100.0, 50.0));
    assert_eq!((glass_claude::app::until(1000, 940), glass_claude::app::until(8000, 0), glass_claude::app::until(0, 10)), ("in 1m".into(), "in 2h 13m".into(), "now".into()));
}
