//! Calendar: events kept on this computer.
pub mod app;
pub mod model;
pub mod store;
mod view;
pub use app::{App, Chosen, Dialog, Field, View};
pub use view::HOUR;
