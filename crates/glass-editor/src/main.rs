//! glass-editor: a small code and text editor with the keys of VS Code.
//!   glass-editor [FILE[:LINE[:COLUMN]]...] [FOLDER]
//! Ctrl+Shift+P lists every command with its keys; Ctrl+P opens files; Ctrl+O opens with the file picker.
//! Unsaved text is kept in the Nacre configuration folder and comes back if the editor or the session ends.
use std::path::PathBuf;

/// `file:12:3` names a place in a file, unless a file by that whole name exists.
fn place(arg: &str) -> (PathBuf, Option<(usize, usize)>) {
    let whole = glass_ui::mime::path_of(arg);
    if whole.exists() {
        return (whole, None);
    }
    let mut parts: Vec<&str> = arg.rsplitn(3, ':').collect();
    parts.reverse();
    let number = |s: &&str| s.parse::<usize>().ok();
    match parts.as_slice() {
        [f, l, c] if number(l).is_some() && number(c).is_some() => (glass_ui::mime::path_of(f), Some((number(l).unwrap_or(1), number(c).unwrap_or(1)))),
        [f @ .., l] if !f.is_empty() && number(l).is_some() => (glass_ui::mime::path_of(&f.join(":")), Some((number(l).unwrap_or(1), 1))),
        _ => (whole, None),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    let config = glass_ui::settings::config_dir();
    let mut app = glass_editor::App::new(Some(config.join("editor.json")), Some(config.join("editor-backups")));
    app.picker = Some(glass_ui::picker::program());
    app.restore_backups();
    for a in args.iter().filter(|a| !a.starts_with("--")) {
        let (p, at) = place(a);
        let p = std::path::absolute(&p).unwrap_or(p);
        app.open(&p);
        if let Some((line, column)) = at {
            app.go_to(line.saturating_sub(1), column.saturating_sub(1), 0);
        }
    }
    if app.tabs.is_empty() && app.root.is_none() {
        app.new_file();
    }
    if let Err(e) = glass_app::run(app) {
        eprintln!("glass-editor: {e}");
        std::process::exit(1);
    }
}
