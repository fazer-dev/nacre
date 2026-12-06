//! glass-keyring: `--daemon` serves the Secret Service, `--ask` asks for the password of a locked keyring, and with no
//! option the Passwords and Keys window opens.
use glass_keyring::gui::{App, Mode};

fn main() {
    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        Some("--help" | "-h") => println!("glass-keyring: the desktop's passwords and keys. --daemon serves them to programs, --ask asks for the password of a locked keyring; with no option the window opens."),
        Some("--daemon") => {
            if let Err(e) = glass_keyring::service::run(&glass_keyring::store::default_dir()) {
                eprintln!("glass-keyring: {e}");
                std::process::exit(1);
            }
        }
        other => {
            let mode = if other == Some("--ask") { Mode::Ask } else { Mode::Manage };
            if let Err(e) = glass_app::run(App::new(mode)) {
                eprintln!("glass-keyring: {e}");
                std::process::exit(1);
            }
        }
    }
}
