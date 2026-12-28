//! The user interface, in airsplice-player's design language.

// Color arithmetic, which needs no window.
pub use crate::color;
pub mod console;
mod view;

// The palette, icons and small components every Airsplice app shares.
pub use airsplice_ui::{icons, theme, widgets};
