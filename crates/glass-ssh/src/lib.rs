//! SSH: saved computers (and those of your SSH configuration), keys, and a terminal for every connection. It runs
//! the OpenSSH programs and keeps no passwords.
pub mod app;
pub mod model;
pub use app::App;
