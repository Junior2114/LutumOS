//! «Блокнот»: состояние, работа с текстом, ввод и отрисовка.

mod input;
mod render;
mod state;
mod text;

pub use input::{handle_click, handle_key_event, scroll_at};
pub use render::draw_into;
pub use state::{init, open_path, take_dirty, take_open_request};
