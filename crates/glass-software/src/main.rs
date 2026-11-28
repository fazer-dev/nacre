//! glass-software: installed packages, the Arch repositories, the AUR, Flatpak applications and updates.
//!   glass-software [--updates | --flatpak | --aur [WORDS]]
//! Installing and removing asks for an administrator password where needed; AUR packages show their build script first
//! and are built in a terminal window. See docs/SOFTWARE.md.
use glass_software::{App, Tab};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    let mut app = App::new(std::sync::Arc::new(glass_pkg::Real), Box::new(glass_software::run_change));
    match args.first().map(String::as_str) {
        Some("--updates") => app.show(Tab::Updates),
        Some("--flatpak") => app.show(Tab::Flatpak),
        Some("--aur") => {
            app.show(Tab::Aur);
            if let Some(q) = args.get(1) {
                app.search.set(q);
            }
        }
        _ => {}
    }
    if let Err(e) = glass_app::run(app) {
        eprintln!("glass-software: {e}");
        std::process::exit(1);
    }
}
