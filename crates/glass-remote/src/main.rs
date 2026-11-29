//! glass-remote: Remote Desktop.
//!   glass-remote            open the window
//!   glass-remote NAME       open it and connect to a saved computer
//!   glass-remote --share    open it on "Share this computer"
use glass_remote::app::{App, Tools, View};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("--help" | "-h")) {
        println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
    let mut app = App::new(glass_ui::settings::config_dir(), home, Tools::default());
    match args.first().map(String::as_str) {
        Some("--share") => app.go(View::Share),
        Some(name) if !name.starts_with('-') => {
            if !app.connect_to(name) {
                eprintln!("glass-remote: no saved computer called {name}");
                std::process::exit(2);
            }
        }
        _ => {}
    }
    if let Err(e) = glass_app::run(app) {
        eprintln!("glass-remote: {e}");
        std::process::exit(1);
    }
}
