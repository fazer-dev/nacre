//! glass-sound-studio: Nacre's Sound Studio, opened from Settings → Sound.
//!   glass-sound-studio [PACK-FILE]   open the studio (and import the pack file, if one is given)
mod app;

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    glass_ui::sound::enable_output();
    let mut studio = app::App::new(glass_ui::settings::config_dir());
    if let Some(f) = args.first() {
        studio.import(std::path::Path::new(f));
    }
    if let Err(e) = glass_app::run(studio) {
        eprintln!("glass-sound-studio: {e}");
        std::process::exit(1);
    }
}
