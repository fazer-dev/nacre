//! glass-reader: shows README and other Markdown files as formatted documents.
//!   glass-reader [FILE...]      open a document (further files open in their own windows)
//! Keys: arrows/Space/PageUp/PageDown/Home/End scroll, Alt+Left/Right (or Backspace) back and forward,
//!       Ctrl+F find (Enter / Shift+Enter, F3), Ctrl+Plus/Minus/0 text size, Ctrl+B contents, Ctrl+E edit,
//!       Ctrl+C copies the whole document, F5 reloads (it also reloads by itself), Ctrl+W closes.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    let paths: Vec<_> = args.iter().filter(|a| !a.starts_with("--")).map(|a| glass_ui::mime::path_of(a)).map(|p| std::path::absolute(&p).unwrap_or(p)).collect();
    // each further document gets its own window
    for p in paths.iter().skip(1) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = glass_ui::mime::spawn(&[exe.display().to_string(), p.display().to_string()]);
        }
    }
    let mut reader = glass_reader::Reader::new(Some(glass_ui::settings::config_dir().join("reader.json")));
    if let Some(p) = paths.first() {
        reader.open(p);
    }
    if let Err(e) = glass_app::run(reader) {
        eprintln!("glass-reader: {e}");
        std::process::exit(1);
    }
}
