//! glass-ssh: saved computers, SSH keys and terminals.
//!   glass-ssh              open the window
//!   glass-ssh HOST         open it and connect to a saved computer or an alias from ~/.ssh/config
//!   glass-ssh --list       the computers it knows
use glass_ssh::app::{App, Tools};
use glass_ssh::model::Action;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = glass_ui::settings::config_dir();
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
    match args.first().map(String::as_str) {
        Some("--help" | "-h") => println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n")),
        Some("--list") => {
            let (book, notice) = glass_ssh::model::Book::load(&config);
            if let Some(n) = notice {
                eprintln!("glass-ssh: {n}");
            }
            for h in book.hosts.iter().chain(&glass_ssh::model::from_ssh_config(&home)) {
                println!("{}\t{}{}", h.title(), h.target(), if h.from_config { "\t(~/.ssh/config)" } else { "" });
            }
        }
        other => {
            let mut app = App::new(config, home, Tools::default());
            if let Some(name) = other {
                let found = app.book.hosts.iter().chain(&app.config_hosts).find(|h| h.title().eq_ignore_ascii_case(name) || h.address == name).cloned();
                match found {
                    Some(h) => {
                        app.show(h);
                        app.act(Action::Shell);
                    }
                    None => {
                        eprintln!("glass-ssh: no saved computer called {name}");
                        std::process::exit(2);
                    }
                }
            }
            if let Err(e) = glass_app::run(app) {
                eprintln!("glass-ssh: {e}");
                std::process::exit(1);
            }
        }
    }
}
