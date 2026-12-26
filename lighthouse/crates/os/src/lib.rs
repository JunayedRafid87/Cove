//! What the tools ask of Windows. Most of it comes from Islet's platform crate.
#![cfg(windows)]
#![allow(dead_code)]
pub mod apps;
pub mod clipboard;
pub mod image;
pub mod stats;
pub mod util;
pub mod wallpaper;
pub mod web;

pub use windows::core::{Error, Result};
