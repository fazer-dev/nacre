//! glass-welcome: the first steps on a new Nacre computer: Wi-Fi, graphics drivers and 32-bit libraries, developer
//! tools, home folders, and (if wanted) the shared source and Claude Code.
fn main() {
    if matches!(std::env::args().nth(1).as_deref(), Some("--help" | "-h")) {
        println!("glass-welcome: set up a new Nacre computer. It opens by itself after installing and can be opened again.");
        return;
    }
    let home = std::env::var_os("HOME").map_or_else(|| "/".into(), std::path::PathBuf::from);
    if let Err(e) = glass_app::run(glass_welcome::App::new(home, std::path::PathBuf::from("/sys"))) {
        eprintln!("glass-welcome: {e}");
        std::process::exit(1);
    }
}
