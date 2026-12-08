//! The chat window: startup logo, event loop, rendering, input editing,
//! and slash-command handling.

pub mod app;
pub mod input;
pub mod logo;
pub mod reply;
pub mod render;
pub mod theme;

pub use render::{print_dim, print_user, stream_assistant, terminal_size, Ui};
