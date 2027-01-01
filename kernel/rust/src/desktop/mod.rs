//! Рабочий стол LutumOS: состояние, расположение, ввод и отрисовка.
//!
//! `state` — типы, константы и статическое состояние окон и иконок;
//! `layout` — расположение панели задач, сохранение раскладки и анимации;
//! `window` — обработка мыши над окнами; `render` — сборка кадра;
//! `chrome`, `icons`, `widgets` — отрисовка рамок, значков и виджетов.

mod chrome;
mod icons;
mod layout;
mod render;
mod state;
mod widgets;
mod window;


pub use layout::{init, is_editor_input_active, is_explorer_input_active, is_terminal_open};
pub use render::render;
