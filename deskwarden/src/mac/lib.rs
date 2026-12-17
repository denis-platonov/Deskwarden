//! Deskwarden for macOS.
//!
//! * [`sign_in`]: which server, and what is remembered between launches.
//! * [`session`]: the worker that talks to the server and holds the keys.
//! * [`clip`]: copying, and taking it back.
//! * [`items`]: what an item looks like in the list and in the pane.
//! * [`look`]: fonts and colours.
//! * [`window`]: the egui window over all of them.

pub mod clip;
pub mod items;
pub mod look;
pub mod session;
pub mod sign_in;
pub mod window;
