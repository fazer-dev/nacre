//! glass-print: the print window, with a preview.
//!   glass-print [FILE]     print a PDF, picture or text file (or save it as a PDF)
//!   glass-print --add      add a printer by its address
//! Printers are managed in Settings → Printers. See docs/PRINTING.md.
fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    let mut app = glass_print::App::new(std::sync::Arc::new(glass_pkg::Real));
    match args.first() {
        Some(a) if a == "--add" => app.add_mode(),
        Some(a) if a == "--" => {
            if let Some(f) = args.get(1) {
                app.open(std::path::Path::new(f));
            }
        }
        Some(f) => app.open(std::path::Path::new(f)),
        None => {}
    }
    if let Err(e) = glass_app::run(app) {
        eprintln!("glass-print: {e}");
        std::process::exit(1);
    }
}
