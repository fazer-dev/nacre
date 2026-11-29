//! glass-markdown: write Markdown with a formatting toolbar and a live preview.
//!   glass-markdown [FILE...]
//! Keys: those of the Editor, and Ctrl+B bold, Ctrl+I italic, Ctrl+Shift+V cycles Write / Split / Preview,
//!       Ctrl+Shift+B the side bar. Unsaved text comes back if the editor or the session ends.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", include_str!("markdown_main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    let config = glass_ui::settings::config_dir();
    let prefs = config.join("markdown.json");
    let first_time = !prefs.exists();
    let mut app = glass_editor::App::new(Some(prefs), Some(config.join("markdown-backups")));
    app.markdown_mode();
    app.picker = Some(glass_ui::picker::program());
    // writing wants the room; Ctrl+Shift+B brings the side bar, and the choice is remembered
    if first_time {
        app.prefs.sidebar = false;
        app.prefs.wrap = true;
    }
    app.restore_backups();
    for a in args.iter().filter(|a| !a.starts_with("--")) {
        let p = glass_ui::mime::path_of(a);
        app.open(&std::path::absolute(&p).unwrap_or(p));
    }
    if app.tabs.is_empty() && app.root.is_none() {
        app.new_file();
    }
    if let Err(e) = glass_app::run(app) {
        eprintln!("glass-markdown: {e}");
        std::process::exit(1);
    }
}
