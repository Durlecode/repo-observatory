pub mod activity;
pub mod app;
pub mod contracts;
pub mod error;
pub mod fs_util;
pub mod git;
pub mod harness;
pub mod local_modification;
pub mod mcp;
pub mod metadata;
pub mod process;
pub mod query;
pub mod settings;
pub mod time_util;
pub mod tray;
pub mod watcher;

pub use app::run;
