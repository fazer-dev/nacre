fn main() {
    if matches!(std::env::args().nth(1).as_deref(), Some("--help" | "-h")) {
        println!("glass-calc: a calculator. Type or click; Enter or = gives the answer.");
        return;
    }
    if let Err(e) = glass_app::run(glass_calc::App::new()) {
        eprintln!("glass-calc: {e}");
        std::process::exit(1);
    }
}
