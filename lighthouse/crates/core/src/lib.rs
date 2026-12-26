//! Everything the shell decides without asking Windows. All of it is unit-tested.
pub mod calc;
pub mod clock;
pub mod date;
pub mod edit;
pub mod feeds;
pub mod i18n;
pub mod ics;
pub mod letters;
pub mod removal;
pub mod search;
pub mod startfolders;
pub mod startmenu;
pub mod startpins;
pub mod store;
pub mod tasks;

pub use smooth_shapes::{color, geom, rect, Rect};

/// The one place the product name lives.
pub const APP: &str = "Lighthouse";
