//! UI-independent native desktop models and focused contract tests.
#[cfg(all(test, target_os = "linux", feature = "visual-export"))]
mod backdrop_blur_tests;
#[cfg(all(test, feature = "visual-export", target_os = "linux"))]
mod alpha_fade_tests;
#[cfg(all(test, feature = "visual-export", target_os = "linux"))]
mod transcript_edge_fade;
#[cfg(all(test, feature = "visual-export"))]
extern crate gpui_kit as gpui;
#[cfg(all(test, feature = "visual-export", target_os = "linux"))]
mod scroll_momentum_tests;
#[cfg(all(test, feature = "visual-export", target_os = "linux"))]
mod scroll_composer_momentum_tests;
pub mod fonts;
pub mod native_state;
pub mod native_publication;
pub mod terminal_model;
pub mod streaming_reveal;
pub mod streaming_display;
pub mod session_picker;
pub mod neovim_model;
pub mod neovim_keys;

pub mod workspace_store;
pub mod workspace_window_state;
pub mod workspace_order;
pub mod startup_cache;

pub mod voice_conversation_model;

pub mod voice_delivery_model;
