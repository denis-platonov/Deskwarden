//! The instrument behind every "does this secret reach the allocator in the
//! clear" test in this repository.
//!
//! It is a [`GlobalAlloc`] that reads each block it is asked to free and
//! records whether the probe string was in it, and that wipes every freed block
//! on the way out. **Declaring it as the global allocator is the test binary's
//! own act** -- one `#[global_allocator]` in the app's `login_ui` tests and one
//! in this crate's -- so a binary that only links this module is not changed by
//! it. The module itself is test-only at its declaration, like `test_http`.
//!
//! It lives here, and not with the first test that used it, so the tests of
//! the modules that moved into this crate can keep asking it the same
//! question. The instrument's own tests, and the walks that keep the probe out
//! of every source file, are still in `login_ui`, next to the sign-in tests
//! that were its first customers.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Long and distinctive: it must not occur by chance in an unrelated
/// freed block, and it must be longer than a machine word so a partial
/// overwrite cannot look like a wipe.
///
/// **Assembled from fragments, and that is the whole of a fix.** While
/// this was one string literal, THE SOURCE TEXT OF THIS FILE CONTAINED
/// THE PROBE -- and around thirty tests in this crate read `src/` back to
/// lint it, so every one of them allocated a copy of the probe and freed
/// it on its own libtest thread, on no schedule at all. The global scan
/// has no way to tell those bytes from an armed test's own, and credited
/// them to whoever was armed: a measured false positive, on a security
/// test, in the suite this repository uses as its mutation oracle.
///
/// Two rounds of downstream filtering were tried against that noise and
/// each left a channel open. `concat!` closes it at the source instead:
/// the macro joins these four pieces at compile time, so `PROBE` is the
/// same `&'static str` constant it always was -- every call site in the
/// crate is unchanged, and there is no runtime cost -- while no source
/// file in this tree contains the assembled bytes. A test that reads this
/// file now reads four short fragments separated by punctuation, which
/// is not the needle any scan here looks for.
///
/// **So do not re-join these into one literal**, here or anywhere: the
/// noise comes back, and it comes back as an intermittent failure of
/// whichever probe test happened to be armed.
pub const PROBE: &str =
    concat!("deskwarden-", "drop-probe-", "master-", "password");

thread_local! {
    /// Whether THIS thread has a watch armed. What [`SEEN`] is gated on.
    pub static WATCHING: Cell<bool> = const { Cell::new(false) };
    /// Whether a probe-bearing block was freed **on this thread** while
    /// this thread's watch was armed. The verdict
    /// [`plaintext_reached_the_allocator`] returns.
    pub static SEEN: Cell<bool> = const { Cell::new(false) };
}

/// How many threads currently have a watch armed. Non-zero is what makes
/// the allocator scan on **every** thread rather than only on armed ones.
///
/// **This is the fix for the axis this instrument was blind on.** The
/// arming was thread-local and so was the check inside `dealloc`, so a
/// probe-bearing block freed on a thread the test did not itself arm -- a
/// worker spawned by the body, and several fill paths spawn workers --
/// went past the allocator with the watch reading clean. An instrument
/// that reports clean while blind is this codebase's signature failure;
/// the scan is now global and the *reporting* is what is split in two.
pub static ANY_WATCH: AtomicUsize = AtomicUsize::new(0);

/// Whether a probe-bearing block was freed on **any** thread while a watch
/// was armed anywhere. Read by
/// [`plaintext_reached_the_allocator_on_any_thread`], and cross-checked
/// against [`SEEN`] by [`plaintext_reached_the_allocator`].
pub static SEEN_ANYWHERE: AtomicBool = AtomicBool::new(false);

/// **Only one watch is armed in this process at a time.**
///
/// [`SEEN_ANYWHERE`] is process-global, so two probes armed concurrently
/// would read each other's leaks. Both entry points take this for the
/// whole of their armed window, which makes the global flag unambiguous.
///
/// **It is held past the armed window, to the end of the test thread.**
/// That is [`PROBE_HOLD`], and it is not an optimisation -- serialising
/// only the armed windows left a hole that was a live flake, reproduced
/// 20 times out of 20 by running
/// `vault_cache::tests::a_custom_field_value_does_not_reach_the_allocator_in_the_clear`
/// beside `a_custom_field_name_is_still_a_plain_string` at
/// `--test-threads=2`. The name test builds a fixture whose field *name*
/// is [`PROBE`] and drops a clone of it **outside** any armed window; with
/// the value test armed on another thread, the global scan attributed that
/// free to the value test, whose own body was clean, and
/// [`plaintext_reached_the_allocator`]'s cross-check panicked. Noise, not
/// blindness -- but noise landing on a security test, and the obvious way
/// to quieten it is to delete the cross-check, which would trade a false
/// positive for the false negative that check exists to prevent.
pub static PROBE_LOCK: Mutex<()> = Mutex::new(());

thread_local! {
    /// [`PROBE_LOCK`], taken at this thread's **first** arm and released
    /// only when the thread ends -- which, under libtest, is when the test
    /// ends. This is what serialises the *tests* rather than only their
    /// armed windows.
    ///
    /// **Why the whole test and not the window.** A probe test's fixture
    /// building, its snapshot clones and its final drops all touch probe
    /// plaintext outside the window it arms. Those frees are invisible to
    /// its own verdict but perfectly visible to whatever *other* probe
    /// test is armed at that instant, because the scan is global. Holding
    /// from the first arm covers all of it, because every probe test in
    /// this crate arms its positive control as its first probe act -- the
    /// house rule that each of them asserts its control first is what
    /// makes this cover the whole body, and a new probe test that
    /// allocates probe plaintext *before* its first arm would sit outside
    /// the hold again.
    ///
    /// Reentrant by inspection: a second arm on a thread that already
    /// holds it re-uses the hold instead of deadlocking on a
    /// non-reentrant `Mutex`.
    pub static PROBE_HOLD: RefCell<Option<ProbeHold>> = const { RefCell::new(None) };
}

/// [`PROBE_LOCK`]'s guard. A newtype rather than a bare `MutexGuard` so
/// that [`PROBE_HOLD`]'s slot has one name to talk about; it carries no
/// behaviour of its own, and releases the lock when the thread ends.
///
/// It used to also maintain a `PROBE_HOLDERS` count, which existed for one
/// reader: a gate on [`Watcher::realloc`]'s scan. That gate is gone (see
/// the note there), and with it a counter whose own doc comment claimed it
/// meant "threads currently inside a probe test" when the hold it counted
/// is released only at thread end.
pub struct ProbeHold(#[allow(dead_code)] MutexGuard<'static, ()>);

/// Whether this thread is holding [`PROBE_LOCK`] through [`PROBE_HOLD`].
/// The observable the serialisation test asserts on; deliberately not a
/// cross-thread `try_lock`, which would race a third probe test.
pub fn this_thread_holds_the_probe_lock() -> bool {
    PROBE_HOLD.with(|held| held.borrow().is_some())
}

pub struct Watcher;

// SAFETY: every method forwards to `System`, which is a correct
// `GlobalAlloc`. The only added work is a read of a thread-local `bool`
// and, when it is set, a read of the block that is about to be freed.
// Neither allocates, so `dealloc` cannot re-enter.
//
// That read is where the honest caveat is. The block is still mapped,
// still owned by this allocator and not yet handed back -- but `layout`
// covers the WHOLE allocation, and a `String`/`Vec` whose capacity exceeds
// its length has never written the tail. So `from_raw_parts` below builds
// a slice over bytes that are, in the abstract machine, uninitialised, and
// reading them is UB by the letter of the rules. It is benign under the
// `System` allocator this forwards to (`HeapAlloc` hands back real,
// readable pages), and scanning the tail is what the probe wants anyway:
// a truncate leaves the plaintext exactly there. It is a deliberate
// trade inside a test-only instrument, not a soundness claim.
unsafe impl GlobalAlloc for Watcher {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe { System.alloc_zeroed(layout) }
    }

    /// **The axis this instrument was deaf on.** A `String` grown past
    /// its capacity does not `dealloc` its old buffer -- it `realloc`s,
    /// and the old block goes back to the allocator through *this*
    /// method. While this forwarded blindly, every `!leaked` assertion in
    /// the crate was silent about growth, which is the one mechanism the
    /// `flush` comment in `injector::sequence` says it was worried about.
    ///
    /// **The scan happens before the call, never after.** Once
    /// `System.realloc` returns, the old block may already be freed and
    /// reading it is a use-after-free that the allocator's own debug
    /// assertions abort on -- so the block is read while it is still
    /// unambiguously ours, and the verdict is held until the return value
    /// says whether it moved.
    ///
    /// **Only a block that moved was released.** An in-place grow hands
    /// nothing back to the allocator and must not be flagged, or every
    /// wipe-then-grow would look like a leak at random depending on what
    /// the heap felt like doing.
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // **UNGATED, AND THAT IS THE POINT.** This scan used to be gated
        // on "some thread is inside a probe test", justified by the claim
        // that no other test ever allocates the probe. That claim was
        // false while `PROBE` was a literal in this file -- the ~30 source
        // linting tests grow a `String` over probe-bearing text by
        // repeated `realloc`, with the gate reading zero -- so the old
        // block went back to the CRT inside `System.realloc`, never
        // reached `dealloc`, and never met the unconditional wipe. It sat
        // in the free list carrying probe bytes exactly as before the wipe
        // existed. `PROBE` is assembled by `concat!` now and that
        // particular producer is gone, but the gate was wrong on its own
        // terms and a gate whose premise has to stay true forever is not
        // a gate worth keeping. Its cost was measured as noise-level.
        let carries = layout.size() >= PROBE.len()
            && {
                let block = unsafe { std::slice::from_raw_parts(ptr, layout.size()) };
                block.windows(PROBE.len()).any(|w| w == PROBE.as_bytes())
            };
        if !carries {
            return unsafe { System.realloc(ptr, layout, new_size) };
        }
        // `System.realloc` may free the old block, and once it has, the
        // probe bytes still in it are in the free list and out of reach --
        // there is no moment at which this method could wipe them. So a
        // block that carries the probe is moved by hand instead: copy, then
        // release the old block through `dealloc`, which both scans it and
        // zeroes it. The copy is not free, which is why it is reached only
        // for a block that really does carry the probe.
        let new_layout =
            unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
        let moved = unsafe { System.alloc(new_layout) };
        if moved.is_null() {
            // Contract: a failed `realloc` leaves the old block untouched
            // and owned by the caller. Wiping it here would be a
            // use-after-... no, worse: a live-buffer corruption.
            return moved;
        }
        unsafe { std::ptr::copy_nonoverlapping(ptr, moved, layout.size().min(new_size)) };
        // The hit is recorded by `dealloc`, and only when a watch is armed.
        //
        // **This is now decided, where it used to be a coin toss.** The old
        // code flagged a probe-bearing `realloc` only when the allocator
        // happened to move the block, so the same growth read as a leak or
        // as clean depending on the heap. Taking the copying path whenever
        // the block carries the probe makes that reading deterministic. A
        // wipe-then-grow is unaffected: a wiped block does not carry the
        // probe, so `carries` is false and the fast path is taken.
        unsafe { self.dealloc(ptr, layout) };
        moved
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if layout.size() >= PROBE.len() && any_watch_is_armed() {
            let block = unsafe { std::slice::from_raw_parts(ptr, layout.size()) };
            if block.windows(PROBE.len()).any(|w| w == PROBE.as_bytes()) {
                record_a_hit();
            }
        }
        // **THE WIPE, AND IT IS UNCONDITIONAL ON PURPOSE.**
        //
        // The scan above is armed-gated; this is not, and it cannot be.
        // The bug it closes is that a block freed while NOTHING was armed
        // kept its probe bytes, went on the free list, and was handed to
        // some unrelated allocation on some unrelated thread which freed it
        // again inside a later armed window. `layout.size()` covers the
        // whole block and the new owner need not have written all of it, so
        // the old bytes met the scan and were credited to a test whose own
        // body was clean. Measured at 3 failures in 70 full-suite runs.
        //
        // Gating this on "a probe test is running" would leave the same hole
        // one step further out: a block freed before a probe test arms, or
        // after its hold is released at thread end, is still a block with
        // probe bytes in the free list. The only gate that closes it is no
        // gate. The cost is a `memset` per free in a test build, which is
        // the one build this allocator exists in.
        //
        // A genuine leak is untouched: the scan runs first, so the bytes are
        // read and reported before they are erased.
        unsafe { std::ptr::write_bytes(ptr, 0, layout.size()) };
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// Whether the scan should run at all. **Not this thread's flag.** The
/// freeing thread is not necessarily the arming one, and while this asked
/// only `WATCHING` the whole instrument was deaf to every other thread.
///
/// Neither allocates, so it cannot re-enter the allocator.
pub fn any_watch_is_armed() -> bool {
    ANY_WATCH.load(Ordering::Relaxed) > 0
}

/// Records a probe-bearing block going back to the allocator, on both
/// channels: the thread-local one the existing assertions read, and the
/// process-global one that is the only channel a leak on another thread
/// can appear on.
pub fn record_a_hit() {
    if WATCHING.with(Cell::get) {
        SEEN.with(|seen| seen.set(true));
    }
    // **THE SECOND CHANNEL, AND IT IS UNFILTERED ON PURPOSE.**
    //
    // Zeroing freed blocks stops a recycled block carrying *stale* probe
    // bytes into a later window. It does nothing about probe bytes that are
    // genuinely alive and owned by a thread with no connection to the armed
    // test -- and this crate used to manufacture those by the dozen.
    //
    // **The measured culprit, caught by instrumenting the hit rather than
    // guessed at.** This file used to declare [`PROBE`] as a string literal,
    // so THE SOURCE TEXT OF THIS FILE CONTAINED THE PROBE. Around thirty
    // tests in this crate read `src/` back and lint it;
    // `job_object::tests::only_the_files_that_must_leave_the_job_can_open_a_bare_command`
    // was the one caught in the act, freeing a 284,896-byte block whose
    // contents were this very module around the `const` declaration. The
    // global scan had no way to tell those bytes from an armed test's own.
    //
    // That was answered TWICE, and only one of the two answers was a fix.
    // [`PROBE`] is assembled by `concat!`, so no file in this tree contains
    // it and a source reader allocates no probe at all -- pinned by
    // `no_source_file_in_this_crate_contains_the_assembled_probe`, over
    // every file this repository tracks rather than over a hand-kept list
    // of names. On top of that, this store used to be
    // filtered to "threads the window can speak for": the arming thread, and
    // threads whose first visit to this allocator postdated the window.
    //
    // **That filter was a blind spot, and it is deleted.**
    // `std::thread::spawn`'s child touches this allocator during its own
    // runtime start-up, so a worker spawned before the window opened is
    // stamped pre-window even when its user code allocates nothing until
    // afterwards. A genuine, un-wiped leak on such a worker answered
    // `false` -- clean, while blind -- with no panic, which is this
    // codebase's signature failure committed by the instrument built to
    // catch it. And the crate's own house rule that fixtures are built
    // before the measured window arms manufactures exactly that shape:
    // `vault_bridge`'s `crate::test_http::server()` and `breach::spawn_check`
    // both put a live worker behind the window that measures them.
    // `rv_a_leak_on_a_thread_that_predates_the_window_is_still_this_windows_leak`
    // is that leak, made deterministic.
    //
    // What is left holding the noise out is the `concat!` root fix, the
    // unconditional wipe below in `dealloc` (stale free-list bytes), the
    // hand-copy path in `realloc` (the one door the wipe is not behind),
    // and [`PROBE_LOCK`] held to thread end (no second probe test runs
    // beside this one at all). None of those is a filter on the verdict:
    // each removes a producer of bytes that were never ours. A filter on
    // the verdict cannot distinguish "not ours" from "ours, elsewhere",
    // which is why this one silently discarded the second.
    SEEN_ANYWHERE.store(true, Ordering::Relaxed);
}

/// Takes [`PROBE_LOCK`] into [`PROBE_HOLD`] for the rest of this thread, if
/// this thread is not already holding it.
///
/// **Called by [`armed`], and separately callable on purpose.** A test that
/// allocates or frees probe plaintext BEFORE its first arm is not covered by
/// the hold, and such frees are not harmlessly invisible: if another probe
/// test is armed on another thread at that instant, the global scan sees
/// those frees and reports them as that window's leak. Measured, at one
/// failure in 45 full-suite runs, landing on the negative control of
/// `a_leak_on_a_worker_thread_is_seen_by_the_cross_thread_watch_and_never_reported_clean`.
///
/// So the house rule -- every probe test arms its positive control first --
/// has an escape hatch for the one test that cannot follow it, rather than
/// an exception.
pub fn hold_the_probe_lock() {
    // `PROBE_LOCK` is poisoned by any probe test that panics deliberately
    // -- `an_unwind_does_not_release_the_master_password_in_the_clear`
    // does exactly that -- and a poisoned lock here would turn one
    // deliberate panic into a cascade of unrelated failures. The data is
    // `()`; there is no invariant to have been broken.
    //
    // Taken into `PROBE_HOLD` rather than a local, so it outlives the
    // caller and covers the rest of the test around it; see `PROBE_HOLD`.
    // The `borrow_mut` is dropped before returning, so a nested arm on this
    // thread re-borrows cleanly and finds the hold already there.
    PROBE_HOLD.with(|held| {
        let mut held = held.borrow_mut();
        if held.is_none() {
            let guard = PROBE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            *held = Some(ProbeHold(guard));
        }
    });
}

/// Arms the watch for `body` and clears both verdicts, holding
/// [`PROBE_LOCK`] for the whole armed window. Returns the guard so the
/// caller disarms after reading whichever verdict it wants.
pub fn armed<R>(body: impl FnOnce() -> R) -> R {
    // Before anything else, and for the rest of this thread: no second
    // probe test may run beside this one, window or not.
    hold_the_probe_lock();
    SEEN.with(|seen| seen.set(false));
    SEEN_ANYWHERE.store(false, Ordering::Relaxed);

    /// Disarming in `Drop`, not after the call: [`ANY_WATCH`] is global,
    /// so a `body` that unwinds past a plain decrement would leave the
    /// scan armed for the rest of the process -- every free on every
    /// thread scanned, and the next probe's verdict decided by whatever
    /// else was running. One of the tests here panics on purpose.
    ///
    /// The field is [`WATCHING`] as this arm found it, **restored** rather
    /// than cleared. A nested arm used to set it to `false` on the inner
    /// disarm, which left the ENCLOSING window unable to record on its own
    /// arming thread: [`SEEN`] is gated on `WATCHING`, so the outer window
    /// went deaf for the rest of its body while still reporting a verdict.
    /// Nothing in this tree nests today; this is what stops the first thing
    /// that does from silently reading clean. Pinned by
    /// `rv_an_arm_nested_inside_another_leaves_the_enclosing_window_hearing`.
    struct Disarm(bool);
    impl Drop for Disarm {
        fn drop(&mut self) {
            ANY_WATCH.fetch_sub(1, Ordering::Relaxed);
            WATCHING.with(|watching| watching.set(self.0));
        }
    }

    let previous = WATCHING.with(Cell::get);
    WATCHING.with(|watching| watching.set(true));
    ANY_WATCH.fetch_add(1, Ordering::Relaxed);
    let _disarm = Disarm(previous);
    body()
}

/// Runs `body` with the watch armed and answers whether the probe string
/// went past the allocator in the clear **on this thread**.
///
/// **This is the thread-local verdict, and callers depend on it being
/// that.** A `!plaintext_reached_the_allocator(..)` assertion is a claim
/// about the calling thread. Every `Drop`, `zeroize` and take this crate
/// asserts on happens there, which is why the reading is the useful one --
/// but a body that spawns a worker and leaks inside it would once have
/// read clean, silently.
///
/// It no longer can. The scan is global (see [`ANY_WATCH`]) and the global
/// channel is unfiltered (see [`record_a_hit`]), so a probe-bearing block
/// freed on ANY thread while this window is open is *observed*; this
/// function panics rather than returning `false` when the global channel
/// saw something this thread did not. A body that means to leak elsewhere
/// must say so by calling
/// [`plaintext_reached_the_allocator_on_any_thread`] instead.
///
/// # What this does and does not cover
///
/// "Any thread" is now literal, and it did not used to be. The global
/// channel was filtered to the arming thread plus threads whose first visit
/// to the allocator postdated the window, on the stated reason that a
/// pre-existing thread "is not doing the work the window is measuring".
/// That reason was wrong: `std::thread::spawn`'s child allocates during
/// runtime start-up, so a worker spawned just before the window was stamped
/// pre-window even when every byte it touched was inside. A genuine leak on
/// one of those answered `false`, silently -- see
/// `rv_a_leak_on_a_thread_that_predates_the_window_is_still_this_windows_leak`,
/// which is that leak made deterministic, and which the filter fails.
///
/// The remaining boundary is time, not thread identity: a free that happens
/// after this window closes is not this window's, so `body` must join
/// whatever it spawns. Bytes that are not ours are kept out at their source
/// rather than by a verdict filter -- [`PROBE`] is assembled by `concat!` so
/// no file in this tree contains it, `dealloc` wipes unconditionally and
/// `realloc` routes probe-bearing blocks through it so no free-list entry
/// carries the probe, and [`PROBE_LOCK`] is held to thread end so no second
/// probe test runs beside this one.
///
/// **What still has to be watched** is the crate's house rule that fixtures
/// are built before the measured window arms: probe plaintext allocated or
/// freed before this thread's FIRST arm is outside [`PROBE_LOCK`]'s hold and
/// can be credited to a probe test armed on another thread. The escape
/// hatch is [`hold_the_probe_lock`], called directly.
pub fn plaintext_reached_the_allocator(body: impl FnOnce()) -> bool {
    // Both verdicts are read INSIDE the armed window: `SEEN_ANYWHERE` is
    // process-global and the next probe to arm clears it, so reading it
    // after `armed` returns would be racing the lock this function just
    // released.
    let (here, anywhere) = armed(|| {
        body();
        (SEEN.with(Cell::get), SEEN_ANYWHERE.load(Ordering::Relaxed))
    });
    assert!(
        here || !anywhere,
        "the probe was freed in the clear on a DIFFERENT thread from the one that armed \
         the watch. This function's verdict is about the calling thread only, so it would \
         have answered `false` -- clean, while blind. If the body is meant to leak on a \
         worker, assert with `plaintext_reached_the_allocator_on_any_thread`."
    );
    here
}

/// Runs `body` with the watch armed and answers whether the probe string
/// went past the allocator in the clear **on any thread of this process**.
///
/// The verdict [`plaintext_reached_the_allocator`] cannot give: it reads
/// the process-global channel, so a worker spawned by `body` is covered.
/// `body` must join whatever it spawns -- a thread still running when the
/// watch disarms is outside the window and is not covered by this or by
/// anything else.
///
/// **"Any thread" is literal**: the arming thread, workers the body
/// spawned, and threads that were already running when the window opened.
/// It used to exclude the last of those, which silently hid a genuine leak
/// on any worker built before the window -- the shape every fixture in this
/// crate leaves behind. See the section on
/// [`plaintext_reached_the_allocator`], and
/// `rv_a_leak_on_a_thread_that_predates_the_window_is_still_this_windows_leak`.
pub fn plaintext_reached_the_allocator_on_any_thread(body: impl FnOnce()) -> bool {
    armed(|| {
        body();
        SEEN_ANYWHERE.load(Ordering::Relaxed)
    })
}

#[cfg(test)]
#[global_allocator]
static WATCHER: Watcher = Watcher;
