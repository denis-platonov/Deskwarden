//! `deskwarden` — a Windows background app that watches the foreground
//! window, matches it against Bitwarden vault items (via `bw serve`), and fills
//! credentials into the matched app.
//!
//! This is the single, authoritative module list for the crate. The `main.rs`
//! binary target declares **no** modules of its own -- it only `use`s items
//! from this library. Declaring modules in both targets would compile every
//! shared module twice into two unrelated type universes, run every `#[test]`
//! twice, and leave bin-only modules unreachable from examples and
//! integration tests.

pub use deskwarden_core::accounts;
pub mod api_key_ui;
pub mod app;
pub mod app_candidates;
pub mod app_identity;
pub use deskwarden_core::app_match;
pub use deskwarden_core::at_rest;
/// The named Windows mutex the installer looks for before replacing this
/// app's files. Held for the life of the process; see its own docs for why
/// setup asks the user to close Deskwarden rather than force-closing it.
pub mod app_mutex;
/// `DESKWARDEN_PROFILE`: a test copy that runs beside the owner's without
/// touching it -- its own kernel object names, its own folders, its own
/// `bw serve` port, and nothing written outside them. Unset, it changes
/// nothing at all.
pub mod app_profile;
pub mod app_window;
/// Locking the vault when Windows says the user walked away -- Win+L, a
/// session switch, or a suspend. It creates NO window: the notifications are
/// registered on the helper window the tray already owns, and are classified
/// in the message pump `main` already runs.
/// Healing a logon entry written before the `--autostart` flag existed. An
/// install that predates it draws a window at every sign-in and holds the
/// graphics driver for the session; no update can fix it, because updates
/// deliberately never rewrite that value.
pub mod autostart_repair;
pub mod away_lock;
pub use deskwarden_core::backend_policy;
/// The one brace matcher every below-the-cut source walk uses.
/// Test-only at the declaration, so nothing in it can ship.
#[cfg(test)]
pub mod below_cut;
/// Brand logo files on disk: where a card network's mark is looked for, what
/// is refused, and how one is normalised. It draws nothing -- [`card_mark`]
/// does that, and falls back to the wordmark whenever this module has no
/// answer for a brand.
pub use deskwarden_ui::brand_mark;
/// The antialiased 18 px silhouette, hairline and soft shadow of every bare-Win32
/// fill-time card: a click-through layered window slaved to the card, painted
/// once per size. **It does create a window**, and says so; see its docs and
/// `foreground`'s classification.
pub mod card_shell;
pub use deskwarden_ui::breach;
/// The whole-vault breach scan the Preferences page drives: one lookup per
/// distinct password, bounded concurrency, failures counted out loud, and
/// nothing that starts on its own.
pub use deskwarden_ui::breach_scan;
/// The page a browser window is showing, read from its address bar through UI
/// Automation when the account picker is asked for -- and never logged.
pub mod browser_url;
/// `#[cfg(test)]` for [`below_cut`]'s reason: it reads this crate's own
/// source text to guard it, and nothing in it can ship.
#[cfg(test)]
pub mod debug_leak_guard;
/// The types a direct sign-in is described with; `login_ui` runs it.
pub use deskwarden_core::direct_login;
pub use deskwarden_core::download;
pub mod bw_acquire;
pub mod bw_path;
pub mod bw_serve;
pub use deskwarden_core::card_brand;
pub use deskwarden_core::chord;
pub use deskwarden_core::fill_shortcut;
pub use deskwarden_ui::card_mark;
/// What changed in the vault the daemon holds, as a sequence-numbered feed a
/// client long-polls. No transport, no window: `vault_api` serves it.
pub use deskwarden_core::change_feed;
pub mod clipboard;
/// A client's line to the vault the daemon owns: where it is, the grant that
/// admits this client (read off stdin, never argv or the environment), and
/// the backend, sync and change-feed poll built on them.
pub use deskwarden_core::daemon_link;
/// What the encrypted vault cache asks of Windows.
pub mod disk_cache_env;
pub mod dispatch;
pub use deskwarden_core::favicon;
pub mod file_picker;
pub use deskwarden_core::fill_recall;
pub use deskwarden_core::fill_stats;
pub mod foreground;
pub mod gdi_palette;
pub mod generate_prompt;
pub use deskwarden_core::generator_mode;
pub mod hello;
pub mod windows_key;
pub mod hotkey;
pub use deskwarden_core::http_agent;
/// Translation: `locales/<tag>.txt` catalogs embedded in the binary, the
/// `t`/`tf`/`tn` calls every screen asks for a string with, and the active
/// language. See the module docs for the file format.
pub mod i18n;
pub use deskwarden_core::tk;
pub mod icon;
pub mod injector;
/// A pasted organisation invite link -- Bitwarden's, Vaultwarden's or
/// NodeWarden's -- read into the ids and token Bitwarden's accept route takes.
pub use deskwarden_core::invite_link;
/// The icon the owner CHOSE for one vault item, stored on the item itself so
/// it syncs. Read before anything in [`favicon`] routes a request: when it
/// answers, no origin is fetched, no proxy is asked and no third party sees
/// the item's host.
pub use deskwarden_ui::item_icon;
/// What the account picker is told about an item: names, never values.
pub use deskwarden_core::item_facts;
pub mod job_object;
pub use deskwarden_core::key_sequence;
pub use deskwarden_ui::kind_mark;
/// The v2 design's widget kit: tokens, motion, icons, controls, cards, tips
/// and toasts. Screens move onto it slice by slice; `theme` stays the v1 look.
pub use deskwarden_ui::kit;
pub mod loading_ui;
/// Civil dates, and the one place a stored UTC instant becomes the wall clock
/// the user is reading. Store UTC, display local, never print "UTC".
pub mod local_time;
/// Why the vault is locked, for the lock screen's line under its title.
pub use deskwarden_core::lock_reason;
pub use deskwarden_core::logging;
pub use deskwarden_core::look;
pub use deskwarden_core::multi_account;
/// Design 3b: the locked-vault card, in bare Win32.
pub mod login_ui;
pub mod match_engine;
/// The autofill notice: a refused or abandoned fill, on Deskwarden's own card
/// in bare Win32 rather than a system message box.
pub mod notice_card;
/// Parses and renders `otpauth://totp` URIs. Pure, and no I/O at all.
pub use deskwarden_core::otpauth;
pub use deskwarden_core::security_key;
#[cfg(test)]
mod core_seam_tests;
#[cfg(test)]
mod gdi_text_fit_tests;
#[cfg(test)]
mod otpauth_wipe_tests;
/// This crate's own password generator -- the one vault operation no server
/// has an endpoint for. Beside the backends rather than inside one, because
/// every backend that is not `bw serve` needs it. Passphrases are refused by
/// name until a wordlist is a decision the owner has taken.
pub use deskwarden_core::password_gen;
pub mod panel_draw;
pub use deskwarden_core::password_strength;
pub mod picker_prompt;
pub mod picker_ui;
pub mod prefs_ui;
/// Design 2a: the matched-item autofill prompt, in bare Win32.
pub mod prompt_card;
pub mod qr;
pub use deskwarden_core::record;
/// `receive_history.json`: which Sends other people shared with this user and
/// this app imported. A timestamp, a name and the vault item id it became --
/// **never the access URL**, which carries the Send's own decryption key.
pub use deskwarden_core::receive_history;
pub use deskwarden_core::sent_history;
/// `sharing_state.json`: what personal sharing keeps on this PC per account
/// -- the sharing org's id, the public-key pins that auto-confirm trusts on
/// first use, where a shared record was before it left the personal vault,
/// and the second half of a move that failed. Emails, ids and hashes; no
/// secret.
pub use deskwarden_core::sharing_state;
/// The 6b dimmed full-screen surface a QR code is dragged out of. **At the
/// crate root and not under `vault_window`**, which carries a guard requiring
/// every UI module there to have a production caller; this one has none until
/// the picker is wired to it, exactly as `screen_capture` below has none yet.
pub mod region_overlay;
pub mod reprompt;
/// The direct-REST vault backend, without the `bw` CLI. Only its client-side
/// cryptography exists so far and nothing in the running app reaches it: no
/// HTTP, no API client, no login flow, no wiring. It changes what this
/// process holds -- see `rest::crypto`'s module docs, which is where that is
/// written down and where `PRIVACY.md` is flagged for revisiting.
pub use deskwarden_core::rest;
/// `scan_history.json`: what the last twenty breach scans counted. Counts and
/// timestamps only -- never a password, an item, or anything derived from one.
pub mod save_login_card;
pub use deskwarden_core::scan_history;
pub mod scratch_window;
/// Copies one rectangle of the screen into a self-wiping buffer of pixels.
/// The only OS-touching part of "scan a region of my screen"; everything
/// downstream of it is a pure function.
pub mod screen_capture;
/// Hides the vault window from screen sharing (Settings > Security).
pub mod screen_share;
/// The second-factor prompt: the stage between the sign-in card and the
/// spinner. Its state, its copy and its pure decisions -- and never a
/// `Challenge`, which stays on the sign-in worker thread.
pub mod second_factor_ui;
pub mod send;
pub use deskwarden_core::send_model;
/// Who may call what, for the local vault service: one pure function over a
/// method, a path and a credential. Binds nothing, and speaks `bw serve`'s
/// API rather than a new one.
pub use deskwarden_core::service_api;
/// The socket the local vault service owns, and the few decisions that come
/// with owning one: loopback always, which lifetime it is running under, and
/// what status each decided answer carries.
pub use deskwarden_core::service_host;
/// What the local vault service answers with, and what a key is allowed to
/// see of it. `bw serve`'s envelope, and a list filtered to the asking key
/// rather than refused outright.
pub use deskwarden_core::service_body;
/// Named API keys for the local vault service: what one may do, and until
/// when. Default deny throughout, including for a subject this build has
/// never heard of -- see the module doc for why that direction is not a
/// matter of taste.
pub use deskwarden_core::service_keys;
/// The bearer token the local vault service requires. Read its module doc
/// for what it stops and -- more importantly -- what it does not: a program
/// already running as the owner is not kept out by it.
pub use deskwarden_core::service_token;
pub mod session_store;
pub use deskwarden_core::settings;
pub mod signature;
pub mod single_instance;
/// Antialiased shapes for the bare-Win32 cards, drawn by tiny-skia (already
/// linked through `resvg`): rounded rects, rings, discs, strokes and the
/// design's icon paths. Text stays on GDI.
pub mod skia_paint;
/// The one place in this repository a test HTTP server is stood up -- the
/// hand-rolled listener that replaced `mockito`, whose 1.7.2 server resets
/// accepted connections (`os error 10054`). Test-only at the declaration,
/// exactly like [`below_cut`], so nothing in it can ship.
///
/// The `test-support` half of the gate is what `main.rs` reaches it through.
/// `main.rs` is a different crate and links this library built WITHOUT
/// `cfg(test)`, so a bare `#[cfg(test)]` here left it with no mock server at
/// all and it stayed on `mockito` -- and flaked. `Cargo.toml`'s
/// `[dev-dependencies]` turns the feature on for test targets only; a
/// `cargo build` resolves no dev-dependencies, so a shipped binary still has
/// no `test_http` in it.
#[cfg(any(test, feature = "test-support"))]
pub use deskwarden_core::test_http;
/// The one scratch directory every test in this crate writes into, and the
/// `Drop` guard that removes it -- including when the test panics, which is
/// the case every hand-rolled tidy-up at the end of a test body missed.
/// Test-only at the declaration, and gated like [`test_http`] above for
/// exactly its reason: `main.rs` is a separate crate linking this library
/// built WITHOUT `cfg(test)`, and it has scratch directories of its own.
#[cfg(any(test, feature = "test-support"))]
pub use deskwarden_core::test_scratch;
pub use deskwarden_core::totp;
/// Seeding a [`vault_cache::VaultCache`] for a test with no backend at all --
/// no mock server, no port, no round-trip. Test-only at the declaration,
/// exactly like [`below_cut`], so nothing in it can ship; gated like
/// [`test_http`] above, and for the same reason.
#[cfg(any(test, feature = "test-support"))]
pub use deskwarden_core::test_vault;
pub mod system_theme;
pub use deskwarden_ui::theme;
pub mod tray;
pub mod tray_popup;
pub mod update_panel;
pub mod updater;
/// The daemon's bare-Win32 unlock prompt: the app asking for the master
/// password without launching the app. Opens a window and never a GL context,
/// which is the whole point -- see the module doc.
pub mod unlock_prompt;
/// The daemon/UI process boundary: what goes out on a `--ui` command line
/// (a mode and a surface, never a secret) and what comes back (a small
/// non-secret result file, plus the exit code that carries `locked` even if
/// the file is lost).
pub mod ui_process;
/// Bitwarden's URI match rules -- base domain, host, starts with, exact,
/// regular expression, never -- as one pure function over a saved website and
/// the page in a browser's address bar. It only ever orders the account picker.
pub use deskwarden_core::uri_match;
/// One account's master key and refresh token, DPAPI-wrapped, at a path its
/// caller chooses -- `session_store`'s idiom applied to a stronger secret.
/// See its own docs for what a caller owes the user when a stored record
/// stops working.
pub use deskwarden_core::user_key_store;
/// The seam between the app and whatever is holding the vault: the twenty-one
/// vault operations as a trait, implemented by `bw serve`'s client and by
/// the direct-REST backend. Nothing about what any call does over the wire
/// lives here.
pub use deskwarden_core::vault_backend;
/// The vault the daemon owns, as questions any client may ask: `bw serve`'s
/// routes answered out of the daemon's cache, plus the change feed. A request
/// in, a status and a body out -- no socket, no notion of which client.
pub use deskwarden_core::vault_api;
pub use deskwarden_core::vault_bridge;
/// The daemon's door to the vault it owns: `vault_api` on a loopback port, and
/// the worker that applies the notifications hub to the daemon's vault before
/// publishing it to the feed.
pub use deskwarden_core::vault_host;
pub mod ui_show;
pub use deskwarden_core::vault_cache;
pub use deskwarden_core::vault_disk_cache;
pub mod vault_export;
/// Who is currently using the vault, as a fact the kernel keeps rather than
/// a count this app maintains -- so an app that crashes stops counting
/// without having to say so.
pub mod vault_service;
pub mod vault_window;
/// Design 6a's fourth route: a camera, a live preview, and the same decoder
/// the region overlay uses. **At the crate root beside `screen_capture` and
/// `region_overlay`**, for their reason -- it is the OS-touching half of a
/// route whose surface lives under `vault_window`, and it opens no window of
/// its own. The device is opened on a thread of this module's making and
/// never on the UI thread; see its own docs for how it is released.
pub mod webcam;
pub mod win32_draw;
/// The `eframe::App` `eframe::run_ui_native` keeps private, and the state
/// machine that lets a window created hidden appear only once it has painted.
/// **It opens no window of its own** -- no title, no geometry, no frame
/// closure. Every window still opens at its own `run_ui_native(TITLE, ..)` and
/// raises itself there, which is what `foreground`'s census counts; see that
/// module's `OPENS_NO_WINDOW` entry for the argument.
pub mod window_host;
pub mod window_list;
pub use deskwarden_core::window_event;
pub mod window_watch;
