//! glass-calendar: a calendar with events kept on this computer and two-way sync with Google Calendar.
//!   glass-calendar               open the calendar
//! Keys: arrows move the day, PageUp/PageDown the screen, T today, M/W/D month, week and day, N new event,
//!       Tab picks an event, Enter opens, Delete removes, Ctrl+R or F5 sync, Ctrl+W close.
//! Connecting Google: docs/CALENDAR.md. Files: ~/.config/glass-desktop/calendar/ (private to you).
use glass_calendar::google::{Account, Web};
use glass_calendar::store::Store;
use glass_calendar::App;
use std::sync::Arc;

fn main() {
    if std::env::args().skip(1).any(|a| a == "--help" || a == "-h") {
        println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    let dir = glass_ui::settings::config_dir().join("calendar");
    // one calendar at a time: two would overwrite each other's changes
    use std::os::unix::fs::DirBuilderExt;
    if let Err(e) = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir) {
        eprintln!("glass-calendar: cannot create {}: {e}", dir.display());
        std::process::exit(1);
    }
    let lock = std::fs::File::create(dir.join("lock"));
    let lock = match lock {
        Ok(f) if f.try_lock().is_ok() => f,
        _ => {
            eprintln!("glass-calendar: the calendar is already open");
            let _ = glass_ui::mime::spawn(&["notify-send".into(), "Calendar".into(), "The calendar is already open.".into()]);
            std::process::exit(0);
        }
    };
    let (store, problem) = Store::open(dir.join("events.json"));
    let app = App::new(store, Account { dir }, Arc::new(Web::default()), problem);
    let result = glass_app::run(app);
    drop(lock);
    if let Err(e) = result {
        eprintln!("glass-calendar: {e}");
        std::process::exit(1);
    }
}
