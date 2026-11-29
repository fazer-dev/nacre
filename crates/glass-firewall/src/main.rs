//! glass-firewall: Nacre's firewall (ufw) and the state of the other protections.
//!   glass-firewall            open the window
//!   glass-firewall --allow NAME[-tailscale]   open it asking whether to let a service in (ssh, remote-desktop, …)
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
        Some("--allow") => window(args.get(1).map(String::as_str)),
        Some(other) => {
            eprintln!("glass-firewall: unknown option {other}");
            std::process::exit(2);
        }
        None => window(None),
    }
}

fn window(allow: Option<&str>) {
    let fake = std::env::var("GLASS_SERVICES").is_ok_and(|v| v == "fake");
    let backend: Box<dyn backend::Backend> = if fake { Box::new(backend::Fake::new()) } else { Box::new(backend::Real::new()) };
    let mut app = app::App::new(backend);
    // a stand-in session reads nothing of this computer
    app.use_tools(fake.then(|| std::path::PathBuf::from("/nonexistent")));
    if let Some(name) = allow {
        if !app.offer_service(name) {
            eprintln!("glass-firewall: there is no service called {name}");
            std::process::exit(2);
        }
    }
    if let Err(e) = glass_app::run(app) {
        eprintln!("glass-firewall: {e}");
        std::process::exit(1);
    }
}
