//! The name and icon an app match is shown with: what its executable calls
//! itself, looked up once per path off the frame thread, with the file name
//! standing in until it answers.
//!
//! How an executable is read is the platform's: the Windows app hands in
//! [`Probing`] over its version resources and Store registry, and an app with
//! none uses [`NoProbe`], which names every app after its file.

use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui;

/// How a platform reads an executable's name and icon.
pub trait Probing {
    /// Starts reading `path`, off the frame thread.
    fn start(path: &str) -> mpsc::Receiver<Probe>;
    /// The icon of the file `found` for `path`, on the frame thread.
    fn icon(ctx: &egui::Context, key: &str, found: &str) -> Option<egui::TextureHandle>;
}

/// No reader: every app is named after its file, with no icon.
#[derive(Default)]
pub struct NoProbe;

impl Probing for NoProbe {
    fn start(_: &str) -> mpsc::Receiver<Probe> {
        let (tx, rx) = mpsc::sync_channel(1);
        let _ = tx.send(Probe { description: None, product: None, store_name: None, file: None, directory: false });
        rx
    }

    fn icon(_: &egui::Context, _: &str, _: &str) -> Option<egui::TextureHandle> {
        None
    }
}

/// The cache with no reader.
pub type AppIdentityCache = Cache<NoProbe>;

/// What the screens ask of a cache, whichever reader it has.
pub trait AppNames {
    fn label<'a>(&'a mut self, ctx: &egui::Context, path: &str, process: &'a str) -> AppLabel<'a>;
    fn known_label<'a>(&'a mut self, ctx: &egui::Context, path: &str, process: &'a str) -> AppLabel<'a>;
}

impl<P: Probing> AppNames for Cache<P> {
    fn label<'a>(&'a mut self, ctx: &egui::Context, path: &str, process: &'a str) -> AppLabel<'a> {
        Cache::label(self, ctx, path, process)
    }

    fn known_label<'a>(&'a mut self, ctx: &egui::Context, path: &str, process: &'a str) -> AppLabel<'a> {
        Cache::known_label(self, ctx, path, process)
    }
}

/// How often a screen with a pending label asks again.
pub const POLL_INTERVAL: Duration = Duration::from_millis(150);

/// The file name at the end of a Windows path, or `None` when there isn't one.
///
/// Both separators, because Windows accepts both -- the same reason
/// [`crate::app_match::AppMatch::launchable_path`] normalises before it splits.
/// A path ending in a separator names a directory and has no file name; so does
/// the empty string.
///
/// **This is also how the edit form derives `AppMatch::process` from a path the
/// user chose**, which is what keeps `launchable_path`'s file-name tie-back
/// satisfiable by construction. Public, and here rather than in the form, so
/// the two cannot answer differently.
pub fn file_name_of(path: &str) -> Option<&str> {
    let name = match path.rfind(['\\', '/']) {
        Some(cut) => &path[cut + 1..],
        None => path,
    };
    (!name.is_empty()).then_some(name)
}

/// What to call the app, given whatever the executable's version resource
/// yielded.
///
/// The order is `FileDescription`, then `ProductName`, then the path's file
/// name, then the matched `process` -- and it is the order Explorer's own
/// "Description" column uses, not an invention. `FileDescription` is the
/// per-binary name (`Google Chrome`), `ProductName` is the suite it belongs to
/// (`Google Chrome` too, usually, but `Microsoft Office` for a dozen different
/// binaries), so the specific one is preferred and the general one is the
/// fallback.
///
/// **A blank or whitespace-only resource string counts as absent.** Some
/// installers ship `FileDescription` as a single space; taking it would render
/// an app with no name at all and no way to tell why.
///
/// The last two steps cannot both fail: `process` is non-empty for every match
/// this app has ever written, and if it somehow were, the caller gets an empty
/// string and shows an empty name -- which is still not a panic and still not
/// a lie.
pub fn display_name(
    description: Option<&str>,
    product: Option<&str>,
    path: &str,
    process: &str,
) -> String {
    let usable = |s: Option<&str>| {
        s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
    };
    usable(description)
        .or_else(|| usable(product))
        .or_else(|| file_name_of(path).map(str::to_string))
        .unwrap_or_else(|| process.to_string())
}

/// What one worker thread found out about one path.
pub struct Probe {
    /// `FileDescription` from the executable's version resource.
    pub description: Option<String>,
    /// `ProductName` from the same place.
    pub product: Option<String>,
    /// The `DisplayName` of the Microsoft Store package the path belongs to,
    /// when the path is a Store path and the package is registered for this
    /// user. `None` for everything else, which is almost every path.
    pub store_name: Option<String>,
    /// The path a reachable **file** was proved at, or `None`.
    ///
    /// **This is the gate on the icon lookup, and that is its whole purpose.**
    /// The worker has just paid whatever the volume costs to answer; if it
    /// answered, the UI thread may make one shell call for the icon without
    /// risking the stall this module exists to avoid. If it did not -- the
    /// path is gone, the share is down, the `subst` target is unmounted -- the
    /// UI thread makes no call at all and the row simply has no icon.
    ///
    /// A **directory** is excluded as deliberately as an unreachable path is:
    /// `SHGetFileInfoW` answers for one perfectly well, with the shell's folder
    /// icon, and a folder icon beside the app's name is a picture of something
    /// that is not the app.
    ///
    /// **It is a path and not a `bool` because it is not always the path that
    /// was asked for.** A Microsoft Store path expires (see
    /// [`relocate_store_path`]), and when it does the worker proves the *same
    /// executable under the package's current directory* instead -- so the one
    /// shell call the UI thread is allowed to make has to be told where to
    /// point.
    pub file: Option<String>,
    /// Whether the path named a directory. See [`AppIdentityCache::label`]:
    /// a directory's own last component is not the app's name either, so a
    /// path that resolves to one is labelled by `process` instead.
    pub directory: bool,
}

enum Entry {
    /// A worker is out. `placeholder` is what the form paints meanwhile -- the
    /// path's own file name, which is what the app was called before this
    /// module existed. It is stored rather than re-derived on each frame
    /// because the label is handed out as a borrow of the cache, and a borrow
    /// of the caller's `path` argument would not outlive the call.
    Pending {
        rx: mpsc::Receiver<Probe>,
        placeholder: String,
    },
    Ready {
        name: String,
        /// `None` means "there is no icon for this file", which includes "the
        /// file could not be reached". Never retried.
        icon: Option<egui::TextureHandle>,
    },
}

/// What the form gets back for one path: a name it can always paint, and an
/// icon it can paint if there is one.
pub struct AppLabel<'a> {
    pub name: &'a str,
    pub icon: Option<&'a egui::TextureHandle>,
    /// Whether the worker is still out, so the caller can keep the frames
    /// coming until it answers (egui repaints on input, and a channel is not
    /// input).
    pub pending: bool,
}

/// One resolved name and icon per executable path, for as long as the window
/// that owns this cache is open.
///
/// Held by the caller (the vault window's frame closure) rather than by the
/// draft, for the reason `EditDraft`'s own fields are all plain data: the
/// draft is `Clone`, and a channel and a GPU texture are neither cloneable nor
/// the form's state -- they are a cache of facts about the machine, which
/// survives switching between items and is thrown away with the window.
pub struct Cache<P> {
    entries: HashMap<String, Entry>,
    /// The path that has been asked for but not yet probed, and since when.
    ///
    /// **The whole of the debounce, and the reason it is one slot and not a
    /// second map.** The form asks about exactly one path per frame, and a
    /// path being typed is a path that changes between frames; a slot that
    /// holds the latest one and its arrival time is enough to answer "has this
    /// stopped moving?" and costs one `String` for the window's lifetime. A
    /// map would remember every prefix, which is the leak this exists to
    /// prevent.
    settling: Option<Settling>,
    probing: PhantomData<P>,
}

impl<P> Default for Cache<P> {
    fn default() -> Self {
        Self { entries: HashMap::new(), settling: None, probing: PhantomData }
    }
}

struct Settling {
    path: String,
    since: Instant,
    /// The path's file name, stored for the same reason `Entry::Pending` stores
    /// one: the label is handed out as a borrow of the cache.
    placeholder: String,
}

impl<P: Probing> Cache<P> {
    /// The name and icon for `path`, starting the lookup if this is the first
    /// time it has been asked for.
    ///
    /// `process` is the match's own executable name, used as the last-resort
    /// label. An empty `path` is answered from `process` alone with no lookup
    /// and no thread -- which is the Microsoft Store case, where there is no
    /// image path to read anything out of.
    ///
    /// # A path is not probed the instant it is first seen
    ///
    /// The edit form's Program file box rewrites `path` on **every keystroke**,
    /// and this function used to start a lookup for every path it had not seen
    /// before. Typing a 53-character path therefore spawned 53 threads, made 53
    /// `fs::metadata` calls, and left 53 map entries that nothing ever removed
    /// -- measured, not supposed, by
    /// `typing_a_path_one_character_at_a_time_starts_no_probe`. Worse, a prefix
    /// that happens to name a directory (`C:\Windows`) is stat-able, so it also
    /// took the UI thread's `SHGetFileInfoW` call and a GPU texture: unbounded
    /// churn on the one shell call this module exists to ration.
    ///
    /// So a path must hold still for [`Self::SETTLE`] before it is probed.
    /// **Debounce rather than a "does this look like a file name?" test**,
    /// because every prefix of `chrome.exe` from `chrome.e` on looks exactly
    /// like one -- guessing at the shape of the string cannot tell a finished
    /// path from an unfinished one, and only time can. A path chosen through
    /// Browse... or the running-app picker is not delayed in any way the user
    /// can perceive: it arrives once and then holds still, and the answer is
    /// already only ever painted on the next [`Self::POLL_INTERVAL`] repaint,
    /// which is the same 150ms.
    ///
    /// Nothing is evicted. It does not need to be any more: the map now grows
    /// once per path the user actually settles on, not once per keystroke, and
    /// dropping a `Ready` entry would only make the next frame that asks for it
    /// spawn the probe again -- per-frame I/O, which is the thing this module
    /// was written to prevent.
    pub fn label<'a>(
        &'a mut self,
        ctx: &egui::Context,
        path: &str,
        process: &'a str,
    ) -> AppLabel<'a> {
        self.label_impl(ctx, path, process, true)
    }

    /// [`Self::label`] for a path the caller already knows names a real
    /// program on this machine -- **with the typing debounce switched off.**
    ///
    /// # Why the debounce cannot simply be left on
    ///
    /// [`Self::settling`] is ONE slot. It exists for the path BOX on the edit
    /// form: the user types `C:\Prog`, `C:\Progr`, ... and each keystroke is a
    /// different key, so without a debounce every keystroke would spawn a
    /// probe thread for a path that does not exist yet. One slot is the right
    /// shape for one box.
    ///
    /// It is the wrong shape for a LIST. Design 8b's window picker asks about
    /// every open window in the same frame; each call finds the slot holding
    /// the previous row's path, replaces it, and resets `since` -- so on the
    /// next frame row 1 finds row N's path in the slot and replaces it again.
    /// Nothing ever reaches [`Self::SETTLE`], no entry is ever inserted, and
    /// the picker draws monograms for ever. That is not a hypothetical: it is
    /// what `label` does, unchanged, the first time it is called in a loop.
    ///
    /// # Why skipping it is safe here
    ///
    /// The debounce guards against probing a path the user is half way
    /// through typing. These paths are not typed: they are
    /// `window_list::list_windows`'s own `exe_path`, read off a process that
    /// is running right now, and the list is re-enumerated only when the card
    /// opens or Refresh is clicked (see `AppMatchDraft::windows`). So the
    /// worst case is one probe thread per open window, once, and every one of
    /// them opens a file that is provably there.
    ///
    /// **It is the same cache, the same worker, the same
    /// [`display_name`] ordering and the same [`load_icon`].** The edit form
    /// draws the bound app's icon through `label` and the picker's rows
    /// through this on the very same [`AppIdentityCache`], so an app named
    /// and drawn in one place is named and drawn identically in the other,
    /// and a path probed for the picker is already answered when the binding
    /// is made from it.
    pub fn known_label<'a>(
        &'a mut self,
        ctx: &egui::Context,
        path: &str,
        process: &'a str,
    ) -> AppLabel<'a> {
        self.label_impl(ctx, path, process, false)
    }

    /// The body of [`Self::label`] and [`Self::known_label`].
    ///
    /// `debounce` is the ONLY difference between them, and it is one branch
    /// rather than two copies of the probe-once rule: the read-out of a
    /// pending entry, the promotion to `Ready` on the UI thread, the icon
    /// load that is attempted exactly once and the placeholder ordering are
    /// all properties of the cache rather than of who asked.
    fn label_impl<'a>(
        &'a mut self,
        ctx: &egui::Context,
        path: &str,
        process: &'a str,
        debounce: bool,
    ) -> AppLabel<'a> {
        if path.is_empty() {
            return AppLabel { name: process, icon: None, pending: false };
        }

        // Two statements rather than an `entry().or_insert_with()`: the closure
        // would have to capture `ctx` while the map is already mutably
        // borrowed, and spelling the insert out keeps the "spawn exactly once"
        // rule visible.
        if !self.entries.contains_key(path) {
            // A path with no file name (`C:\Program Files\`) names a directory
            // by construction. There is no executable there to read a name out
            // of, `set_path` already refuses to derive `process` from it, and
            // it is what half a typed path looks like -- so no thread, no
            // entry, and no settle either.
            if let Some(name) = file_name_of(path) {
                // The un-debounced caller probes on the spot and never looks
                // at `settling` -- neither to read it nor to overwrite it, so
                // a list drawn in the same frame as a half-typed path box
                // does not knock that box's debounce over. See
                // [`Self::known_label`].
                if !debounce {
                    self.entries.insert(
                        path.to_string(),
                        Entry::Pending { rx: P::start(path), placeholder: name.to_string() },
                    );
                } else if self.settling.as_ref().map(|s| s.path.as_str()) != Some(path) {
                    self.settling = Some(Settling {
                        path: path.to_string(),
                        since: Instant::now(),
                        placeholder: name.to_string(),
                    });
                }
                let settled = debounce
                    && self
                        .settling
                        .as_ref()
                        .is_some_and(|s| s.since.elapsed() >= Self::SETTLE);
                if settled {
                    let placeholder = match self.settling.take() {
                        Some(s) => s.placeholder,
                        None => name.to_string(),
                    };
                    self.entries.insert(
                        path.to_string(),
                        Entry::Pending { rx: P::start(path), placeholder },
                    );
                }
            }
        }

        // A pending entry that has answered becomes ready HERE, on the UI
        // thread, which is also the only place the icon may be fetched.
        if let Some(Entry::Pending { rx, .. }) = self.entries.get(path) {
            if let Ok(probe) = rx.try_recv() {
                let name = if probe.directory {
                    // The path names a FOLDER. Its last component is the
                    // folder's name, and painting "WINDOWS" where the app's
                    // name goes says something false about the binding; the
                    // executable this match is keyed on is the honest answer,
                    // and it is the one the user can check against the path in
                    // the box directly below.
                    process.to_string()
                } else {
                    // The package's own `DisplayName` sits in the
                    // `ProductName` slot: it is the same kind of fact (the
                    // product this binary belongs to, per its publisher) and
                    // it is only ever reached when the binary's own resource
                    // said nothing. A Store app whose exe carries a
                    // `FileDescription` is still named by that.
                    let product = probe
                        .product
                        .as_deref()
                        .or(probe.store_name.as_deref());
                    display_name(probe.description.as_deref(), product, path, process)
                };
                // Gated on the path having named a reachable FILE, and only
                // ever attempted once: a `None` here is remembered as "no
                // icon", never retried per frame.
                let icon =
                    probe.file.as_deref().and_then(|found| P::icon(ctx, path, found));
                self.entries.insert(path.to_string(), Entry::Ready { name, icon });
            }
        }

        match self.entries.get(path) {
            Some(Entry::Ready { name, icon }) => {
                AppLabel { name, icon: icon.as_ref(), pending: false }
            }
            // Still out. The file name is the honest placeholder: it is what
            // the app was called before this feature existed, and it does not
            // flicker through a spinner for the millisecond a local file takes.
            Some(Entry::Pending { placeholder, .. }) => {
                AppLabel { name: placeholder, icon: None, pending: true }
            }
            // Not probed yet: either still settling -- in which case the
            // placeholder is the same file name a `Pending` would show, so the
            // debounce is invisible -- or a path with no file name to probe.
            None => match &self.settling {
                Some(s) if s.path == path => {
                    AppLabel { name: &s.placeholder, icon: None, pending: true }
                }
                _ => AppLabel { name: process, icon: None, pending: false },
            },
        }
    }

    /// How long a caller should wait before drawing again while a lookup is
    /// out. A named constant rather than a number at the call site so the
    /// polling cadence is stated once; the picker's readiness probe uses the
    /// same 150ms.
    pub const POLL_INTERVAL: Duration = Duration::from_millis(150);

    /// How long a path must hold still before it is probed. See
    /// [`Self::label`]. One [`Self::POLL_INTERVAL`], deliberately: the answer
    /// cannot reach the screen faster than that repaint anyway, so a settle of
    /// the same length costs a Browse... choice nothing anyone can see, while
    /// being far longer than the gap between two keystrokes.
    pub const SETTLE: Duration = Self::POLL_INTERVAL;

    /// Pretend a probe already ran for `path` and answered `name` (and
    /// `icon`). **Test-only, and the only way a UI test can exercise a
    /// resolved name at all**: every real answer comes off a `VS_VERSIONINFO`
    /// resource on a file that exists on the machine running the test, so a
    /// test that wanted "this app is called Ledgerline Accounting Suite" would
    /// otherwise have to ship a signed binary.
    ///
    /// It writes the same `Entry::Ready` a real probe produces, through the
    /// same map [`Self::label`] reads, so a caller that stopped asking this
    /// cache -- or asked it about the wrong string -- still fails: the seeded
    /// name simply never reaches the screen.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_ready(&mut self, path: &str, name: &str, icon: Option<egui::TextureHandle>) {
        self.entries
            .insert(path.to_string(), Entry::Ready { name: name.to_string(), icon });
    }

    /// How many paths have been probed. Test-only: the leak this module's
    /// debounce exists to prevent is a *count*, and counting is the only way to
    /// see it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn probed(&self) -> usize {
        self.entries.len()
    }
}

