//! Remote Desktop: a front end to Moonlight (show another computer), Sunshine (share this one) and Tailscale (reach
//! each other from anywhere).
pub mod app;
pub mod model;
pub mod sunshine;
pub use app::App;
