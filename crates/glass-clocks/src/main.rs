fn main() {
    if matches!(std::env::args().nth(1).as_deref(), Some("--help" | "-h")) {
        println!("glass-clocks: the time in other places, a stopwatch and a timer.");
        return;
    }
    if let Err(e) = glass_app::run(glass_clocks::App::new()) {
        eprintln!("glass-clocks: {e}");
        std::process::exit(1);
    }
}
