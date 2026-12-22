//! Deskwarden for macOS.
//!
//! * [`sign_in`]: which server, and what is remembered between launches.
//! * [`session`]: the worker that talks to the server and holds the keys.
//! * [`touch`]: unlocking with Touch ID.
//! * [`clip`]: copying, and taking it back.
//! * [`desktop`]: the menu bar, shortcuts, sleep and login.
//! * [`fill`] and [`fill_view`]: typing a login into another app.
//! * [`icons`]: the websites' pictures.
//! * [`pane`]: the open item, in the shared details and edit screens.
//! * [`items`]: what an item looks like in the list and in the pane.
//! * [`look`]: what this window adds to `deskwarden-ui`'s look.
//! * [`auth_view`], [`vault_view`] and [`settings_view`]: the screens.
//! * [`window`]: the egui window over all of them.

pub mod auth_view;
pub mod boxes;
pub mod camera;
pub mod clip;
pub mod desktop;
pub mod dialogs;
pub mod fill;
pub mod fill_view;
pub mod health_view;
pub mod icon_pick;
pub mod icons;
pub mod items;
pub mod language;
pub mod look;
pub mod pane;
pub mod panel;
pub mod people;
pub mod rehearsal;
pub mod qr;
pub mod session;
pub mod settings_view;
pub mod shared_view;
pub mod sign_in;
pub mod touch;
pub mod transfer;
pub mod update;
pub mod vault_view;
pub mod window;
