//! glass-sync: Cloud Sync.
//!   glass-sync              open the window
//!   glass-sync --list       the syncs and how they last went
//!   glass-sync --run ID     run one now (what its timer does)
use glass_sync::{app::App, engine::Tools, model::{Book, last_outcome}, schedule::Scheduler};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (config, cache) = (glass_ui::settings::config_dir(), glass_ui::settings::cache_dir());
    let result: Result<(), String> = match args.first().map(String::as_str) {
        Some("--help" | "-h") => {
            println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
            Ok(())
        }
        Some("--list") => Book::load(&config).map(|b| {
            for t in &b.tasks {
                println!("{}  {}  ({})  {}", t.id, t.name, t.schedule_words(), last_outcome(&config, t.id).map_or("never run".into(), |o| o.words));
            }
        }),
        Some("--run") => match args.get(1).and_then(|s| s.parse::<u32>().ok()) {
            Some(id) => {
                let name = Book::load(&config).ok().and_then(|b| b.task(id).map(|t| t.name.clone())).unwrap_or_else(|| "Sync".into());
                let result = glass_sync::run_task(&config, &cache, &Tools::default(), id, false, |line| println!("{line}"));
                // said on the desktop too: a failure especially must not pass unseen
                let (title, words) = match &result {
                    Ok(w) => (format!("{name}: synced"), w.clone()),
                    Err(e) => (format!("{name}: the sync failed"), e.clone()),
                };
                let _ = std::process::Command::new("notify-send").args(["--app-name=Cloud Sync", "--hint=string:desktop-entry:glass-sync", "--", &title, &words]).status();
                result.map(|w| println!("{w}"))
            }
            None => Err("--run needs the sync's number".into()),
        },
        _ => glass_app::run(App::new(config, cache, Tools::default(), Scheduler::default())),
    };
    if let Err(e) = result {
        eprintln!("glass-sync: {e}");
        std::process::exit(1);
    }
}
