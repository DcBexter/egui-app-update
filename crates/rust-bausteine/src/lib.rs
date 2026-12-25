//! The shared crates behind one dependency. A program names the features it needs.
#[cfg(feature = "settings")]
pub use app_settings as settings;
#[cfg(feature = "update")]
pub use egui_app_update as update;
#[cfg(feature = "look")]
pub use egui_look as look;
#[cfg(feature = "window")]
pub use egui_window as window;
#[cfg(feature = "files")]
pub use files;
#[cfg(feature = "space")]
pub use space;
#[cfg(feature = "space-terminal")]
pub use space_terminal;
#[cfg(feature = "space-window")]
pub use space_window;
