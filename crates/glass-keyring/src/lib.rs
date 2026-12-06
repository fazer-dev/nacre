//! Passwords and Keys: the desktop's secret store. `store` keeps the secrets (encrypted on disk), `crypto` is the
//! session encryption that apps negotiate, `service` answers the freedesktop Secret Service on the session bus (what
//! browsers, Wi-Fi and chat apps use through libsecret), and `client` is how the manager window and Settings talk to it.
/// The program that is the keyring (this one when it is, else the one beside it or on the path), never a test program
/// that merely links to this library.
pub fn program() -> std::path::PathBuf {
    let own = std::env::current_exe().ok();
    if let Some(exe) = own.as_ref().filter(|e| e.file_name().is_some_and(|n| n == "glass-keyring")) {
        return exe.clone();
    }
    own.and_then(|e| e.parent().map(|d| d.join("glass-keyring"))).filter(|p| p.is_file()).unwrap_or_else(|| "glass-keyring".into())
}

pub mod client;
pub mod crypto;
pub mod gui;
pub mod service;
pub mod store;
