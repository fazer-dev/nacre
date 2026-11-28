//! glass-feedback: write down what needs fixing.
//!   glass-feedback                    open the app
//!   glass-feedback --list [--all]     print the open items (or all of them)
//!   glass-feedback --add TEXT         add an item
//!   glass-feedback --done ID [NOTE]   mark an item fixed, with a note about what was done
//!   glass-feedback --reopen ID [NOTE] open it again
//! The list is ~/.config/glass-desktop/feedback.json. See docs/FEEDBACK.md.
use glass_feedback::store::{Book, Status};
use glass_feedback::App;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let book = Book::standard();
    let id = |s: Option<&String>| s.and_then(|s| s.parse::<u64>().ok()).ok_or("give the item's number".to_string());
    let result: Result<(), String> = match args.first().map(String::as_str) {
        Some("--help" | "-h") => {
            println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
            Ok(())
        }
        Some("--list") => book.read().map(|items| print!("{}", glass_feedback::listing(&items, args.iter().any(|a| a == "--all")))),
        Some("--add") => book.add(&args[1..].join(" ")).map(drop),
        Some(c @ ("--done" | "--reopen")) => id(args.get(1)).and_then(|id| {
            let note = args.get(2..).map(|r| r.join(" ")).filter(|n| !n.is_empty());
            let status = if c == "--done" { Status::Done } else { Status::Open };
            if book.set_status(id, status, note.as_deref())? { Ok(()) } else { Err(format!("there is no item {id}")) }
        }),
        _ => glass_app::run(App::new(book)),
    };
    if let Err(e) = result {
        eprintln!("glass-feedback: {e}");
        std::process::exit(1);
    }
}
