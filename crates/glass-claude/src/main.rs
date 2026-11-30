//! glass-claude: a window around the Claude Code command line tool (unofficial).
//!   glass-claude [FOLDER] [--resume SESSION]
//!   glass-claude --improve [feedback | WORDS]    work on Nacre itself (see docs/CLAUDE_STUDIO.md)
//!   glass-claude --restore                       put back the build saved before the last improvement
//!   glass-claude --save-build                    keep a copy of the installed build to go back to
//! It starts your installed `claude` in a terminal and shows what it is doing. See docs/CLAUDE_STUDIO.md.
//! (`--hook DIR` and `--statusline DIR` are how that session reports back to the window.)
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

/// A new folder only this user can read, for the session's reports.
fn run_folder() -> Result<PathBuf, String> {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    for n in 0..100 {
        let dir = base.join(format!("glass-claude-{}-{n}", std::process::id()));
        // fails if anything is already there, so nothing planted is used
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    Err("no folder for the session could be made".into())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--help" | "-h") => {
            println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
            return;
        }
        Some("--hook") => return args.get(1).map_or((), |d| glass_claude::hooks::hook(Path::new(d))),
        Some("--statusline") => return args.get(1).map_or((), |d| glass_claude::hooks::statusline(Path::new(d))),
        Some("--save-build") => {
            let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
            let stamp = chrono::Local::now().format("%Y-%m-%d_%H%M%S").to_string();
            match glass_claude::improve::save_build(&glass_claude::improve::prefix(&home), &stamp) {
                Ok(folder) => println!("{}", folder.display()),
                Err(e) => {
                    eprintln!("glass-claude: {e}");
                    std::process::exit(1);
                }
            }
            return;
        }
        Some("--restore") => {
            let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
            let result = glass_claude::improve::saved(&glass_claude::improve::prefix(&home)).first().map_or(Err("No saved build was found".to_string()), |s| glass_claude::improve::restore(&s.folder).map(|()| format!("Put back the build of {}. Reopen Nacre.", s.when)));
            match result {
                Ok(m) => println!("{m}"),
                Err(e) => {
                    eprintln!("glass-claude: {e}");
                    std::process::exit(1);
                }
            }
            return;
        }
        _ => {}
    }
    let improve = args.iter().position(|a| a == "--improve").map(|i| args[i + 1..].join(" "));
    let resume = args.iter().position(|a| a == "--resume").and_then(|i| args.get(i + 1)).cloned();
    let folder = args.first().filter(|a| !a.starts_with("--")).map(|a| std::path::absolute(a).unwrap_or_else(|_| a.into()));
    let run = run_folder().unwrap_or_else(|e| {
        eprintln!("glass-claude: {e}");
        std::process::exit(1);
    });
    let program = std::env::current_exe().unwrap_or_else(|_| "glass-claude".into());
    let command = std::env::var("GLASS_CLAUDE_COMMAND").unwrap_or_else(|_| {
        // a desktop started by a login manager may not search the folder Claude Code installs itself into
        let searched = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("claude").is_file()));
        let own = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/bin/claude")).filter(|p| !searched && p.is_file());
        own.map_or_else(|| "claude".into(), |p| p.display().to_string())
    });
    let mut app = glass_claude::App::new(command, program, run.clone(), folder);
    match improve {
        // "feedback" starts at once; words are put in the box to be sent or changed
        Some(w) if w == "feedback" => app.improve(glass_claude::improve::Task::Feedback),
        Some(w) => {
            app.show_improve();
            app.wish.set(&w);
        }
        None => app.start(resume.map(|id| vec!["--resume".to_string(), id]).unwrap_or_default()),
    }
    let result = glass_app::run(app);
    let _ = std::fs::remove_dir_all(run);
    if let Err(e) = result {
        eprintln!("glass-claude: {e}");
        std::process::exit(1);
    }
}
