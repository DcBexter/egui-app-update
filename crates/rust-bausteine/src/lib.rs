//! The shared crates behind one dependency. A program names the features it needs.
#[cfg(feature = "update")]
pub use egui_app_update as update;
