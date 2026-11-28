//! glass-firewall: Nacre's firewall (ufw) and the state of the other protections.
//!   glass-firewall            open the window
//!   glass-firewall --status   print what anyone may read about the firewall
//!   glass-firewall --helper   (started with pkexec by the window) answer checked firewall requests
mod app;
mod backend;
mod ufw;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--help" | "-h") => println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n")),
        Some("--helper") => backend::helper_main(),
        Some("--status") => {
            let f = ufw::facts(std::path::Path::new("/"));
            println!("installed: {}\nenabled: {}", f.installed, f.enabled);
        }
        Some(other) => {
            eprintln!("glass-firewall: unknown option {other}");
            std::process::exit(2);
        }
        None => {
            let backend: Box<dyn backend::Backend> = if std::env::var("GLASS_SERVICES").is_ok_and(|v| v == "fake") { Box::new(backend::Fake::new()) } else { Box::new(backend::Real::new()) };
            if let Err(e) = glass_app::run(app::App::new(backend)) {
                eprintln!("glass-firewall: {e}");
                std::process::exit(1);
            }
        }
    }
}
