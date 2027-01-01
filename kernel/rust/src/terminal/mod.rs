//! Терминал: состояние, вывод, обработка ввода и команд, самодиагностика.

mod commands;
mod output;
mod selftest;
mod state;
mod ui;

pub use output::{clear, print, print_colored, print_u64, println, println_colored, scroll_by};
pub use selftest::run_self_tests;
pub use state::{
    COL_FG_CYAN, COL_FG_DEFAULT, COL_FG_GREEN, COL_FG_MUTED, COL_FG_RED, COL_FG_YELLOW,
};
pub use ui::{draw_into, handle_click, handle_key_event, init, take_dirty};
