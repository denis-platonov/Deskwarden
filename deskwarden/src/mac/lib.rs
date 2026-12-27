//! Deskwarden for macOS, and for Linux.
//!
//! It was written for macOS and still says so in most places. What Linux does
//! instead is in `linux`, and nothing but the switches that choose it is
//! anywhere else.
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

/// Whether this is the Linux app, for the switches whose two sides both
/// compile everywhere.
#[cfg(target_os = "linux")]
pub const ON_LINUX: bool = true;
#[cfg(not(target_os = "linux"))]
pub const ON_LINUX: bool = false;

/// Whether the system lets this app type into others and hear its shortcuts
/// while they are in front. Wayland's have to be asked first.
#[cfg(target_os = "linux")]
pub fn reaches_other_apps() -> bool {
    x11::here() || wayland::this().is_some()
}
#[cfg(not(target_os = "linux"))]
pub fn reaches_other_apps() -> bool {
    true
}

pub mod auth_view;
pub mod boxes;
pub mod camera;
pub mod clip;
pub mod desktop;
pub mod dialogs;
pub mod fill;
pub mod frame;
pub mod fill_view;
pub mod health_view;
pub mod icon_pick;
pub mod icons;
pub mod items;
pub mod key_page;
pub mod language;
#[cfg(target_os = "linux")]
pub mod linux;
pub mod look;
pub mod pane;
pub mod panel;
#[cfg(target_os = "linux")]
pub mod pc_login;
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
pub mod words;
#[cfg(target_os = "linux")]
pub mod a11y;
#[cfg(target_os = "linux")]
pub mod tray;
#[cfg(target_os = "linux")]
pub mod v4l2;
#[cfg(target_os = "linux")]
pub mod wayland;
#[cfg(target_os = "linux")]
pub mod x11;
