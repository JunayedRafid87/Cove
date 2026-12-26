//! What every tool of Lighthouse is made of: windows, drawing, controls, settings.
//!
//! The interface is immediate: a [`View`] is asked to draw itself after every event, and each control
//! says right there what happened to it (`if ui.button("go", r, "Go") { … }`). Nothing is drawn
//! while nothing happens. See docs/KIT.md.
#![cfg(windows)]
pub mod app;
pub mod area;
pub mod drop;
pub mod gfx;
pub mod icons;
pub mod painter;
pub mod store;
pub mod ui;
pub mod win;

pub use app::{run, Cx, Look, Module, View, Waker, WinId};
pub use painter::{Align, Bitmap, Painter, TextStyle};
pub use smooth_core::APP;
pub use smooth_motion::{Animated, Spring};
pub use smooth_shapes::color::{rgb, Color, Palette};
pub use smooth_shapes::{rect, Rect};
pub use ui::{Edit, Response, Ui};
pub use win::{Kind, Place, Spec};
pub use windows::Win32::UI::Input::KeyboardAndMouse as keys;
