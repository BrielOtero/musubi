//! Musubi's engine: it turns control presses into actions, and `musubi-platform` carries
//! them out. Only `store` knows about the system, for where the settings file lives.

pub mod action;
pub mod any_mouse;
pub mod binding;
pub mod command;
pub mod config;
pub mod engine;
pub mod scroll_import;
pub mod scrolling;
pub mod store;

pub use action::{
    Action, GlideAxis, GlideFrame, GlidePhase, MouseButton, Point, ScrollDirection, Step,
    SystemAction,
};
pub use binding::{Back, Binding, Direction, Gesture, Latch, Swipe};
pub use command::{Command, Os};
pub use config::{App, AppProfile, Config, InApp};
pub use engine::Engine;
pub use scrolling::{AppScrolling, Feel, Glide, Hold, Scrolling};
