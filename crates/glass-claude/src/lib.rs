//! Claude Studio: a window around the Claude Code command line tool. The conversation happens in a real terminal running
//! your own `claude`; around it are the files it edits, your commands and past sessions, the model, context, plan
//! limits and its task list. Nothing here talks to any service itself.
pub mod app;
pub mod data;
pub mod hooks;
pub mod improve;
pub use glass_term as term;
pub use app::App;
