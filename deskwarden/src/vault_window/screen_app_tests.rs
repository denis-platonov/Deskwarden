//! Tests of the shared vault screens that need this app: its memory probe,
//! its `bw` runner, its window matching and the window file's own wiring.
//!
//! Test-only as a whole: `vault_window` declares it among its modules, above
//! the line its source guards cut at, so the gate is this file's own.

#![cfg(test)]

#[cfg(test)]
mod detail {
    use crate::vault_window::detail::*;
    use crate::app_match::{AppMatch, TriggerMode};

    fn a_browser_match() -> AppMatch {
        AppMatch {
            process: "chrome.exe".to_string(),
            title: String::new(),
            hosted: false,
            path: r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string(),
            args: r#"--profile-directory="Profile 2""#.to_string(),
            sequence: String::new(),
            trigger: TriggerMode::Prompt,
        }
    }

    const WEB: &str = "https://portal.ledgerline.com/sign-in";

    /// **The oracle for [`quote_arg`], and it is not this crate.**
    ///
    /// Every other assertion about quoting in this file would be this
    /// function's own rules restated -- a control that re-derives its
    /// expectation from the thing under test, which this crate has shipped
    /// twice. So the expectation comes from Windows itself: build a command
    /// line the way [`command_line`] does, hand it to `CommandLineToArgvW`
    /// (the parser `std`, the CRT and every browser's own splitter are
    /// modelled on), and read back what the program would actually receive.
    ///
    /// No process is started. `CommandLineToArgvW` is a pure string function.
    fn argv_of(command_line: &str) -> Vec<String> {
        let wide: Vec<u16> = command_line
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut count = 0i32;
        // Safety: `wide` is a NUL-terminated UTF-16 buffer that outlives the
        // call; `count` is a live `i32`. The returned block is read for
        // `count` pointers and then freed with `LocalFree`, which is what
        // the API documents as its deallocator.
        unsafe {
            let argv = windows::Win32::UI::Shell::CommandLineToArgvW(
                windows::core::PCWSTR(wide.as_ptr()),
                &mut count,
            );
            assert!(!argv.is_null(), "CommandLineToArgvW refused a command line");
            let out = (0..count)
                .map(|i| (*argv.offset(i as isize)).to_string().unwrap())
                .collect();
            let _ = windows::Win32::Foundation::LocalFree(
                windows::Win32::Foundation::HLOCAL(argv as *mut core::ffi::c_void),
            );
            out
        }
    }

    /// [`quote_arg`] round-trips through Windows' own parser, for the shapes
    /// that break naive quoting.
    #[test]
    fn a_quoted_argument_comes_back_out_of_windows_own_parser_unchanged() {
        let awkward = [
            "https://portal.ledgerline.com/sign-in",
            "https://x.test/a b",
            "",
            "   ",
            "a\tb",
            r#"say "hi""#,
            r"C:\dir\",
            r"C:\dir with space\",
            r#"back\"slash"#,
            r"\\\\",
            r#"\\\""#,
            "--profile-directory=Profile 2",
        ];
        for arg in awkward {
            let line = format!("prog.exe {}", quote_arg(arg));
            assert_eq!(
                argv_of(&line),
                vec!["prog.exe".to_string(), arg.to_string()],
                "quote_arg({arg:?}) produced {line:?}, which Windows reads back as \
                 something else"
            );
        }
        // The control: the quoting is doing work. Passing these through RAW
        // does not round-trip, so the assertions above are not satisfied by
        // an identity function.
        for arg in [r#"say "hi""#, "https://x.test/a b"] {
            assert_ne!(
                argv_of(&format!("prog.exe {arg}")),
                vec!["prog.exe".to_string(), arg.to_string()],
                "control: {arg:?} round-trips unquoted, so it proves nothing about quoting"
            );
        }
    }

    /// **The whole point of the feature, as one assertion.**
    ///
    /// `--profile-directory="Profile 2"` is passed through byte for byte, and
    /// Windows' own parser reads the flag Chrome expects back out of the line
    /// that would be run.
    #[test]
    fn the_profile_flag_reaches_the_browser_exactly_as_the_user_typed_it() {
        let m = a_browser_match();
        let plan = app_launch_plan(&m, "").expect("the browser match is launchable");
        assert_eq!(
            plan.raw_tail, r#"--profile-directory="Profile 2""#,
            "the stored arguments were re-quoted, split or trimmed on the way to the \
             command line"
        );
        assert_eq!(
            argv_of(&command_line(&plan)),
            vec![
                r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string(),
                "--profile-directory=Profile 2".to_string(),
            ],
            "the command line Deskwarden would run does not deliver the profile flag"
        );
        // With the website too: the URL is a SECOND argument after the flag,
        // not folded into it.
        let with_web = app_launch_plan(&m, WEB).expect("still launchable");
        assert_eq!(
            argv_of(&command_line(&with_web)),
            vec![
                r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string(),
                "--profile-directory=Profile 2".to_string(),
                WEB.to_string(),
            ],
            "the item's URL did not arrive as its own trailing argument"
        );
    }

    #[test]
    fn the_command_line_quotes_a_program_path_with_a_space_in_it() {
        let plan = LaunchPlan {
            program: r"C:\Program Files\App\App.exe".to_string(),
            raw_tail: String::new(),
            has_raw_args: false,
        };
        assert_eq!(command_line(&plan), r#""C:\Program Files\App\App.exe""#);
        assert_eq!(argv_of(&command_line(&plan)), vec![plan.program.clone()]);
        // No tail means no trailing space.
        assert!(!command_line(&plan).ends_with(' '));
    }

    /// **The predicate is checked against `MatchEngine` itself, not against a
    /// second spelling of its filter.** An engine is built from the one match
    /// and asked every foreground window that could plausibly reach it; the
    /// card is "right" only when it says dead exactly on the matches no such
    /// window can look up.
    ///
    /// The candidate windows are a cross product, not the one event the match
    /// was captured off: a match is dead only if NOTHING can find it, and
    /// probing a single event would call a title-keyed match dead merely
    /// because the process-keyed event misses it.
    #[test]
    fn a_card_calls_a_match_dead_exactly_when_the_engine_can_never_look_it_up() {
        use crate::match_engine::MatchEngine;
        use crate::window_watch::ForegroundEvent;

        let mut any_dead = false;
        let mut any_live = false;
        for process in ["Ledgerline.exe", "ApplicationFrameHost.exe"] {
            for title in ["", "Speedtest"] {
                for hosted in [false, true] {
                    let m = AppMatch {
                        process: process.to_string(),
                        title: title.to_string(),
                        hosted,
                        path: String::new(),
                        args: String::new(),
                        sequence: String::new(),
                        trigger: TriggerMode::Prompt,
                    };
                    let mut engine = MatchEngine::new();
                    engine.rebuild(&[("item-1".to_string(), m.clone())]);

                    // Every window that could conceivably reach this entry:
                    // its own process and its own title, the host frame, and
                    // a stranger's name and title as the control.
                    let mut reachable = false;
                    for exe_name in [process, "ApplicationFrameHost.exe", "Stranger.exe"] {
                        for window_title in [title, "", "Some Other Window"] {
                            let event = ForegroundEvent {
                                hwnd: 1,
                                pid: 2,
                                exe_name: exe_name.to_string(),
                                title: window_title.to_string(),
                            };
                            if engine.lookup(&event).is_some() {
                                reachable = true;
                            }
                        }
                    }

                    assert_eq!(
                        app_match_is_dead(&m),
                        !reachable,
                        "the card and the match engine disagree about {m:?}: the card says \
                         dead={}, the engine says it is reachable={reachable}",
                        app_match_is_dead(&m)
                    );
                    if reachable {
                        any_live = true;
                    } else {
                        any_dead = true;
                    }
                }
            }
        }
        // The control: the loop really exercised both answers, so the
        // assertion above is not satisfied by a constant on either side.
        assert!(any_dead, "no shape in the matrix was dead");
        assert!(any_live, "no shape in the matrix was live");
    }

}

#[cfg(test)]
mod detail_edit {
    use crate::vault_window::detail_edit::*;
    use crate::vault_bridge::VaultItem;

    fn a_login() -> VaultItem {
        serde_json::from_str(
            r#"{"id":"grid-1","type":1,"name":"Ledgerline","fields":[],
                "login":{"username":"a.novak@ledgerline.com",
                         "password":"correct-horse-battery-staple-7"}}"#,
        )
        .expect("the grid fixture is valid item JSON")
    }

    #[test]
    fn a_code_added_while_the_form_is_open_is_not_wiped_by_the_save() {
        const SEED: &str = "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP";
        // The record as it was when Edit was pressed: no second factor.
        let before = a_login();
        assert!(
            !crate::vault_window::totp_add::item_has_code(&before),
            "the fixture already carries a code, so the draft below would not be empty"
        );
        let draft = EditDraft::from_item(&before);
        assert!(draft.totp.is_empty(), "the draft picked up a seed the fixture has not");

        // ...and as the modal left it, a moment later.
        let mut after = before.clone();
        after.login.as_mut().expect("the fixture is a login").totp =
            Some(zeroize::Zeroizing::new(SEED.to_string()));

        // The negative control, which is the defect: the stale draft reads
        // as a clear against the record that now has one.
        let wiped = draft.apply_to(&after);
        assert!(
            wiped.login.as_ref().and_then(|l| l.totp.as_deref()).is_none(),
            "a stale draft no longer clears the seed, so the adoption below is asserting \
             about a value that was never at risk"
        );

        // And the fix: the window hands the seed to the draft on the way
        // back from the write.
        let mut told = EditDraft::from_item(&before);
        told.adopt_totp(SEED);
        let saved = told.apply_to(&after);
        assert_eq!(
            saved.login.as_ref().and_then(|l| l.totp.as_deref()).map(|t| t.as_str()),
            Some(SEED),
            "the Save dropped the one-time code the modal had just written"
        );
        // The row has to be ON the form as well as in the draft: a slot the
        // draft carries a value for but does not show is cleared by the
        // very next Save, for the same reason.
        assert!(told.shows(Slot::Totp), "the adopted seed is not on screen");
    }
}

#[cfg(test)]
mod fetch_thread_tests {
    //! **Where the `bw send list` call runs.** Behavioural, not a source pin.
    //!
    //! The property is "the blocking call is made on a thread that is not the
    //! frame's". It was a pin over `spawn_send_list`'s text, and a pin over a
    //! *function* is satisfied by hoisting the call above the spawn -- which
    //! breaks exactly the property the pin was written for, silently. So
    //! `spawn_send_list_with` takes the fetch as a value, and these tests
    //! hand it one that reports where and when it ran.
    //!
    //! No process is spawned and no network is touched: the fetch under test
    //! is a closure, and the production one is reached only through
    //! `spawn_send_list`, which is not called here.

    use eframe::egui;
    use std::sync::mpsc;
    use std::thread::ThreadId;
    use std::time::Duration;

    /// Generous on purpose. Nothing here is a timing measurement -- the
    /// timeouts exist only so that a regression fails loudly instead of
    /// hanging the suite -- so the bound is set well above any plausible
    /// scheduling delay on a loaded machine.
    const PATIENCE: Duration = Duration::from_secs(60);

    /// **The fetch does not run on the caller's thread.**
    ///
    /// Two independent witnesses, because either alone is weak. The thread id
    /// is the direct statement of the property. The gate is the consequence
    /// that actually matters: `spawn_send_list_with` returns *before* the
    /// fetch has finished, which is what stops a sixty-second `bw` cap from
    /// freezing the window on the frame the user clicks Sends. A hoist of the
    /// call above the spawn fails both.
    #[test]
    fn the_fetch_runs_off_the_callers_thread_and_the_caller_does_not_wait_for_it() {
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel();
        let (where_tx, where_rx) = mpsc::channel::<ThreadId>();
        // Opened by this thread only after the call below has returned.
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let caller = std::thread::current().id();

        crate::vault_window::send_fetch_thread::spawn_send_list_with(ctx.clone(), tx, 7, move || {
            let _ = where_tx.send(std::thread::current().id());
            // If the fetch were run by the caller, this would still be inside
            // the call below and the gate could not have been opened. A
            // timeout rather than a blocking recv, so a regression fails
            // loudly instead of hanging the suite.
            let released = gate_rx.recv_timeout(PATIENCE).is_ok();
            assert!(
                released,
                "the fetch was never released -- it ran before `spawn_send_list_with` returned, \
                 so the eframe thread is waiting on `bw`"
            );
            Ok(Vec::new())
        });
        // Reached only because the call above did not block on the fetch.
        gate_tx.send(()).expect("the fetch thread was never started");

        let ran_on = where_rx.recv_timeout(PATIENCE).expect("the fetch never ran");
        assert_ne!(
            ran_on, caller,
            "the Sends fetch ran on the calling thread -- in production that is the eframe \
             thread, and `bw` may be waited on for sixty seconds"
        );

        let (tag, answer) = rx.recv_timeout(PATIENCE).expect("no answer was ever sent");
        assert_eq!(tag, 7, "the answer did not carry the generation it was started under");
        assert!(answer.is_ok());
    }

    /// **The window is asked to repaint when the answer lands.** Without it
    /// the answer sits in the channel until some unrelated input provokes a
    /// frame, and the screen shows a spinner over a list it already has.
    #[test]
    fn a_landed_answer_asks_the_window_to_repaint() {
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel();
        // Consume the request the context starts life with, so the assertion
        // below is about this fetch and not about a fresh `Context`.
        let _ = ctx.run_ui(egui::RawInput::default(), |_ui| {});
        let _ = ctx.run_ui(egui::RawInput::default(), |_ui| {});
        assert!(
            !ctx.has_requested_repaint(),
            "the fixture context already wanted a repaint, so the assertion below is vacuous"
        );

        crate::vault_window::send_fetch_thread::spawn_send_list_with(ctx.clone(), tx, 0, || Ok(Vec::new()));
        let _ = rx.recv_timeout(PATIENCE).expect("no answer was ever sent");

        // The send happens just before the repaint request, so poll rather
        // than read once.
        let deadline = std::time::Instant::now() + PATIENCE;
        while !ctx.has_requested_repaint() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            ctx.has_requested_repaint(),
            "a landed Sends answer did not ask for a repaint, so it would wait for an unrelated \
             frame before it was drawn"
        );
    }
}

#[cfg(test)]
mod source_pins {
    //! Facts about `vault_window::mod`'s render closure and its helpers that
    //! no test in this crate can reach, because they are statements inside an
    //! `eframe` frame closure that only a real window runs.
    //!
    //! Each needle is `concat!`-split so it cannot match its own declaration,
    //! and each is a single line, so a CRLF checkout cannot make it vacuous.
    //! Each is *required*, so the assertion is its own evidence that it still
    //! matches live code.
    //!
    //! **What is deliberately NOT here any more.** "The fetch is not on the
    //! eframe thread" used to be pinned, by slicing `spawn_send_list` out of
    //! this file and asserting `std::thread::spawn`, `list_sends` and
    //! `CliSendRunner::new` were somewhere inside it. Every one of those
    //! needles is satisfied by hoisting the blocking call *above* the spawn:
    //!
    //! ```ignore
    //! let answer = crate::send::list_sends(&runner);   // on the eframe thread
    //! std::thread::spawn(move || { let _ = tx.send(answer); ... });
    //! ```
    //!
    //! -- which is the exact defect the pin existed to prevent, passing the
    //! pin. The property is **closure**-wide and the slice was
    //! **function**-wide. It is now held behaviourally instead, by
    //! `fetch_thread_tests`, against `spawn_send_list_with`, whose `fetch` is
    //! a value with nothing to hoist out of.
    //!
    //! What is left here is the seam between that tested function and
    //! production: that `spawn_send_list` is *nothing but* the delegation, and
    //! that the fetch it delegates is the real one.

    /// What the compiler builds into the shipped binary from `mod.rs`.
    ///
    /// **This was a first-occurrence cut** -- `&source[..source.find(gate)]`
    /// -- propped up by a separate shape walk
    /// (`nothing_but_gated_test_modules_lives_below_the_pins_cut`) asserting
    /// that `mod.rs` really is "production, then nothing but test modules to
    /// EOF". That is the exact fragility [`production_region`] was written to
    /// remove one file over, and leaving it standing here meant the two files
    /// this seal covers were read by two different rules, only one of which
    /// had been beaten into shape by measurement. Both go through the same
    /// function now. The shape walk stays: it is a true statement about
    /// `mod.rs` and a useful one, but nothing depends on it any more.
    ///
    /// Note the return type changed with it -- the region is *built*, not
    /// borrowed, and it is already [`sanitized`], so callers that used to
    /// sanitize it themselves no longer need to (doing so anyway is
    /// harmless: `sanitized` preserves byte length and is idempotent over
    /// already-blanked text).
    fn production() -> String {
        production_region_source(include_str!("mod.rs"))
    }

    /// The same idea over **this** file. `production()` reads `mod.rs` only,
    /// which is how a blocking fetch written one file over stayed invisible.
    ///
    /// Not the same *cut*, though: this file has four `#[cfg(test)]` modules
    /// and a first-occurrence cut would hand back 718 lines out of 2808 and
    /// call the other 2090 "test code" without looking. It goes through
    /// [`production_region`], which removes each gated item by brace-matching
    /// and keeps everything between them.
    fn this_files_production() -> String {
        production_region(include_str!("../ui/vault_window/send_ui.rs"))
    }

    /// Every `.rs` file under `deskwarden/src`, walked at test time, as
    /// `(path relative to `src` with `/` separators, contents)`.
    ///
    /// **A directory walk and not an `include_str!` list**, because a list is
    /// a thing somebody has to remember to extend and a file added next month
    /// would simply not be looked at. `CARGO_MANIFEST_DIR` is the crate root
    /// at compile time; this reads from disk, which is the same thing every
    /// source pin in this crate already does through `include_str!`, and
    /// touches nothing but the crate's own sources.
    fn crate_sources() -> Vec<(String, String)> {
        fn walk(dir: &std::path::Path, root: &std::path::Path, out: &mut Vec<(String, String)>) {
            let entries =
                std::fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot read {dir:?}: {e}"));
            let mut paths: Vec<std::path::PathBuf> =
                entries.map(|e| e.expect("a directory entry").path()).collect();
            paths.sort();
            for path in paths {
                if path.is_dir() {
                    walk(&path, root, out);
                } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                    let rel = path
                        .strip_prefix(root)
                        .expect("walked below the root")
                        .to_string_lossy()
                        .replace('\\', "/");
                    let text = std::fs::read_to_string(&path)
                        .unwrap_or_else(|e| panic!("cannot read {path:?}: {e}"));
                    out.push((rel, text));
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut out = Vec::new();
        walk(&root, &root, &mut out);
        out
    }

    /// `text` with every comment and the *contents* of every string, raw
    /// string and character literal replaced by spaces, byte-for-byte in
    /// length so that byte offsets still line up with the original, and
    /// newlines preserved so that line-oriented reads still line up too.
    ///
    /// **Why.** Two reasons, and they are the two ends of the same problem.
    ///
    /// A needle counted in a *comment* is a false positive: writing
    /// `list_sends(` into a doc comment in `job_object.rs` would have turned
    /// the crate walk below red for no behavioural reason at all, which is
    /// the fastest way to get a guard deleted. And a `#[cfg(test)]` written
    /// inside a comment or a string -- this file's own pins are full of
    /// `concat!("#[cfg(", "test)]")` precisely to avoid it -- is a false
    /// *gate*, which would make [`production_region`] discard live production
    /// code and go blind exactly where it must not.
    ///
    /// String literal contents are blanked rather than kept: a call written
    /// in a string is not a call. The delimiters are kept, so the text still
    /// tokenises.
    fn sanitized(text: &str) -> String {
        let b = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut i = 0usize;
        // Blank `n` bytes from `i`, keeping any newline in them.
        let blank = |out: &mut String, from: usize, to: usize| {
            for &c in &b[from..to] {
                // Carriage returns are kept as well as newlines: a pin
                // written as `"\r\n        if let .."` must still match a
                // line whose predecessor was a comment.
                out.push(match c {
                    b'\n' => '\n',
                    b'\r' => '\r',
                    _ => ' ',
                });
            }
        };
        while i < b.len() {
            match b[i] {
                b'/' if b.get(i + 1) == Some(&b'/') => {
                    let start = i;
                    while i < b.len() && b[i] != b'\n' {
                        i += 1;
                    }
                    blank(&mut out, start, i);
                }
                b'/' if b.get(i + 1) == Some(&b'*') => {
                    // Rust block comments nest.
                    let start = i;
                    let mut depth = 0usize;
                    while i < b.len() {
                        if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                            depth += 1;
                            i += 2;
                        } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                            depth -= 1;
                            i += 2;
                            if depth == 0 {
                                break;
                            }
                        } else {
                            i += 1;
                        }
                    }
                    blank(&mut out, start, i);
                }
                b'r' if matches!(b.get(i + 1), Some(&b'"') | Some(&b'#')) => {
                    let mut j = i + 1;
                    let mut hashes = 0usize;
                    while b.get(j) == Some(&b'#') {
                        hashes += 1;
                        j += 1;
                    }
                    if b.get(j) != Some(&b'"') {
                        // Not a raw string: an identifier like `r#type`, or
                        // `r` followed by something else. Copy one byte.
                        out.push('r');
                        i += 1;
                        continue;
                    }
                    out.push('r');
                    blank(&mut out, i + 1, j + 1);
                    i = j + 1;
                    let close: Vec<u8> =
                        std::iter::once(b'"').chain(std::iter::repeat_n(b'#', hashes)).collect();
                    let start = i;
                    while i < b.len() && !b[i..].starts_with(&close) {
                        i += 1;
                    }
                    blank(&mut out, start, i);
                    let end = (i + close.len()).min(b.len());
                    blank(&mut out, i, end);
                    i = end;
                }
                b'"' => {
                    out.push('"');
                    i += 1;
                    let start = i;
                    while i < b.len() {
                        if b[i] == b'\\' {
                            i = (i + 2).min(b.len());
                        } else if b[i] == b'"' {
                            break;
                        } else {
                            i += 1;
                        }
                    }
                    blank(&mut out, start, i.min(b.len()));
                    if i < b.len() {
                        out.push('"');
                        i += 1;
                    }
                }
                b'\'' => {
                    // A character literal, or a lifetime. `'a'`, `'\n'`,
                    // `'\\'` and `'\u{1f}'` all end at the next unescaped
                    // quote on the same line; a lifetime has none.
                    let mut j = i + 1;
                    if b.get(j) == Some(&b'\\') {
                        j += 1;
                        while j < b.len() && b[j] != b'\'' && b[j] != b'\n' {
                            j += 1;
                        }
                    } else {
                        while j < b.len() && (b[j] & 0xc0) == 0x80 {
                            j += 1;
                        }
                        j += 1;
                    }
                    if b.get(j) == Some(&b'\'') {
                        out.push('\'');
                        blank(&mut out, i + 1, j);
                        out.push('\'');
                        i = j + 1;
                    } else {
                        out.push('\'');
                        i += 1;
                    }
                }
                c => {
                    // Multi-byte UTF-8 is copied whole so the output stays
                    // valid UTF-8 and the same byte length.
                    let width = if c < 0x80 {
                        1
                    } else if c >= 0xf0 {
                        4
                    } else if c >= 0xe0 {
                        3
                    } else {
                        2
                    };
                    let end = (i + width).min(b.len());
                    out.push_str(&text[i..end]);
                    i = end;
                }
            }
        }
        out
    }

    /// Whatever the compiler builds into the shipped binary from `text`:
    /// everything that is not inside a `#[cfg(test)]`-gated item, with
    /// comments and literal contents blanked by [`sanitized`].
    ///
    /// **This used to be `text[..text.find("#[cfg(test)]")]`, and that was a
    /// hole big enough to drive the whole defect through.** A first-occurrence
    /// cut is only correct for a file shaped as "production, then nothing but
    /// test modules to EOF" -- and `mod.rs` is that shape only because a
    /// dedicated walk (`nothing_but_gated_test_modules_lives_below_the_pins_cut`)
    /// asserts it every run. **This** file has FOUR `#[cfg(test)]` modules,
    /// and the crate walk hands this function fifty files whose shape nothing
    /// asserts at all. Measured on `4446e9a`: the reviewer inserted
    ///
    /// ```ignore
    /// pub(super) fn prefetch_now() -> Result<Vec<SendSummary>, SendError> {
    ///     let runner = crate::send::CliSendRunner::new(None, /* data dir */);
    ///     crate::send::list_sends(&runner)
    /// }
    /// ```
    ///
    /// at column zero between `mod tests` and `mod fetch_thread_tests` -- a
    /// position that compiles into the shipped binary and that the old cut
    /// could not see -- plus a call in the frame closure. 2061 lib + 217 bin,
    /// 0 failed. A sixty-second freeze, green.
    ///
    /// So the gated items are *removed*, not cut at: each gate is followed to
    /// its item's extent -- the matching `}` of the item's brace group, the
    /// `;` that ends a braceless item such as `#[cfg(test)] use foo::bar;`,
    /// or the `,` that ends a gated **struct field, enum variant, tuple
    /// element or match arm** -- and everything else is kept, however many
    /// times production and tests interleave.
    ///
    /// **The `,` and the depth tracking are the second round's fix, and the
    /// hole they close was strictly worse than the one above.** The first
    /// version of this scanner knew only two terminators, `;` and `{..}`, and
    /// tracked no enclosing brace at all. A gate on an item that has neither
    /// -- a struct field is the shortest -- therefore ran *past the closing
    /// brace of its own parent* and deleted everything up to the next `;` or
    /// brace group ANYWHERE later in the file. Where the first-occurrence cut
    /// was blind only after a point, this was blind at a point of the
    /// author's choosing. Measured on `cbe915e`, in this file's production
    /// immediately above `mod fetch_thread_tests`:
    ///
    /// ```ignore
    /// struct GateHole {
    ///     #[cfg(test)]
    ///     marker: u32,
    ///     real: u32,
    /// }
    ///
    /// pub(super) fn prefetch_now() -> Result<Vec<SendSummary>, SendError> {
    ///     let runner = crate::send::CliSendRunner::new(None, /* data dir */);
    ///     crate::send::list_sends(&runner)
    /// }
    /// ```
    ///
    /// plus the call in the frame closure: the region ended at
    /// `struct GateHole {` and resumed after `prefetch_now`'s body, so both
    /// banned spellings were written out in full inside a function that ran
    /// on the eframe thread every frame. 2068 lib + 217 bin, 0 failed.
    ///
    /// So the walk now carries its own brace and paren depth and **stops
    /// before any closer it did not open**: a `}` or `)` or `]` at local
    /// depth zero is the parent's, not the item's, and the walk ends there
    /// without consuming it. A gated item can therefore never swallow code
    /// beyond its own syntactic parent, whatever shape it has. The walk may
    /// still *under*-consume -- a gated field whose type is
    /// `HashMap<K, V>` ends at the `,` inside the generics, since `<` and `>`
    /// are not tracked (they are not reliably delimiters in Rust) -- and that
    /// direction is deliberate: under-consuming leaves a fragment of TEST
    /// code inside the region, which can only ever turn a guard red, while
    /// over-consuming deletes PRODUCTION code, which is how a guard goes
    /// blind. Every ambiguity here resolves toward the red.
    ///
    /// **Which attributes count as a gate**, in the same direction. The gate
    /// used to be the literal `#[cfg(test)]`, so `#[cfg(all(test, windows))]`
    /// was not recognised and its test module stayed in the "production"
    /// region -- harmless for hiding, but it reds the crate walk the first
    /// time somebody writes a perfectly normal platform-scoped test module.
    /// The rule is now: the attribute is `cfg(..)` and its predicate
    /// *implies* `test`, i.e. a bare `test` reached through nothing but
    /// `all(..)`. Deliberately NOT gates:
    ///
    ///  * `#[cfg(any(test, ..))]` -- `any` is satisfiable without `test`, so
    ///    the item may well be in the shipped binary. Treating it as a gate
    ///    would make `#[cfg(any(test, all()))]` -- which is unconditionally
    ///    true -- a one-line invisibility cloak over any production item.
    ///  * `#[cfg(not(test))]` -- that is production code by definition.
    ///  * `#[cfg_attr(test, ..)]` -- it adds an *attribute* under test; the
    ///    item itself is production either way, and removing it would be the
    ///    Critical above with a different spelling.
    ///
    /// The alternative considered and rejected was to require every file in
    /// the crate to have `mod.rs`'s "one trailing run of test modules" shape,
    /// enforced by a walk. That is a real property and it is what holds
    /// `mod.rs`, but imposing it on ~50 files reshapes files this round has
    /// no business reshaping, and it fixes the *files* rather than the
    /// *function* -- the next file added is out of shape until somebody
    /// notices. Handling the interleaving is the honest fix, and
    /// `the_production_region_survives_interleaved_test_items` runs it
    /// against interleaving that the old cut got wrong.
    fn production_region(text: &str) -> String {
        sanitized(&production_region_source(text))
    }

    /// [`production_region`] before the blanking: the same spans of `text`,
    /// in the original, with comments and literals still readable.
    ///
    /// The gates are still located over the *sanitized* copy -- that is the
    /// whole of how a `#[cfg(test)]` written in a doc comment stays a piece
    /// of prose -- and [`sanitized`] preserves byte length and character
    /// boundaries exactly, so every offset it yields indexes the original.
    ///
    /// Two callers want the two halves and they are not the same want. A
    /// needle counted for a *behavioural* claim ("nothing calls `.recv()`")
    /// must not see comments, so it takes the blanked form. A needle that
    /// pins a *literal* -- `egui::Panel::left("vault-item-list")` -- is
    /// pinning the string's contents, and blanking them turns that pin into
    /// a match against nothing at all.
    fn production_region_source(text: &str) -> String {
        let clean = sanitized(text);
        let b = clean.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut i = 0usize;
        let mut kept_from = 0usize;
        while i < b.len() {
            if b[i] == b'#' {
                if let Some((body, after)) = attribute_span(b, i) {
                    if attribute_implies_test(&clean[body.0..body.1]) {
                        out.push_str(&text[kept_from..i]);
                        i = gated_item_end(b, after);
                        kept_from = i;
                    } else {
                        i = after;
                    }
                    continue;
                }
            }
            i += 1;
        }
        out.push_str(&text[kept_from..]);
        out
    }

    /// If `b[at]` opens an attribute (`#[..]` or `#![..]`), the byte range of
    /// its *contents* and the offset just past its closing `]`.
    ///
    /// Separated from [`production_region`] so the gate decision is made on
    /// the attribute's own text rather than on a substring match that cannot
    /// tell `cfg(test)` from `cfg(not(test))`.
    fn attribute_span(b: &[u8], at: usize) -> Option<((usize, usize), usize)> {
        let mut i = at + 1;
        if b.get(i) == Some(&b'!') {
            i += 1;
        }
        if b.get(i) != Some(&b'[') {
            return None;
        }
        let body_start = i + 1;
        let mut i = body_start;
        let mut square = 1usize;
        let mut round = 0usize;
        while i < b.len() {
            match b[i] {
                b'[' => square += 1,
                b'(' => round += 1,
                b')' => round = round.saturating_sub(1),
                b']' => {
                    square -= 1;
                    if square == 0 && round == 0 {
                        return Some(((body_start, i), i + 1));
                    }
                }
                _ => {}
            }
            i += 1;
        }
        None
    }

    /// Whether an attribute's contents mean "this item exists only under
    /// `cfg(test)`", and so may be removed from the production region.
    ///
    /// See [`production_region`]'s doc for the cases this deliberately says
    /// `false` to. The shape of the answer: the head identifier must be
    /// exactly `cfg`, and a bare `test` token must be reachable through
    /// nothing but `all(..)` -- any `not(..)`, `any(..)` or unknown
    /// combinator on the way makes it a maybe, and a maybe is production.
    /// The arms of an `any(..)` that CANNOT hold in any build of this crate,
    /// removed -- and an `any(..)` left with one arm rewritten to `all(..)`,
    /// which is what `any(x)` and `all(x)` both mean.
    ///
    /// **Why this exists.** `#[cfg(any(test, unix))] mod ..` is an item that
    /// provably does not ship: this crate depends on the `windows` crate
    /// unconditionally and contains no `cfg(unix)`, no `target_os` and no
    /// `target_family` anywhere, so it builds for exactly one target family.
    /// **M-G**, measured red before this: the module was kept whole, and the
    /// crate-wide call-site walk reported `list_sends` as called from this
    /// file's production code. Over-reporting is the SAFE direction, which is
    /// why this was Important and not Critical -- but a guard that accuses
    /// production code of something untrue is a guard the next developer
    /// weakens, and that is the expensive failure.
    ///
    /// **What this deliberately does NOT do.** It does not make `any(test,
    /// ..)` a gate. That would be unsound and the reason is exact: `all()`
    /// with zero arguments is unconditionally TRUE in `cfg`, so
    /// `#[cfg(any(test, all()))]` really does ship, and stripping it would
    /// delete production code from the region every guard in this module
    /// reads. Only arms on an explicit, closed list are removed:
    ///
    ///  * `unix`, and `all(unix)`;
    ///  * `not(windows)`.
    ///
    /// Anything else -- a feature, an unknown combinator, a `target_os` key
    /// whose value `sanitized` has blanked -- survives, the `any` keeps two
    /// or more arms, and the item stays in production. If this crate ever
    /// grows a second target family, this list is the one thing to delete.
    fn without_impossible_arms(body: &str) -> String {
        let trimmed = body.trim();
        let Some(open) = trimmed.find('(') else {
            return trimmed.to_string();
        };
        let head = &trimmed[..open];
        if head.is_empty() || !head.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return trimmed.to_string();
        }
        // The `(` at `open` must be closed by the LAST byte, or this is not
        // one combinator applied to a list and nothing here understands it.
        let mut depth = 0usize;
        for (at, c) in trimmed.char_indices().skip(open) {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && at + 1 != trimmed.len() {
                        return trimmed.to_string();
                    }
                }
                _ => {}
            }
        }
        if depth != 0 {
            return trimmed.to_string();
        }
        let inner = &trimmed[open + 1..trimmed.len() - 1];
        let mut arms: Vec<String> =
            top_level_arms(inner).iter().map(|a| without_impossible_arms(a)).collect();
        if head == "any" {
            arms.retain(|arm| !cannot_hold_in_any_build(arm));
            if arms.len() == 1 {
                return format!("all({})", arms[0]);
            }
        }
        format!("{head}({})", arms.join(", "))
    }

    /// `inner` split on the commas that are not inside a nested list.
    fn top_level_arms(inner: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut depth = 0usize;
        let mut from = 0usize;
        for (at, c) in inner.char_indices() {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    out.push(inner[from..at].trim().to_string());
                    from = at + 1;
                }
                _ => {}
            }
        }
        let last = inner[from..].trim();
        if !last.is_empty() {
            out.push(last.to_string());
        }
        out
    }

    /// Whether `arm` is false in every build this crate has. The closed list
    /// [`without_impossible_arms`]'s doc names, and nothing else.
    fn cannot_hold_in_any_build(arm: &str) -> bool {
        matches!(arm, "unix" | "all(unix)" | "not(windows)")
    }

    fn attribute_implies_test(body: &str) -> bool {
        // See [`without_impossible_arms`]: this is the ONLY normalisation,
        // and it removes arms on a closed list, never `test` and never an
        // arm it does not recognise.
        let normalised = without_impossible_arms(body);
        let body = normalised.as_str();
        let b = body.as_bytes();
        // The identifier that opened each still-open `(`, outermost first.
        let mut opened: Vec<&str> = Vec::new();
        let mut i = 0usize;
        while i < b.len() {
            let c = b[i];
            if c.is_ascii_alphanumeric() || c == b'_' {
                let start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                let word = &body[start..i];
                let mut j = i;
                while j < b.len() && (b[j] as char).is_whitespace() {
                    j += 1;
                }
                if b.get(j) == Some(&b'(') {
                    // A combinator (or the head `cfg` itself).
                    if opened.is_empty() && word != "cfg" {
                        // `cfg_attr`, `derive`, `allow`, ... -- not a gate at
                        // all, whatever it contains.
                        return false;
                    }
                    opened.push(word);
                    i = j + 1;
                } else if word == "test" && opened.iter().all(|f| *f == "cfg" || *f == "all") {
                    return !opened.is_empty();
                }
                continue;
            }
            if c == b')' {
                opened.pop();
            }
            i += 1;
        }
        false
    }

    /// The offset just past the end of the item a gate at `from` applies to,
    /// or -- if the item ends by running into a closer this walk did not open
    /// -- the offset of that closer, which is NOT consumed.
    ///
    /// The second half is the whole point; see [`production_region`]'s doc.
    ///
    /// **Generic parameter lists.** `,` terminates a gated item because a
    /// gate can sit on a struct field, an enum variant or a match arm, none
    /// of which is brace-delimited. But a `,` also occurs inside `<T, U>`,
    /// and until this round that ended the walk in the middle of an item
    /// header:
    ///
    /// ```ignore
    /// #[cfg(test)] fn gated_generic<T, U>(_a: T) -> Option<U> { .. }
    /// ```
    ///
    /// **M-D**, measured green at 2072 lib + 217 bin: the walk stopped after
    /// `<T,`, the body stayed in the "production region", and the crate-wide
    /// call-site walk reported that `list_sends` "is called from
    /// `vault_window/send_ui.rs` in the crate's production code". That
    /// sentence is FALSE -- the function is test-only -- and a guard that
    /// accuses production code of something untrue is a guard the next
    /// developer weakens. A gated generic test helper is an ordinary thing to
    /// write.
    ///
    /// So `<`/`>` are tracked, but conservatively, because this walk's
    /// failure modes are not symmetric: under-consuming leaves test code in
    /// the production region and over-reports (safe, and what M-D did),
    /// while OVER-consuming deletes real production code from the region and
    /// blinds every guard that reads it -- which is M-1, the defect the
    /// previous round fixed and this one must not reintroduce. Three rules
    /// bound it:
    ///
    ///  * a `<` counts only when it touches the name in front of it, so
    ///    `if a < b` and `1 < 2` open nothing;
    ///  * `{` and `}` clear the count outright, because no brace can sit
    ///    inside a generic parameter list;
    ///  * `;` terminates the item whatever the count says.
    ///
    /// Together those mean an unbalanced `<` can delay the end of an item at
    /// most to the end of the statement it is in, and never past a brace.
    fn gated_item_end(b: &[u8], from: usize) -> usize {
        let mut i = from;
        // Depths of what THIS walk opened. A closer while the matching depth
        // is zero belongs to the item's parent, and the item ends before it.
        let mut brace = 0usize;
        let mut round = 0usize;
        // Generic-parameter depth -- see this function's doc for M-D, the
        // measured mutant this exists for.
        let mut angle = 0usize;
        while i < b.len() {
            match b[i] {
                b'(' | b'[' => round += 1,
                b')' | b']' => {
                    if round == 0 && brace == 0 {
                        return i;
                    }
                    round = round.saturating_sub(1);
                }
                // A `<` that opens a generic list follows the name it belongs
                // to with nothing between (`fn f<T>`, `struct S<T>`, `impl<T>`,
                // `Foo::<T>`). A `<` with a space in front of it is a
                // comparison, and is deliberately not counted -- see the doc.
                b'<' if round == 0
                    && brace == 0
                    && matches!(
                        i.checked_sub(1).map(|p| b[p]),
                        Some(c) if c.is_ascii_alphanumeric() || c == b'_' || c == b'>' || c == b':'
                    ) =>
                {
                    angle += 1;
                }
                b'>' if angle > 0 => angle -= 1,
                b'{' => {
                    // A brace cannot occur inside a generic parameter list, so
                    // reaching one means whatever opened `angle` was not a
                    // generic after all. Dropping it here is what bounds the
                    // damage a miscount can do to a single item header.
                    angle = 0;
                    brace += 1;
                }
                b'}' => {
                    angle = 0;
                    if brace == 0 {
                        return i;
                    }
                    brace -= 1;
                    if brace == 0 {
                        return i + 1;
                    }
                }
                // A braceless item (`use foo;`), or a gated field, variant,
                // tuple element or match arm.
                //
                // `;` terminates whatever `angle` says, for the same reason
                // `{` clears it: a semicolon cannot sit inside a generic list,
                // so an unbalanced `<` can never carry this walk past the end
                // of the statement it is in.
                b';' if round == 0 && brace == 0 => return i + 1,
                b',' if round == 0 && brace == 0 && angle == 0 => return i + 1,
                _ => {}
            }
            i += 1;
        }
        b.len()
    }

    /// The controls on [`production_region`] and [`sanitized`]. Without them
    /// the function above is a hundred lines of unexercised string handling
    /// standing between every guard in this module and the code it guards.
    ///
    /// Each case is a shape the OLD first-occurrence cut got wrong, or one
    /// the new scanner could plausibly get wrong.
    #[test]
    fn the_production_region_survives_interleaved_test_items() {
        let gate = concat!("#[cfg(", "test)]");

        // 1. The reviewer's mutation, in miniature: production BETWEEN two
        //    gated modules. The old cut returned "keep\n" and lost `sneaked`.
        let interleaved = format!(
            "fn keep_a() {{}}\n{gate}\nmod t1 {{\n    fn inner() {{ let x = 1; }}\n}}\n\
             fn sneaked() {{ danger(); }}\n{gate}\nmod t2 {{\n    fn inner() {{}}\n}}\n\
             fn keep_b() {{}}\n"
        );
        let region = production_region(&interleaved);
        for kept in ["keep_a", "sneaked", "danger()", "keep_b"] {
            assert!(region.contains(kept), "{kept:?} was dropped from {region:?}");
        }
        for dropped in ["mod t1", "mod t2", "fn inner"] {
            assert!(!region.contains(dropped), "{dropped:?} survived in {region:?}");
        }

        // 1b. **M-D**: a gated GENERIC. The `,` inside `<T, U>` used to end
        //     the walk in the middle of the item header, leaving the body in
        //     the production region -- and the crate-wide call-site walk then
        //     reported that `list_sends` is called from this file's
        //     production code, which was not true. See `gated_item_end`.
        let generic = format!(
            "fn keep_c() {{}}\n{gate}\nfn gated_generic<T, U>(_a: T) -> Option<U> \
             {{ list_sends(); None }}\nfn keep_d() {{}}\n"
        );
        let region = production_region(&generic);
        for kept in ["keep_c", "keep_d"] {
            assert!(region.contains(kept), "{kept:?} was dropped from {region:?}");
        }
        for dropped in ["gated_generic", "list_sends", "Option<U>"] {
            assert!(
                !region.contains(dropped),
                "{dropped:?} survived in {region:?} -- a gated generic test helper is still \
                 being reported as production code"
            );
        }

        // 1c. The over-consume direction, which is the dangerous one (M-1).
        //     A `<` used as a comparison must not swallow the production code
        //     after the gated item.
        let compared = format!(
            "fn keep_e() {{}}\n{gate}\nconst SMALL: bool = 1 < 2;\nfn keep_f() \
             {{ danger(); }}\n"
        );
        let region = production_region(&compared);
        for kept in ["keep_e", "keep_f", "danger()"] {
            assert!(
                region.contains(kept),
                "{kept:?} was dropped from {region:?} -- the angle tracking over-consumed, \
                 which deletes production code from the region every guard reads"
            );
        }
        assert!(!region.contains("SMALL"), "the gated const survived in {region:?}");
        // The old rule, stated here so the improvement is measured and not
        // merely asserted in prose.
        let old_cut = &interleaved[..interleaved.find(gate).expect("a gate")];
        assert!(
            !old_cut.contains("sneaked"),
            "control: the first-occurrence cut this replaced already saw the interleaved \
             production item, so this test is not measuring anything"
        );

        // 2. Nested braces inside a gated module do not end it early.
        let nested = format!("{gate}\nmod t {{\n    fn f() {{ if x {{ y(); }} }}\n}}\nfn after() {{}}\n");
        let region = production_region(&nested);
        assert!(region.contains("fn after"), "{region:?}");
        assert!(!region.contains("y()"), "a nested brace ended the gated module early: {region:?}");

        // 3. A braceless gated item ends at its semicolon, and does not eat
        //    the file. A `[u8; 4]` in the way must not end it either.
        let braceless = format!("{gate}\nuse foo::bar;\nfn after() {{}}\n");
        assert!(production_region(&braceless).contains("fn after"));
        let with_array = format!("{gate}\nstatic S: [u8; 4] = [0; 4];\nfn after() {{}}\n");
        let region = production_region(&with_array);
        assert!(region.contains("fn after"), "a `;` inside `[..]` ended the item early: {region:?}");
        assert!(!region.contains("static S"), "{region:?}");

        // 4. A gate written in a COMMENT or a STRING is not a gate. This is
        //    the failure mode that would make the region discard live code.
        let in_prose = format!("// {gate} in prose\nfn kept() {{}}\nlet s = \"{gate}\";\nfn also() {{}}\n");
        let region = production_region(&in_prose);
        assert!(region.contains("fn kept"), "a gate in a comment cut production: {region:?}");
        assert!(region.contains("fn also"), "a gate in a string cut production: {region:?}");

        // 5. Comments and literal contents are blanked, so a needle written
        //    in either is not counted -- and the code around them survives.
        let commented = "fn a() {} // list_sends( in a comment\nfn b() {}\n\
                         /* list_sends( */ fn c() {}\nlet s = \"list_sends(\";\n";
        let region = production_region(commented);
        assert_eq!(
            region.matches(concat!("list_", "sends(")).count(),
            0,
            "a needle in a comment or a string was counted: {region:?}"
        );
        for kept in ["fn a", "fn b", "fn c", "let s"] {
            assert!(region.contains(kept), "{kept:?} was blanked with its comment: {region:?}");
        }

        // 6. `sanitized` preserves byte length and newlines, which is what
        //    lets offsets and line reads taken over it mean anything.
        let messy = "fn a() { /* x\ny */ let c = '\\''; let s = \"q\\\"z\"; }\n// tail\n";
        let clean = sanitized(messy);
        assert_eq!(clean.len(), messy.len(), "sanitized changed the byte length");
        assert_eq!(
            clean.matches('\n').count(),
            messy.matches('\n').count(),
            "sanitized changed the line count"
        );
        // And CRLF survives blanking, or every `"\r\n.."` pin taken over a
        // sanitized region silently matches nothing.
        let crlf = "// a comment\r\nfn kept() {}\r\n";
        assert!(
            sanitized(crlf).contains("\r\nfn kept() {}"),
            "a blanked CRLF comment ate the carriage return: {:?}",
            sanitized(crlf)
        );
        assert!(clean.contains("fn a() {"), "{clean:?}");
        assert!(!clean.contains("tail"), "a line comment survived: {clean:?}");

        // 7. A lifetime is not a character literal: blanking from `'a` to the
        //    next quote would swallow real code.
        let lifetimes = "fn f<'a>(x: &'a str) -> &'a str { list_sends(x) }\n";
        assert!(
            production_region(lifetimes).contains(concat!("list_", "sends(x)")),
            "lifetimes were treated as character literals: {:?}",
            production_region(lifetimes)
        );

        // 8. Raw strings, including hashed ones containing quotes.
        let raws = "let a = r\"list_sends(\"; let b = r#\"a \" list_sends( b\"#; fn kept() {}\n";
        let region = production_region(raws);
        assert_eq!(region.matches(concat!("list_", "sends(")).count(), 0, "{region:?}");
        assert!(region.contains("fn kept"), "{region:?}");

        // 9. **A GATED ITEM MAY NOT CONSUME ITS PARENT.** The measured
        //    survivor this function's second round exists for: a gate on an
        //    item with neither a `;` nor a `{..}` of its own -- a struct
        //    field, an enum variant, a tuple element, a match arm -- used to
        //    run past the enclosing `}` and delete everything up to the next
        //    terminator anywhere later in the file. `victim` stands where
        //    `prefetch_now` stood.
        for (shape, parent) in [
            ("a struct field", format!("struct S {{\n    {gate}\n    marker: u32,\n    real: u32,\n}}\n")),
            ("a trailing struct field", format!("struct S {{\n    real: u32,\n    {gate}\n    marker: u32\n}}\n")),
            ("an enum variant", format!("enum E {{\n    Real,\n    {gate}\n    Marker(u32),\n}}\n")),
            ("a tuple element", format!("struct T(u32, {gate} u32);\n")),
            ("a match arm", format!("fn f(e: E) {{\n    match e {{\n        {gate}\n        E::Marker(_) => probe(),\n        E::Real => {{ real(); }}\n    }}\n}}\n")),
            ("a fn parameter", format!("fn g(a: u32, {gate} b: u32) {{ inner(); }}\n")),
        ] {
            let source = format!("{parent}\nfn victim() {{ list_sends(&runner); }}\n");
            let region = production_region(&source);
            assert!(
                region.contains("fn victim"),
                "{shape} gated with {gate:?} swallowed the production item after its parent: \
                 {region:?}"
            );
            assert!(
                region.contains(concat!("list_", "sends(")),
                "{shape} gated with {gate:?} hid a banned call from every needle in this \
                 module: {region:?}"
            );
            assert!(
                !region.contains("marker") && !region.contains("Marker") && !region.contains("b: u32"),
                "{shape} was not removed at all: {region:?}"
            );
        }

        // 10. The same in the other direction: the gate is a PREDICATE, not a
        //     literal. `all(test, ..)` is test-only and must be removed (it
        //     is a normal thing to write and would otherwise red the crate
        //     walk); `any(..)`, `not(..)` and `cfg_attr` may all be in the
        //     shipped binary and must NOT be, or each becomes a hiding place
        //     as large as the one case 9 closes.
        let removed = "#[cfg(all(test, windows))]\nmod t { fn hidden() {} }\nfn kept() {}\n";
        let region = production_region(removed);
        assert!(region.contains("fn kept"), "{region:?}");
        assert!(!region.contains("hidden"), "`all(test, ..)` was not recognised as test-only: {region:?}");

        //     And **M-G**: an `any(..)` every one of whose other arms is
        //     false in every build this crate has. `unix` on a crate that
        //     depends on `windows` unconditionally is an item that provably
        //     does not ship, and keeping it whole reddened the crate walk
        //     with a sentence that was not true. See
        //     `without_impossible_arms` -- and note the cases just below,
        //     which stay in production, because this is NOT a rule that
        //     `any(test, ..)` is a gate.
        for impossible in ["unix", "not(windows)", "all(unix)"] {
            let source = format!(
                "#[cfg(any(test, {impossible}))]\nmod t {{ fn hidden() {{}} }}\nfn kept() {{}}\n"
            );
            let region = production_region(&source);
            assert!(region.contains("fn kept"), "{region:?}");
            assert!(
                !region.contains("hidden"),
                "`any(test, {impossible})` was kept whole, so a test-only module is still \
                 being reported as production code: {region:?}"
            );
        }
        // Arms that could BOTH hold: still production, whichever way round.
        for shipped in ["#[cfg(any(test, unix, windows))]", "#[cfg(any(test, windows))]"] {
            let source = format!("{shipped}\nmod t {{ fn hidden() {{}} }}\nfn keeper() {{}}\n");
            assert!(
                production_region(&source).contains("hidden"),
                "{shipped} was stripped, and an item that can ship is production"
            );
        }
        for (why, kept) in [
            ("`any(test, ..)` can hold without `test`", "#[cfg(any(test, feature_x))]\nfn shipped() { list_sends(&r); }\n"),
            ("`any(test, all())` is unconditionally true", "#[cfg(any(test, all()))]\nfn shipped() { list_sends(&r); }\n"),
            ("`not(test)` IS production", "#[cfg(not(test))]\nfn shipped() { list_sends(&r); }\n"),
            ("`cfg_attr` gates an attribute, not the item", "#[cfg_attr(test, derive(Debug))]\nfn shipped() { list_sends(&r); }\n"),
        ] {
            let region = production_region(kept);
            assert!(
                region.contains(concat!("list_", "sends(")),
                "{why}, so removing the item hides production code: {region:?}"
            );
        }

        // 11. Non-vacuity: over this crate's own files the region is neither
        //    everything nor nothing.
        let here = include_str!("../ui/vault_window/send_ui.rs");
        let region = this_files_production();
        assert!(
            region.len() > 5_000,
            "control: this file's production region is only {} bytes",
            region.len()
        );
        assert!(
            region.len() < here.len() * 2 / 3,
            "control: this file's production region is {} of {} bytes -- the four test modules \
             are not being removed",
            region.len(),
            here.len()
        );
        assert!(
            !region.contains(concat!("mod fetch_thread_", "tests")),
            "a `#[cfg(test)]` module survived into this file's production region"
        );
        assert!(
            region.contains(concat!("fn draw_send_", "pane")),
            "the pane's own entry point is missing from this file's production region"
        );
    }

    /// A named function's body, from its opening `(` to the first `}` at the
    /// indentation the function itself is written at.
    ///
    /// `indent` is a parameter and not a hardcoded column zero because both
    /// functions this reads now live inside `mod send_fetch_thread`, and a
    /// column-zero terminator there would run to the module's own closing
    /// brace and swallow every sibling. A wrong `indent` is not silent: the
    /// terminator is required to be found rather than defaulted to
    /// end-of-slice, so the slice cannot quietly become "the rest of the
    /// file" -- which is how a body pin turns into a pin on nothing in
    /// particular.
    fn body_of(name: &str, indent: &str) -> String {
        let production = production();
        let opener = format!("fn {name}(");
        let start = production
            .find(&opener)
            .unwrap_or_else(|| panic!("`{name}` is gone from production"));
        let rest = &production[start + opener.len()..];
        let closer = format!("\r\n{indent}}}\r\n");
        let end = rest.find(&closer).unwrap_or_else(|| {
            panic!("`{name}` has no closing brace at the indentation {indent:?}")
        });
        rest[..end].to_string()
    }

    /// Every `mod NAME;` item written in `region` -- the declarations that
    /// name a SECOND FILE -- in source order, deduplicated.
    ///
    /// `mod x { .. }` is deliberately skipped: an inline module's body is in
    /// this very text, so every count taken over `region` already reads it.
    /// `mod y;` written *inside* an inline `mod x { .. }` is NOT harmless and
    /// is NOT resolved here -- it is reported like any other child, and
    /// [`send_module_files`] resolves children against the FILE, so the
    /// lookup for `send/y.rs` fails loudly rather than guessing. That panic
    /// is the guard; this function does nothing for it.
    ///
    /// The shape is lifted from `job_object.rs`'s `production_mod_children`,
    /// which is the crate's existing, transitive, fail-by-default module
    /// discovery. The one difference is that it reads a *glued* `code_only`
    /// view while this reads [`production_region`], which keeps whitespace --
    /// so `mod` must be followed by a space here rather than by the name.
    fn mod_children(region: &str) -> Vec<String> {
        let b = region.as_bytes();
        let is_ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        let mut out: Vec<String> = Vec::new();
        let mut from = 0usize;
        while let Some(at) = region[from..].find("mod") {
            let start = from + at;
            from = start + 3;
            // `mod` must be a token: not the tail of `submod`, not the head
            // of `module_of`. Being generous in either direction costs a
            // false POSITIVE -- a name that resolves to no file, which fails
            // loudly -- never a miss.
            if (start > 0 && is_ident(b[start - 1])) || b.get(from).is_some_and(|c| is_ident(*c)) {
                continue;
            }
            let mut i = from;
            while b.get(i).is_some_and(|c| c.is_ascii_whitespace()) {
                i += 1;
            }
            let name_start = i;
            while b.get(i).is_some_and(|c| is_ident(*c)) {
                i += 1;
            }
            if i == name_start {
                continue;
            }
            let name = region[name_start..i].to_string();
            while b.get(i).is_some_and(|c| c.is_ascii_whitespace()) {
                i += 1;
            }
            if b.get(i) != Some(&b';') {
                continue;
            }
            if !out.contains(&name) {
                out.push(name);
            }
            from = i;
        }
        out
    }

    /// **Every file whose module path is under `crate::send`**, the root
    /// first, discovered by walking `mod` items transitively rather than from
    /// a list a new file would not be on.
    ///
    /// **Why this exists.** `crate::send`'s privacy -- the E0603 wall that
    /// `ec71706` put around `CliSendRunner` -- extends to all of that
    /// module's DESCENDANTS, and a descendant lives in a DIFFERENT FILE.
    /// Every per-file count in this module keyed on the literal path string
    /// `"send.rs"`, so the descendant was read by none of them. Measured on
    /// `89d5e8e`, a NEW FILE `src/send/inner.rs`:
    ///
    /// ```ignore
    /// use super::{SendError, SendRunner, SendSummary};
    /// pub fn warm(session: &str) -> Result<Vec<SendSummary>, SendError> {
    ///     let runner = super::CliSendRunner {   // struct literal -- private
    ///         job: None,                        // fields are visible in a
    ///         data_dir: None,                   // descendant module
    ///         session: Some(zeroize::Zeroizing::new(session.to_string())),
    ///     };
    ///     let raw = runner.run(&super::list_invocation(Some(session)))?;
    ///     let _ = raw;
    ///     Ok(Vec::new())
    /// }
    /// ```
    ///
    /// plus `pub mod inner;` in `send.rs` and
    /// `let _ = crate::send::inner::warm(&session_token);` in the frame
    /// closure, SURVIVED TWICE at 2112 lib / 217 bin / 0 failed / 0 warnings,
    /// byte-identical both runs: an unbounded per-frame, up-to-sixty-second
    /// blocking `bw send list` on the eframe thread. Every guard missed it
    /// for a different reason. The per-file counts read `send.rs`, which
    /// gained one line, `pub mod inner;`, spelling no needle. The crate-wide
    /// call-site map counts `list_sends(`, `cli_send_list(` and the two
    /// constructors -- a STRUCT LITERAL spells none of them, and
    /// `runner.run(&list_invocation(..))` bypasses `list_sends` entirely,
    /// which is the very bypass the author had documented for the
    /// in-`send.rs` case, transplanted one file over. And type privacy does
    /// nothing at all: a descendant sees the type, its private fields and the
    /// private `list_invocation` alike.
    ///
    /// The residual the previous round disclosed was understated. It was
    /// framed as "one spelling away"; it was one FILE away, and adding that
    /// file needed no counted spelling.
    ///
    /// So the counts below are taken over this set, not over one path.
    fn send_module_files(files: &[(String, String)]) -> Vec<String> {
        let has = |p: &str| files.iter().any(|(f, _)| f == p);
        let root = if has("send.rs") { "send.rs" } else { "send/mod.rs" };
        assert!(
            has(root),
            "control: the crate walk found neither `send.rs` nor `send/mod.rs`, so the module \
             whose descendants every count below reads does not exist under either name this \
             walk can follow. Resolve that rather than letting the closure fence nothing"
        );
        let mut out = vec![root.to_string()];
        let mut at = 0usize;
        while at < out.len() {
            let file = out[at].clone();
            at += 1;
            let text = files
                .iter()
                .find(|(p, _)| *p == file)
                .map(|(_, t)| t.as_str())
                .unwrap_or_else(|| {
                    panic!(
                        "the `crate::send` closure wants to read `src/{file}`, which the crate \
                         walk did not find. Do not let the closure quietly stop here"
                    )
                });
            let region = production_region(text);
            // A `#[path = ".."]` attribute re-points a `mod` item at an
            // arbitrary file -- possibly outside `src/` -- so both candidates
            // below would be wrong while the real descendant, where
            // `CliSendRunner`'s private fields and `list_invocation` are
            // still in scope, sat outside every count. There is no such
            // attribute in this module and no reason for one, so it is
            // refused outright rather than followed. (Refused the same way,
            // and for the same reason, as in `job_object.rs`'s closure.)
            let glued: String = region.chars().filter(|c| !c.is_whitespace()).collect();
            for spelling in [concat!("#[pa", "th="), concat!(",pa", "th="), concat!("(pa", "th=")] {
                assert!(
                    !glued.contains(spelling),
                    "production `src/{file}` carries a `path = ..` attribute ({spelling:?}). \
                     That re-points a `mod` item at a file this closure would not look at, \
                     which puts a descendant of `crate::send` -- where the private runner, its \
                     private fields and the private `list_invocation` are all in scope -- \
                     outside every count in this module. Put the child where its `mod` name \
                     says it goes"
                );
            }
            for child in mod_children(&region) {
                let dir = file.trim_end_matches(".rs").trim_end_matches("/mod");
                let flat = format!("{dir}/{child}.rs");
                let nested = format!("{dir}/{child}/mod.rs");
                // BOTH existing is refused rather than resolved: rustc itself
                // errors (E0761), so the two would disagree about which file
                // is even compiled and this closure would read one while the
                // other sat unread.
                let present: Vec<String> =
                    [flat, nested].into_iter().filter(|c| has(c)).collect();
                assert!(
                    present.len() < 2,
                    "production `src/{file}` declares `mod {child};` and BOTH {present:?} \
                     exist. rustc refuses that outright (E0761), so this tree does not build \
                     -- and if it somehow did, this closure would read one file and leave the \
                     other entirely uncounted. Delete whichever one is not the module"
                );
                let found = present.into_iter().next().unwrap_or_else(|| {
                    panic!(
                        "production `src/{file}` declares `mod {child};` but neither \
                         `src/{dir}/{child}.rs` nor `src/{dir}/{child}/mod.rs` exists, so this \
                         closure cannot count the file it pulls in. If the `mod` item sits \
                         inside an INLINE `mod` in this file, the real file is a directory \
                         deeper than either name above: this scan finds `mod` items wherever \
                         they are written but resolves them against the FILE, so it stops here \
                         rather than guessing, and the fix is to stop nesting it"
                    )
                });
                if !out.contains(&found) {
                    out.push(found);
                }
            }
        }
        // The half of the module that lives in the shared core: the model,
        // which `send.rs` hands on by name. Counted and pinned with the rest.
        let model = "core/send_model.rs";
        assert!(
            has(model) && out.iter().any(|f| files.iter().any(|(p, t)| p == f && t.contains("deskwarden_core::send_model"))),
            "control: `crate::send` no longer takes its model from `src/{model}`"
        );
        out.push(model.to_string());
        out
    }

    /// The production halves of [`send_module_files`], joined -- the text
    /// every "`send.rs` spells this needle exactly N times" count reads.
    fn send_module_production(files: &[(String, String)]) -> String {
        send_module_files(files)
            .iter()
            .map(|file| {
                files
                    .iter()
                    .find(|(p, _)| p == file)
                    .map(|(_, text)| production_region(text))
                    .unwrap_or_else(|| panic!("`src/{file}` is in the closure but not the walk"))
            })
            .collect::<Vec<_>>()
            .join("\r\n")
    }

    /// The body of `mod send_fetch_thread`, from its opener to the first `}`
    /// at column zero.
    ///
    /// **The privacy boundary the blocking fetch lives behind**, sliced the
    /// way `the_item_list_is_drawn_only_inside_the_not_sends_gate` slices its
    /// gate, so the pins below can say "inside there and nowhere else" rather
    /// than "somewhere in the file".
    /// `mod backend_tasks`'s text -- the module that chooses between `bw send`
    /// and the built-in client, and holds both implementations.
    ///
    /// [`sealed_module`]'s body with one opener changed, and a separate
    /// function rather than a parameterised one for that function's reason: a
    /// helper taking the opener as an argument is a helper a caller can be
    /// handed the wrong opener for, which would slice the other module and
    /// assert about it under this one's name.
    fn backend_tasks_module() -> String {
        let production = production();
        let opener = concat!("mod backend_", "tasks {\r\n");
        assert_eq!(
            production.matches(opener).count(),
            1,
            "{opener:?} is not in production exactly once -- the module the four Sends \
             backends are chosen in is gone, or there are two of them"
        );
        let start = production.find(opener).expect("counted just above");
        let rest = &production[start + opener.len()..];
        let end = rest
            .find("\r\n}\r\n")
            .expect("`mod backend_tasks` has no closing brace at column zero");
        rest[..end].to_string()
    }

    /// One `impl .. {` block inside [`backend_tasks_module`], by its header line.
    ///
    /// The header is matched whole and must occur exactly once, and the block
    /// ends at the first `}` written at four spaces -- which inside that
    /// module is the impl's own close and nothing else, because every method
    /// and every `match` inside one is indented further.
    fn tasks_impl(header: &str) -> String {
        // A trailing newline, because the module slice stops at its own last
        // `}` -- so without one the LAST impl block in it has no closer to
        // find and this panics on the block it is most often asked for.
        let module = format!("{}\r\n", backend_tasks_module());
        let opener = format!("    {header} {{\r\n");
        assert_eq!(
            module.matches(&opener).count(),
            1,
            "{opener:?} is not in `mod backend_tasks` exactly once"
        );
        let start = module.find(&opener).expect("counted just above");
        let rest = &module[start + opener.len()..];
        let end = rest
            .find("\r\n    }\r\n")
            .expect("that impl block has no closing brace at four spaces");
        rest[..end].to_string()
    }

    /// [`body_of`], but reading a REGION rather than the whole production --
    /// which is what makes it usable on `fn list(`, a name three items in
    /// `mod backend_tasks` share (the trait's declaration and the two impls').
    fn body_in(region: &str, name: &str, indent: &str) -> String {
        // A trailing newline, for [`tasks_impl`]'s reason: a region slice
        // stops at its own last `}`, so the LAST item in one would have no
        // closer to find and this would panic on it.
        let region = &format!("{region}\r\n");
        let opener = format!("fn {name}(");
        let start = region
            .find(&opener)
            .unwrap_or_else(|| panic!("`{name}` is gone from that region"));
        let rest = &region[start + opener.len()..];
        let closer = format!("\r\n{indent}}}\r\n");
        let end = rest.find(&closer).unwrap_or_else(|| {
            panic!("`{name}` has no closing brace at the indentation {indent:?}")
        });
        rest[..end].to_string()
    }

    fn sealed_module() -> String {
        let production = production();
        let opener = concat!("mod send_fetch_", "thread {\r\n");
        assert_eq!(
            production.matches(opener).count(),
            1,
            "{opener:?} is not in production exactly once -- the module the blocking Sends \
             fetch is sealed inside is gone, or there are two of them"
        );
        let start = production.find(opener).expect("counted just above");
        let rest = &production[start + opener.len()..];
        let end = rest
            .find("\r\n}\r\n")
            .expect("`mod send_fetch_thread` has no closing brace at column zero");
        rest[..end].to_string()
    }

    /// Whitespace-insensitive, so this is a pin on the code and not on the
    /// formatter.
    fn squashed(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// **`spawn_send_list` is the delegation and nothing else.**
    ///
    /// An *equality*, not a set of needles. A needle-based pin over this
    /// function can be satisfied while the property is violated -- that is
    /// how the previous one was defeated -- and there is no hoist, no `let`
    /// binding above the call, and no helper-function spelling that survives
    /// an exact match of the whole body. Anything at all added here fails,
    /// including the one shape that would otherwise slip past a behavioural
    /// test of `spawn_send_list_with`:
    ///
    /// ```ignore
    /// let answer = real_send_list();                       // eframe thread
    /// spawn_send_list_with(ctx, tx, generation, move || answer);
    /// ```
    #[test]
    fn spawn_send_list_only_hands_the_real_fetch_to_the_tested_spawner() {
        let expected = squashed(&format!(
            "ctx_for_sends: egui::Context, tx: SendListSender, generation: u64, \
             session: zeroize::Zeroizing<String>, ) {{ {}(ctx_for_sends, tx, generation, \
             move || {}(&session)); ",
            concat!("spawn_send_list_", "with"),
            concat!("real_send_", "list")
        ));
        let actual = squashed(&body_of(concat!("spawn_send_", "list"), "    "));
        assert_eq!(
            actual, expected,
            "`spawn_send_list` is no longer purely a delegation to the spawner that \
             `fetch_thread_tests` drives. Anything else in this function is work done on \
             whichever thread called it -- and the only caller is the eframe frame closure."
        );
    }

    /// **The fetch is four equalities now, and that is the point.**
    ///
    /// This used to be ONE whole-body equality over `real_send_list`, whose
    /// body was a `backend_policy::selected()` branch with a `bw send list`
    /// under it. Three more functions in three other modules carried the same
    /// branch, written out longhand, and six defects shipped in a day from
    /// exactly that duplication. The branch lives once now, in
    /// `backend_tasks::tasks_for`, and the two arms are the two implementations
    /// of `backend_tasks::BackendTasks`.
    ///
    /// So the single equality becomes four, and together they assert strictly
    /// more than it did:
    ///
    ///  1. `real_send_list` is the delegation and nothing else -- no branch of
    ///     its own, nothing hoisted above the call, and the session it was
    ///     handed is the session that goes in.
    ///  2. `tasks_for` is exactly one `selected()` gate over the two
    ///     implementations. This is the only place the choice is made, for
    ///     all four Sends operations.
    ///  3. The CLI implementation is exactly one `bw send list`, in this
    ///     window's job, for the active account, with the session the value
    ///     was constructed with.
    ///  4. The built-in implementation is exactly one call to the REST
    ///     client, and it cannot reach a `bw` because it does not name one.
    ///
    /// Each is a whole-body equality for the reason the one it replaces
    /// records: a needle pins the SPELLING of an identifier and says nothing
    /// about what it is bound to, and one inserted `let session = "";` above
    /// a pinned line was measured to leave every needle word-perfect while
    /// production set `BW_SESSION=""` on every `bw send list`.
    ///
    /// **Comments are blanked first**, so this pins the code and not the
    /// prose around it.
    ///
    /// **It is not the only guard, and deliberately.** An equality still only
    /// says the text is what it was; it cannot say what that text DOES.
    /// [`the_real_fetch_runs_bw_send_list_in_a_job_with_the_session_it_was_given`]
    /// says that, by running the production function itself.
    #[test]
    fn the_delegated_fetch_is_a_real_bw_send_list_for_the_active_account() {
        // 1. The worker: the delegation and nothing else.
        assert_eq!(
            squashed(&sanitized(&body_of(concat!("real_send_", "list"), "    "))),
            squashed(
                "session: &str, ) -> Result<Vec<crate::send::SendSummary>, \
                 crate::send::SendError> { super::backend_tasks::tasks_for(Some(session)).send_list()"
            ),
            "`real_send_list` is no longer exactly the delegation to the chosen backend with \
             the session it was handed. A branch written back into this function is a fifth \
             copy of the decision this refactor exists to hold in one place; a `let session = \
             ..` above the call is the measured defect that retired the needle-shaped pin \
             this equality replaced"
        );

        // 2. The gate: one `selected()` read, and the whole of the choice.
        assert_eq!(
            squashed(&sanitized(&body_in(&backend_tasks_module(), "tasks_for", "    "))),
            squashed(
                "session: Option<&str>) -> Box<dyn BackendTasks + '_> { if \
                 crate::backend_policy::selected() == \
                 crate::backend_policy::VaultBackendChoice::DirectRest { return \
                 Box::new(DirectRestTasks); } Box::new(CliTasks { session })"
            ),
            "`tasks_for` is no longer exactly one `selected()` gate over the two \
             implementations. Either a `bw serve` account can now be sent down the REST arm, \
             or a REST account can reach `bw` -- and this is the ONE place either could \
             happen for any of the four Sends operations"
        );

        // 3. The CLI implementation.
        assert_eq!(
            squashed(&sanitized(&body_in(
                &tasks_impl("impl BackendTasks for CliTasks<'_>"),
                "send_list",
                "        ",
            ))),
            squashed(&format!(
                "&self) -> Result<Vec<crate::send::SendSummary>, crate::send::SendError> {{ \
                 let data_dir = Self::data_{}(); crate::send::cli_send_{}(Self::job(), \
                 data_dir.as_deref(), self.session())",
                "dir", "list",
            )),
            "the CLI Sends fetch is no longer exactly one `bw send list`, in this window's \
             job, for the active account, with the session the value was constructed with"
        );

        // 4. The built-in implementation, which names no `bw` at all.
        assert_eq!(
            squashed(&sanitized(&body_in(
                &tasks_impl("impl BackendTasks for DirectRestTasks"),
                "send_list",
                "        ",
            ))),
            squashed(
                "&self) -> Result<Vec<crate::send::SendSummary>, crate::send::SendError> { \
                 crate::rest::send::list_on_active_account()"
            ),
            "the built-in Sends fetch is no longer exactly one call to the REST client"
        );

        assert_eq!(
            production().matches(concat!("crate::send::cli_send_", "list(")).count(),
            1,
            "`cli_send_list` is called somewhere other than the CLI implementation of \
             `BackendTasks` -- and every other caller is unproven ground for which thread it \
             runs on and which backend the account is on"
        );
    }

    /// **The receive is four equalities**, on
    /// [`the_delegated_fetch_is_a_real_bw_send_list_for_the_active_account`]'s
    /// terms and for its reasons.
    ///
    /// The three properties the single equality this replaces held are all
    /// still held, and each is now held by a smaller, more specific string:
    ///
    ///  1. **A `DirectRest` account never reaches the CLI arm.** It is not a
    ///     `return` inside a branch any more; the two arms are two types, and
    ///     the built-in one does not name `cli_send_receive` at all.
    ///  2. **The `bw serve` arm is textually what it was.** The CLI
    ///     implementation's body is the old CLI half, word for word, less the
    ///     `active_data_dir()` call that moved to `Self::data_dir()`.
    ///  3. **Neither arm is handed anything of the account's.** A receive is
    ///     addressed by a link; the link is the credential. `real_send_receive`
    ///     passes `None` for the session and that is pinned here, so a
    ///     credential brought into either arm changes one of these strings.
    #[test]
    fn the_delegated_receive_reads_the_link_on_the_backend_the_policy_chose() {
        assert_eq!(
            squashed(&sanitized(&body_of(concat!("real_send_", "receive"), "    "))),
            squashed(
                "link: &str) -> RecordImportReport { \
                 super::backend_tasks::tasks_for(None).send_receive(link)"
            ),
            "`real_send_receive` is no longer exactly the delegation to the chosen backend \
             with NO session. Anything at all added, removed or rebound here fails -- \
             including a credential brought in, which a receive has no use for on either \
             backend"
        );

        assert_eq!(
            squashed(&sanitized(&body_in(
                &tasks_impl("impl BackendTasks for CliTasks<'_>"),
                "send_receive",
                "        ",
            ))),
            squashed(&format!(
                "&self, link: &str) -> RecordImportReport {{ let data_dir = Self::data_{}(); \
                 match crate::send::cli_send_{}(Self::job(), data_dir.as_deref(), link, None) \
                 {{ Ok(body) => RecordImportReport::Read(Box::new( \
                 crate::record::payload::read_json(&body), )), Err( error @ \
                 (crate::send::SendError::NoVerifiedCli(_) | \
                 crate::send::SendError::SpawnFailed(_)), ) => \
                 RecordImportReport::Failed(format!( \" \", \
                 crate::vault_window::send_ui::receive_needs_the_cli(), error.user_message() \
                 )), Err(error) => RecordImportReport::Failed(error.user_message().to_string()), }}",
                "dir", "receive",
            )),
            "the CLI receive is no longer exactly one `bw send receive`, in this window's \
             job, for the active account, with the link and no session"
        );

        assert_eq!(
            squashed(&sanitized(&body_in(
                &tasks_impl("impl BackendTasks for DirectRestTasks"),
                "send_receive",
                "        ",
            ))),
            squashed(&format!(
                "&self, link: &str) -> RecordImportReport {{ match crate::rest::send::{}(link, \
                 None) {{ Ok(body) => RecordImportReport::Read(Box::new( \
                 crate::record::payload::read_json(&body), )), Err(error) => \
                 RecordImportReport::Failed(error.user_message().to_string()), }}",
                concat!("receive_on_active_", "account"),
            )),
            "the built-in receive is no longer exactly one link read against the REST client"
        );

        // The two arms are reached from nowhere else. A second caller of
        // either is unproven ground for which backend it runs on -- and for
        // the CLI one, for which thread.
        assert_eq!(
            production().matches(concat!("crate::send::cli_send_", "receive(")).count(),
            1,
            "`cli_send_receive` is called somewhere other than the CLI implementation of \
             `BackendTasks`"
        );
        assert_eq!(
            production()
                .matches(concat!("crate::rest::send::receive_on_active_", "account("))
                .count(),
            1,
            "`receive_on_active_account` is called somewhere other than the built-in \
             implementation of `BackendTasks`"
        );
    }

    /// **The Sends worker asks `tasks_for` ONCE and then branches on what the
    /// ROW wanted** -- on
    /// [`the_delegated_fetch_is_a_real_bw_send_list_for_the_active_account`]'s
    /// terms and for its reasons.
    ///
    /// This is the property that makes another operation free:
    /// `the_backend_is_chosen_in_exactly_one_place` counts `tasks_for(`, and a
    /// verb that asked again would be one more -- a second reading of the
    /// backend, which is the shape all six of this window's original defects
    /// had. A branch on `backend_policy::selected()` written in here fails
    /// this equality and that census at once.
    ///
    /// **It used to pin a switch as well**, a link turned off and on through
    /// the built-in client and refused in words by the CLI. Revoke deletes
    /// now, on the Sent screen and on a record's SHARING card alike, and the
    /// switch went with everything that reached it.
    #[test]
    fn the_sends_worker_reads_the_backend_once_and_branches_on_the_rows_verb() {
        assert_eq!(
            squashed(&sanitized(&body_of(concat!("real_send_", "delete"), "    "))),
            squashed(
                "id: &str, name: &str, session: &str, op: SendRowOp, ) -> SendDeleteReport { \
                 let tasks = super::backend_tasks::tasks_for(Some(session)); match op { \
                 SendRowOp::Delete => tasks.send_delete(id, name), SendRowOp::Extend => \
                 tasks.send_extend(id, name), }"
            ),
            "the Sends worker is no longer one backend choice followed by a branch on what \
             the row asked for. A second `tasks_for` here is a second reading of the backend \
             between the frame and the thread, and an account switch happens in that gap"
        );
        // Nothing in production reaches for the switch any more, on either
        // side of the trait.
        assert!(
            !production().contains(concat!("send_set_", "disabled")),
            "a switch is back on the Sends backend, and nothing on screen asks for one"
        );
    }

    /// **Extend is one worker verb and one door on each backend**, on
    /// [`the_sends_worker_reads_the_backend_once_and_branches_on_the_rows_verb`]'s
    /// terms: equalities over the two implementations, and a census of the
    /// two doors.
    ///
    ///  1. **The CLI arm is one `cli_send_extend`**, in this window's job, for
    ///     the active account, with the session and the real clock -- and a
    ///     report of what it asked for, confirmed or not.
    ///  2. **The built-in arm is one call to the REST client**, with the same
    ///     clock and the same two reports.
    ///  3. **Each door has exactly one caller.** `cli_send_extend` blocks for
    ///     two children; a second caller is unproven ground for which thread
    ///     it runs on. The seal that keeps `real_send_delete` off the frame
    ///     thread holds the worker, and this holds the doors to the worker.
    #[test]
    fn extend_is_one_worker_verb_and_one_door_on_each_backend() {
        assert_eq!(
            squashed(&sanitized(&body_in(
                &tasks_impl("impl BackendTasks for CliTasks<'_>"),
                "send_extend",
                "        ",
            ))),
            squashed(&format!(
                "&self, id: &str, name: &str) -> SendDeleteReport {{ let data_dir = \
                 Self::data_dir(); match crate::send::{}( Self::job(), data_dir.as_deref(), \
                 self.session(), id, &crate::send::SystemClock, ) {{ Ok(()) => \
                 SendDeleteReport::Extended {{ name: name.to_string() }}, Err(error) => \
                 SendDeleteReport::ExtendFailed {{ name: name.to_string(), error }}, }}",
                concat!("cli_send_", "extend"),
            )),
            "the CLI Extend is no longer exactly one `bw send get` and `bw send edit` pair, in \
             this window's job, for the active account, reporting what it asked for"
        );
        assert_eq!(
            squashed(&sanitized(&body_in(
                &tasks_impl("impl BackendTasks for DirectRestTasks"),
                "send_extend",
                "        ",
            ))),
            squashed(&format!(
                "&self, id: &str, name: &str) -> SendDeleteReport {{ match \
                 crate::rest::send::{}(id, &crate::send::SystemClock) {{ Ok(()) => \
                 SendDeleteReport::Extended {{ name: name.to_string() }}, Err(error) => \
                 SendDeleteReport::ExtendFailed {{ name: name.to_string(), error }}, }}",
                concat!("extend_on_active_", "account"),
            )),
            "the built-in Extend is no longer exactly one call to the REST client"
        );
        for door in [
            concat!("crate::send::cli_send_", "extend("),
            concat!("crate::rest::send::extend_on_active_", "account("),
        ] {
            assert_eq!(
                production().matches(door).count(),
                1,
                "{door} is called somewhere other than its implementation of `BackendTasks`"
            );
        }
    }

    /// **`receive_needs_the_cli()` survives for the CLI and is unreachable for
    /// the built-in client.**
    ///
    /// The sentence itself does not move -- a user on `bw serve` is not
    /// affected by this at all, and
    /// [`the_receive_sentence_says_what_is_missing_without_condemning_what_is_not`]
    /// still holds its wording. What is asserted here is where it can be
    /// produced from.
    ///
    /// **The cut is a type boundary now, not a `split_once` on the first
    /// statement of the second arm.** The two arms were two halves of one
    /// function body and had to be separated by finding a line inside one of
    /// them; they are two `impl` blocks now, so the slice cannot land in the
    /// wrong place. The control -- that the sentence IS still produced on the
    /// CLI side -- is kept exactly as it was, because a slice that found
    /// nothing would otherwise report both halves as satisfied.
    #[test]
    fn the_cli_sentence_survives_for_the_cli_and_is_gone_for_the_built_in_client() {
        let cli = sanitized(&tasks_impl("impl BackendTasks for CliTasks<'_>"));
        let direct = sanitized(&tasks_impl("impl BackendTasks for DirectRestTasks"));

        // **The control.** The sentence is produced in the CLI half, so the
        // absence below is a statement about live code and not about a needle
        // that matches nothing anywhere.
        assert!(
            cli.contains("receive_needs_the_cli"),
            "control: the `bw serve` implementation no longer names receive_needs_the_cli at \
             all, so the assertion below is searching text it could never have found"
        );
        assert!(
            !direct.contains("receive_needs_the_cli"),
            "the built-in client can reach the sentence that tells a user to install \
             Bitwarden's command-line tool. It does not need one: it reads the link itself"
        );
        // And the built-in implementation reaches no `bw` at all -- the
        // sentence is the symptom, the spawn is the thing.
        assert!(
            !direct.contains(concat!("cli_send_", "")),
            "the built-in implementation of `BackendTasks` names a `bw send` entry point"
        );
        assert!(
            cli.contains(concat!("cli_send_", "receive")),
            "control: the `bw serve` implementation no longer spawns a `bw send receive`"
        );
    }

    /// **The backend is chosen in exactly one place, and these are all the
    /// places that can ask.**
    ///
    /// `backend_tasks::tasks_for` is the only way to obtain a `BackendTasks`,
    /// so this census over the whole crate's production is what makes the
    /// "one swap point" claim checkable rather than asserted. Seven mentions
    /// in `mod.rs`: the definition, and the six workers -- the Sends list,
    /// create, revoke and receive, the vault export, and the Sync button.
    /// Nowhere else at all, and in particular not in the frame closure, where
    /// four of the six would block the eframe thread on a `bw` child for up
    /// to sixty seconds.
    ///
    /// An EIGHTH mention is either a seventh caller, which is unproven ground
    /// for which thread it runs on and which backend it reaches, or a second
    /// definition. A seventh OPERATION is meant to be added to the trait,
    /// where both implementations must answer it or the crate does not
    /// compile -- not by asking here again.
    #[test]
    fn the_backend_is_chosen_in_exactly_one_place() {
        let files = crate_sources();
        assert!(
            files.len() > 30,
            "control: the crate walk found only {} source files, which is not this crate",
            files.len()
        );
        let needle = concat!("tasks_", "for(");
        let seen: Vec<(&str, usize)> = files
            .iter()
            .map(|(path, text)| {
                (path.as_str(), sanitized(&production_region(text)).matches(needle).count())
            })
            .filter(|(_, n)| *n > 0)
            .collect();
        assert_eq!(
            seen,
            vec![("vault_window/mod.rs", 7)],
            "{needle:?} is written in the crate's production at {seen:?}, not the one \
             definition plus the six workers that are the whole of how a `BackendTasks` can \
             be obtained. A seventh caller is one of this window's backend-sensitive \
             actions on unproven ground -- which thread it runs on, and which backend it \
             reaches"
        );

        // **And the window READS the choice exactly once**, which is the
        // half the census above cannot see. `tasks_for` being the only route
        // to a `BackendTasks` says nothing about a SEVENTH action written
        // next month with its own `if selected() == DirectRest` -- which is
        // exactly the shape all six of these had, and exactly how six defects
        // shipped in a day. So the read itself is counted, over every file
        // this window is made of: once, in `tasks_for`, and nowhere else.
        //
        // Deliberately scoped to `vault_window/`. `main.rs` legitimately
        // reads the choice several times -- it is the process that PUBLISHES
        // it -- and folding those into this number would make it a total that
        // drifts for reasons this test has no opinion about.
        let read = concat!("backend_policy::selected", "()");
        let reads: Vec<(&str, usize)> = files
            .iter()
            .filter(|(path, _)| path.starts_with("vault_window/"))
            .map(|(path, text)| {
                (path.as_str(), sanitized(&production_region(text)).matches(read).count())
            })
            .filter(|(_, n)| *n > 0)
            .collect();
        assert_eq!(
            reads,
            vec![("vault_window/mod.rs", 1)],
            "this window reads {read:?} at {reads:?}, not once in `tasks_for`. A second read \
             is a seventh hand-branch -- the shape all six of these actions had, and the one \
             that put an `os error 2` on every Sends screen, export and Sync of an account \
             with no `bw.exe` on it"
        );

        // And the module exports nothing but the trait and the gate. A
        // `pub(super) fn blocking_send_list()` added inside it would keep the
        // count above unchanged and hand the frame closure a `bw` child back.
        let module = sanitized(&backend_tasks_module());
        let exports: Vec<String> = module
            .split_whitespace()
            .filter(|t| t.starts_with("pub"))
            .map(str::to_string)
            .collect();
        assert_eq!(
            exports,
            vec!["pub(super)".to_string(), "pub(super)".to_string()],
            "`mod backend_tasks` exports {exports:?}, not exactly the trait and the gate. \
             Everything else in that module is a blocking `bw` child or the value that \
             holds the vault session, and neither is anybody else's to name"
        );
    }

    /// **The real fetch runs `bw send list`, in this window's job, with the
    /// session it was given.**
    ///
    /// The behavioural half, and the one that makes the pointer -> child leg
    /// of this feature something other than an assertion about text.
    /// `frame_promptness` substitutes `VaultFrameEnv::send_list`, so no test
    /// that drives a frame can see past the pointer; everything below it was
    /// held by source pins alone. This calls the production function ITSELF,
    /// with `job_object`'s spawn probe armed, and reads back what ARRIVED at
    /// `spawn_in_job`. There is no stand-in and no forwarder to be wrong --
    /// `real_send_list` is `pub(super)` for exactly this, and what replaces
    /// the privacy it gave up is spelled out at its definition.
    ///
    /// Three properties, each of which was a real defect or a real hazard:
    ///
    ///  1. **The session reaches the child's environment.** `bw send list` is
    ///     authenticated; a child that inherits no `BW_SESSION`, or an empty
    ///     one, answers `Locked`. The token compared against is the one this
    ///     test passed IN, so a body that substitutes its own constant, or
    ///     empties the parameter, fails here rather than being spelled right.
    ///  2. **The child is in this window's job.** Compared by ADDRESS against
    ///     `sends_job`, so "some job" is not enough: an orphaned `bw send`
    ///     holds the vault key in an environment block that any same-user
    ///     process can read with `PROCESS_VM_READ`.
    ///  3. **The token is in none of argv.** A process's argument vector is
    ///     readable machine-wide by far cheaper means than that.
    ///
    /// **No child is started.** The probe refuses every spawn before
    /// `CreateProcess` and `list_sends` maps the refusal through its ordinary
    /// failure path.
    #[test]
    fn the_real_fetch_runs_bw_send_list_in_a_job_with_the_session_it_was_given() {
        // A token this test owns, ending in `=` because a real `bw` session
        // token is base64 and does: a mutation that trims, splits or
        // percent-decodes the parameter would leave a token without one
        // untouched and pass a test that used one.
        const TOKEN: &str = "fetch-test-session-token/9+x=";

        // `real_send_list` picks its backend from process-wide state, and a
        // `DirectRest` another test has installed would start no child at
        // all. Every test that installs one holds this lock and clears it.
        let _env = crate::backend_policy::fixtures::hold_the_env_lock();

        // The verified CLI path `bw_job_command_in` refuses without. It has
        // to be a file that EXISTS, because `bw_command_in` refuses one that
        // is gone. The slot is process-wide and first-wins, so this is the
        // same empty file `bw_path`'s tests plant (its `fixture_exe`), one of
        // which asserts that this path is the one recorded. Nothing is
        // executed: the probe below refuses every spawn before
        // `CreateProcess`.
        let exe = std::env::temp_dir().join("deskwarden-test-first-bw.exe");
        if !exe.exists() {
            std::fs::write(&exe, b"").expect("a writable temp directory");
        }
        crate::bw_path::remember_verified_bw_exe(exe);

        let expected_job = crate::vault_window::send_fetch_thread::sends_job().map(|j| std::ptr::from_ref(j) as usize);
        assert!(
            expected_job.is_some(),
            "control: this window could not create a job object at all, so the job assertion \
             below would be satisfied by a jobless spawn"
        );

        let probe = crate::job_object::spawn_probe::SpawnProbe::arm();
        let refused = crate::vault_window::send_fetch_thread::real_send_list(TOKEN);
        // Plain strings, deliberately: what this test is about is what the
        // CHILD would have been given, not the recorder's own shape.
        // one-off test table; an alias would only be read here
        #[allow(clippy::type_complexity)]
        let attempts: Vec<(Option<usize>, Vec<String>, Vec<(String, Option<String>)>)> = probe
            .attempts()
            .into_iter()
            .map(|a| {
                (
                    a.job,
                    a.args.iter().map(|s| s.to_string_lossy().into_owned()).collect(),
                    a.envs
                        .iter()
                        .map(|(k, v)| {
                            (
                                k.to_string_lossy().into_owned(),
                                v.as_ref().map(|v| v.to_string_lossy().into_owned()),
                            )
                        })
                        .collect(),
                )
            })
            .collect();
        drop(probe);

        assert!(
            refused.is_err(),
            "the probe refused the only spawn this read may make, yet it answered {refused:?} \
             -- so a child was started by a route the probe cannot see"
        );
        // **This is a non-vacuity control, NOT a spawn-count control**, and
        // reading it as one would be a mistake. The probe is thread-local
        // and armed on THIS thread, so a spawn issued from a thread
        // `real_send_list` started is not recorded here and this count does
        // not go up. What refuses a second, off-thread `bw` on this path is
        // the whole-body equality in
        // `the_delegated_fetch_is_a_real_bw_send_list_for_the_active_account`,
        // which admits no statement this body does not already have. All
        // this line says is that the one spawn it CAN see happened, so the
        // three assertions below are about something.
        assert_eq!(
            attempts.len(),
            1,
            "the real fetch did not reach the one spawn exactly once, so every assertion below \
             is about nothing: {attempts:?}"
        );
        let (job, args, envs) = attempts.into_iter().next().expect("just counted one");

        assert_eq!(
            args,
            vec!["send".to_string(), "list".to_string()],
            "control: `real_send_list` did not spawn a `bw send list`, so this test is \
             measuring some other command"
        );
        assert_eq!(
            envs.iter()
                .filter(|(k, _)| k == "BW_SESSION")
                .map(|(_, v)| v.clone())
                .collect::<Vec<_>>(),
            vec![Some(TOKEN.to_string())],
            "`BW_SESSION` did not arrive at the child set exactly once to the session \
             `real_send_list` was handed, so a real `bw send list` answers `locked`. The \
             overlay that arrived was {envs:?}"
        );
        assert_eq!(
            job, expected_job,
            "the `bw send list` child was not placed in this window's `KillOnCloseJob`. Its \
             environment block carries the token that unlocks the whole vault, and on Windows \
             an environment block is readable by any same-user process holding \
             `PROCESS_VM_READ | PROCESS_QUERY_INFORMATION` -- no elevation. Without the job, \
             an app that dies mid-fetch leaves that child, and that token, alive"
        );
        for arg in &args {
            assert!(
                !arg.contains(TOKEN),
                "the session token is in argv, where every other process on the machine can \
                 read it: {arg}"
            );
        }
    }

    /// **The blocking fetch has exactly one call site in the whole crate.**
    ///
    /// The count just above is over `include_str!("mod.rs")`, and so is every
    /// other containment assertion in this module. A blocking `bw send list`
    /// written in any SIBLING file is invisible to all of them. Measured on
    /// `0eeb749`, adding to `send_ui`'s own production
    ///
    /// ```ignore
    /// pub fn prefetch_now() -> Result<Vec<SendSummary>, SendError> {
    ///     let data_dir = crate::bw_path::active_data_dir();
    ///     let runner = crate::send::CliSendRunner::new(None, data_dir.as_deref());
    ///     crate::send::list_sends(&runner)
    /// }
    /// ```
    ///
    /// plus `let _ = send_ui::prefetch_now();` in the frame closure gave
    /// 2059 lib + 217 bin, 0 failed. Same "third position nobody counted"
    /// shape as the two before it, moved one file over.
    ///
    /// So the count is taken over the crate: every `.rs` file under `src`,
    /// discovered by walking the directory rather than from a list that a new
    /// file would not be on, cut to its production region, minus `send.rs`
    /// where these two are defined and legitimately used. The expected answer
    /// is a *list of call sites*, so deleting the real one fails as loudly as
    /// adding a second.
    #[test]
    fn the_blocking_fetch_has_exactly_one_call_site_in_the_whole_crate() {
        let files = crate_sources();

        // Controls: the walk really walked, and it walked the two files whose
        // presence and absence the assertion below depends on.
        assert!(
            files.len() > 30,
            "control: the crate walk found only {} source files, which is not this crate",
            files.len()
        );
        assert!(
            files.iter().any(|(p, _)| p == "vault_window/mod.rs"),
            "control: the walk never reached `vault_window/mod.rs`, so the one real call site \
             would not be counted and the expectation below could be met by finding nothing"
        );
        assert!(
            files.iter().any(|(p, _)| p == "send.rs"),
            "control: the walk never reached `send.rs`, so excluding it excludes nothing"
        );

        // Bare names, not `crate::send::`-qualified ones: `use
        // crate::send::list_sends;` and a bare call is precisely the spelling
        // the seal's doc comment names as the remaining way round privacy.
        //
        // And not the bare name ALONE either. Measured on `4446e9a`, writing
        // in `send_ui`'s production
        //
        // ```ignore
        // use crate::send::{list_sends as fetch_now, CliSendRunner as Runner};
        // fetch_now(&Runner::new(None, d.as_deref()))
        // ```
        //
        // and calling it from the frame closure gave 2061 lib + 217 bin, 0
        // failed: neither `list_sends(` nor `CliSendRunner::new(` appeared
        // anywhere in the crate. A needle is a pin on a *spelling*, and `use
        // .. as` renames the spelling. So each file's own `use` items are
        // read first and every local name they bind to these two is counted
        // as well -- see `local_names_of`.
        // **Both constructors, not just the one production uses today.** When
        // the pinned call moved from `CliSendRunner::new` to
        // `CliSendRunner::with_session` this list moved with it, and `::new`
        // stopped being counted anywhere in the crate -- so a second, jobless,
        // sessionless runner written on a non-list path was invisible again.
        // The expectation is therefore per-item: `with_session` has exactly
        // one site and `::new` has none, and either a new site or a deleted
        // one fails.
        // **The pinned name moved, because the TYPE stopped being nameable.**
        // `CliSendRunner` and both of its constructors are private to
        // `crate::send` now, so `crate::send::CliSendRunner::with_session(`
        // written in any other file is an `E0603` before this test runs, and
        // so is every alias, `type`, `use` and re-export of it. The one
        // production route out of `send.rs` is `cli_send_list`, and that is
        // what is counted here. The three rows below it are kept as
        // CONTROLS: they must be empty, and if privacy were ever widened back
        // a site would show up in one of them rather than silently in none.
        for (item, expected) in [
            (concat!("cli_send_", "list"), vec!["vault_window/mod.rs"]),
            (concat!("list_", "sends"), Vec::new()),
            (concat!("CliSendRunner::", "with_session"), Vec::new()),
            (concat!("CliSendRunner::", "new"), Vec::new()),
        ] {
            let sites: Vec<&str> = files
                .iter()
                .filter(|(path, _)| path != "send.rs")
                .flat_map(|(path, text)| {
                    let region = production_region(text);
                    let count: usize = local_names_of(&region, item)
                        .iter()
                        .map(|name| region.matches(&format!("{name}(")).count())
                        .sum();
                    std::iter::repeat_n(path.as_str(), count)
                })
                .collect();
            let needle = format!("{item}(");
            assert_eq!(
                sites, expected,
                "{needle:?} is called from {sites:?} in the crate's production code. The one \
                 permitted site is `real_send_list`, inside `mod send_fetch_thread`, whose \
                 caller is proven to be a background thread. Every other site is an up-to-sixty\
                 -second `bw send list` on whatever thread reaches it -- and the eframe thread \
                 reaches every `pub` function in this module"
            );
        }

        // `use` is module-scoped, so `local_names_of` sees a rename only in
        // the file that wrote it. The one way a rename crosses a file is a
        // re-export, so no file but `send.rs` may re-export either name.
        for (path, text) in files.iter().filter(|(path, _)| path != "send.rs") {
            // **`cli_send_list` is on this list.** It was not: when the
            // pinned primary needle moved to `cli_send_list` the call-site
            // rows moved with it and this loop did not, so the ONE name that
            // carries a real `bw` child out of `crate::send` was the one name
            // a `pub use` could rename past `local_names_of`. Not exploitable
            // on its own -- the crate-wide mention equality above counts the
            // token wherever it is written, `pub use` included -- but it is
            // the same drift that produced this round's finding, so the list
            // is kept in step with the rows above.
            for item in [
                concat!("cli_send_", "list"),
                concat!("list_", "sends"),
                concat!("CliSendRunner", ""),
            ] {
                for use_item in use_items(&production_region(text)) {
                    assert!(
                        !(use_item.starts_with("pub use") && use_item.contains(item)),
                        "{path} re-exports {item:?} ({use_item:?}). A re-export carries the \
                         blocking fetch, and any rename of it, into files whose own `use` items \
                         say nothing about it -- which is past every count above"
                    );
                }
            }
        }
    }

    /// **Every mention of `bw_serve::run_bw_sync` in the crate is one of the
    /// three pinned ones.**
    ///
    /// The Sends screen must start no further `bw sync`. That property had a
    /// guard already -- a four-token map over `spawn_sync`, `env.sync`,
    /// `spawn_vault_sync` and `VaultFrameEnv` -- and it guards the
    /// **pointer**, not what the pointer points at. Measured on `2c51b90`,
    /// this in the frame closure:
    ///
    /// ```ignore
    /// if on_sends && session_token.len() > 100_000 {
    ///     let tx = sync_tx.clone();
    ///     let tok = session_token.to_string();
    ///     std::thread::spawn(move || { let _ = tx.send(bw_serve::run_bw_sync(&tok)); });
    /// }
    /// ```
    ///
    /// SURVIVED at 2111 lib / 217 bin / 0 failed / 0 warnings: an unbounded
    /// per-frame stream of `bw sync` children on the Sends screen. It reaches
    /// no seam the behavioural
    /// [`super::frame_promptness::visiting_the_sends_screen_starts_no_further_bw_sync`]
    /// substitutes, so that test cannot see it, and it spells none of the
    /// four map tokens.
    ///
    /// **The real fix is a visibility change in `bw_serve.rs`**, and it is
    /// not available from these three files. `run_bw_sync` is `pub` in
    /// `crate::bw_serve`, so any file may name it. Narrowing it the way
    /// `send.rs`'s `CliSendRunner` was narrowed by this commit -- private to
    /// `crate::bw_serve`, with one narrow `pub` entry point per legitimate
    /// caller -- would make every one of these mutants an `E0603`. That is
    /// recorded as READY TO LAND and is deliberately not attempted here:
    /// `bw_serve.rs` is being edited concurrently.
    ///
    /// So this is a **text rule and it is honestly labelled as one**. What it
    /// does buy over the four-token map:
    ///
    ///  * It counts the token, not `run_bw_sync(`, so
    ///    `let f = bw_serve::run_bw_sync;` and a later `f(&tok)` is counted
    ///    at the `let`. A pin on the call spelling is not.
    ///  * It reads every file under `src` through [`crate_sources`], so a
    ///    forwarder written in `send_ui.rs` (which is where the previous
    ///    generation of this hole lived) is a second site in a second file.
    ///  * `use .. as` renames are followed through [`local_names_of`], and a
    ///    `pub use` of the name is refused outright.
    ///
    /// What it does NOT buy: a differently-named `pub fn` in `bw_serve.rs`
    /// itself that spawns its own `bw sync`. Nothing in these three files can
    /// see that; only `bw_serve.rs`'s own surface can.
    #[test]
    fn every_bw_sync_call_site_in_the_crate_is_one_of_the_three_pinned_ones() {
        let files = crate_sources();
        assert!(
            files.iter().any(|(p, _)| p == "bw_serve.rs"),
            "control: the walk never reached `bw_serve.rs`, so excluding it excludes nothing"
        );
        assert!(
            files.iter().any(|(p, _)| p == "main.rs"),
            "control: the walk never reached `main.rs`, so the two legitimate sites would not \
             be counted and the expectation below could be met by finding nothing"
        );

        let item = concat!("run_bw_", "sync");
        // Word-boundary occurrences of `name`, so a mention that is not a
        // call -- `let f = bw_serve::run_bw_sync;`, a `fn` pointer in a
        // struct literal, a `const` -- is counted too. `matches` alone would
        // also count `run_bw_sync_twice`, which is why the boundaries are
        // checked explicitly.
        fn mentions(region: &str, name: &str) -> usize {
            region
                .match_indices(name)
                .filter(|(at, _)| {
                    let before = region[..*at].chars().next_back();
                    let after = region[at + name.len()..].chars().next();
                    !matches!(before, Some(c) if c.is_alphanumeric() || c == '_')
                        && !matches!(after, Some(c) if c.is_alphanumeric() || c == '_')
                })
                .count()
        }

        let sites: Vec<&str> = files
            .iter()
            .filter(|(path, _)| path != "bw_serve.rs")
            .flat_map(|(path, text)| {
                let region = production_region(text);
                let count: usize = local_names_of(&region, item)
                    .iter()
                    .map(|name| mentions(&region, name))
                    .sum();
                std::iter::repeat_n(path.as_str(), count)
            })
            .collect();

        assert_eq!(
            sites,
            vec!["main.rs", "main.rs", "vault_window/mod.rs"],
            "`run_bw_sync` is mentioned from {sites:?} in the crate's production code. The three \
             permitted mentions are `main.rs`'s two backend-op sites and `spawn_vault_sync` in \
             `vault_window/mod.rs`, which is the ONE thing `VaultFrameEnv::sync` points at. A \
             fourth mention anywhere is a `bw sync` child on a path the four-token pointer map \
             does not cover -- and written in the frame closure it is one child PER FRAME"
        );

        for (path, text) in files.iter().filter(|(path, _)| path != "bw_serve.rs") {
            for use_item in use_items(&production_region(text)) {
                assert!(
                    !(use_item.starts_with("pub use") && use_item.contains(item)),
                    "{path} re-exports {item:?} ({use_item:?}). A re-export carries the sync \
                     spawn, and any rename of it, into files whose own `use` items say nothing \
                     about it -- which is past the count above"
                );
            }
        }
    }

    /// Every way `item` can be *spelled as a call* inside one production
    /// region, given that region's own `use` items.
    ///
    /// `item` is `head` or `head::method`. The answer always contains `item`
    /// itself, plus one entry for each of:
    ///
    /// * `use ..::head as ALIAS;` (in a braced group or not) -> `ALIAS[::method]`
    /// * `use crate::send as M;` / `use super::send as M;` -> `M::item`
    ///
    /// **This is alias resolution, not a longer list of needles.** A needle
    /// is a pin on a spelling and `use .. as` exists to change the spelling;
    /// see the measurement in the caller. It is still only as wide as one
    /// file, because Rust `use` is module-scoped -- which is why the caller
    /// also refuses a `pub use` of either name outside `send.rs`, closing the
    /// re-export hop that would otherwise carry an alias across files.
    ///
    /// **The real fix is not here.** It is to narrow `list_sends`'s and
    /// `CliSendRunner`'s visibility in `send.rs` so that `vault_window`
    /// cannot name them outside `mod send_fetch_thread` at all, at which
    /// point every spelling above is an `E0603` and no scan is needed.
    /// `send.rs` was held by another change this round and could not be
    /// touched; this stands in until it can.
    fn local_names_of(region: &str, item: &str) -> Vec<String> {
        let (head, method) = match item.split_once("::") {
            Some((h, m)) => (h, format!("::{m}")),
            None => (item, String::new()),
        };
        let mut names = vec![item.to_string()];
        for use_item in use_items(region) {
            // `use ..::head as ALIAS`
            for (at, _) in use_item.match_indices(head) {
                let before = use_item[..at].chars().next_back();
                if matches!(before, Some(c) if c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let rest = use_item[at + head.len()..].trim_start();
                if let Some(alias) = rest.strip_prefix("as ") {
                    let alias: String =
                        alias.trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    if !alias.is_empty() {
                        names.push(format!("{alias}{method}"));
                    }
                }
            }
            // `use crate::send as M;`
            for prefix in [concat!("crate::", "send"), concat!("super::", "send")] {
                if let Some(at) = use_item.find(prefix) {
                    let rest = use_item[at + prefix.len()..].trim_start();
                    if let Some(alias) = rest.strip_prefix("as ") {
                        let alias: String = alias
                            .trim_start()
                            .chars()
                            .take_while(|c| c.is_alphanumeric() || *c == '_')
                            .collect();
                        if !alias.is_empty() {
                            names.push(format!("{alias}::{item}"));
                        }
                    }
                }
            }
        }
        names.sort();
        names.dedup();
        names
    }

    /// Every `use` item in a production region, as the text from `use` to its
    /// terminating `;`, whitespace-squashed so `use crate::send::{\r\n    a as
    /// b,\r\n};` reads the same as the one-line spelling.
    fn use_items(region: &str) -> Vec<String> {
        let mut out = Vec::new();
        for (at, _) in region.match_indices("use ") {
            let before = region[..at].chars().next_back();
            if matches!(before, Some(c) if c.is_alphanumeric() || c == '_' || c == ':') {
                continue;
            }
            let rest = &region[at..];
            let end = rest.find(';').unwrap_or(rest.len());
            out.push(squashed(&rest[..end]));
        }
        out
    }

    /// The controls on [`local_names_of`]: it really does follow a rename.
    #[test]
    fn a_renaming_import_of_the_blocking_fetch_is_still_the_blocking_fetch() {
        let aliased = concat!(
            "use crate::send::{list_", "sends as fetch_now, CliSendRunner as Runner};\r\n",
            "fn go() { fetch_now(&Runner::new(None, None)) }\r\n"
        );
        let names = local_names_of(aliased, concat!("list_", "sends"));
        assert!(
            names.iter().any(|n| n == "fetch_now"),
            "the rename in {aliased:?} was not followed: {names:?}"
        );
        let runner = local_names_of(aliased, concat!("CliSendRunner::", "new"));
        assert!(
            runner.iter().any(|n| n == concat!("Runner::", "new")),
            "the type rename was not followed: {runner:?}"
        );

        // A module rename, and a multi-line braced group.
        let module_aliased = concat!(
            "use crate::",
            "send as s;\r\nfn go() { s::list_",
            "sends(&r) }\r\n"
        );
        let names = local_names_of(module_aliased, concat!("list_", "sends"));
        assert!(
            names.iter().any(|n| n == concat!("s::list_", "sends")),
            "the module rename was not followed: {names:?}"
        );

        // Control: with no `use` at all the answer is just the item, so the
        // caller's count over an ordinary file is not inflated.
        assert_eq!(
            local_names_of("fn go() {}\r\n", concat!("list_", "sends")),
            vec![concat!("list_", "sends").to_string()]
        );

        // Control: this is a real improvement over the plain needle. The
        // aliased text above contains neither banned spelling.
        assert_eq!(aliased.matches(concat!("list_", "sends(")).count(), 0);
        assert_eq!(aliased.matches(concat!("CliSendRunner::", "new(")).count(), 0);
    }

    /// The frame closure is what starts the fetch, exactly once, and it hands
    /// over the **current** generation. The tag is what `apply_answer` uses to
    /// drop a late answer; a spawn that carries a constant instead would make
    /// every answer look current.
    ///
    /// **The call now goes through `VaultFrameEnv`**, as the vault load and
    /// the sync already did, so that `frame_promptness` can DRIVE the Sends
    /// screen without running a real `bw send list` -- see that module's doc
    /// for why an undriveable arm was worth a seam. That turns one pin into
    /// three, because the indirection is one more place the wiring can be
    /// wrong: the frame calls the pointer, the pointer is bound from the env
    /// once, and the env's own field is the real spawner (held next door by
    /// `production_is_the_only_env_a_shipping_build_has`).
    #[test]
    fn the_frame_starts_the_fetch_once_and_tags_it_with_the_question_it_is_asking() {
        // Comments blanked, so no doc comment that SPELLS one of the three
        // needles below can stand in for the code that should carry it.
        let production = sanitized(&production());
        // Squashed on both sides, so this is a pin on the call and not on
        // where rustfmt chose to break its arguments.
        let spawn = squashed(concat!(
            "(spawn_send_",
            "list)( ui.ctx().clone(), send_tx.clone(), send_fetch.generation(), ",
            "session_token.clone(), );"
        ));
        // The `Zeroizing` the argument used to be wrapped in here is now the
        // type of `session_token` ITSELF -- `build_frame` wraps the bare
        // `String` it is handed on its first line, so the window's own copy is
        // wiped when the window closes instead of going back to the allocator
        // with the vault key still in it. So the clone above is already a
        // `Zeroizing<String>`, which `VaultFrameEnv::send_list`'s signature
        // requires, and the type checker holds what this needle used to.
        //
        // TWICE, and the second is the sibling copy. `spawn_vault_sync` takes
        // a bare `String` because `VaultFrameEnv::sync`'s `fn` pointer says
        // so, so it wraps on arrival the same way -- one wipe per Sync
        // instead of one more freed heap block holding the vault key per
        // Sync, for the life of the process.
        let wrapped = concat!("let session_token = zeroize::Zeroizing::new(session_", "token);");
        assert_eq!(
            production.matches(wrapped).count(),
            2,
            "{wrapped:?} is not in production exactly twice -- the window's copy of the vault \
             session is a bare `String` again, which goes back to the allocator with the token \
             still in it, readable by whatever allocates that block next"
        );
        assert_eq!(
            squashed(&production).matches(&spawn).count(),
            1,
            "{spawn:?} is not in production exactly once -- the Sends fetch is started from \
             nowhere, from more than one place, without the generation that lets a stale \
             answer be told from a current one, or without the window's own session, in \
             which case a real `bw send list` answers `locked`"
        );
        // The binding the call reads, exactly once. Without this the call
        // above could be reading a local shadowing `env.send_list` with
        // something else entirely.
        let bound = concat!("let spawn_send_", "list = env.send_", "list;");
        assert_eq!(
            production.matches(bound).count(),
            1,
            "{bound:?} appears in production {} times, not once -- the pointer the frame \
             calls is not the one the caller handed in",
            production.matches(bound).count()
        );
        // And the real spawner is named exactly once in production: in
        // `VaultFrameEnv::production`, which is the only constructor a
        // shipping build has. A second mention is a second way to reach the
        // `bw` spawn.
        let entry = concat!("send_fetch_thread::spawn_send_", "list");
        assert_eq!(
            production.matches(entry).count(),
            1,
            "{entry:?} appears in production {} times, not once",
            production.matches(entry).count()
        );
    }

    /// **The session wipe is where it has to be, not merely present twice.**
    ///
    /// What held this was the COUNT just above --
    /// `production.matches(wrapped).count() == 2` -- and a count says
    /// nothing about PLACEMENT. Plain deletion of `spawn_vault_sync`'s wrap
    /// is caught by it, so the count is not vacuous; RELOCATION is not.
    /// Measured on `c92c00c`, **M-A**: delete the wrap from
    /// `spawn_vault_sync` and add the byte-identical line to `run()`
    /// (wrapping there and passing `session_token.to_string()` into
    /// `build_frame`) gave 2101 lib / 217 bin / 0 failed / 0 warnings. The
    /// count was still exactly two. `spawn_vault_sync` then received a bare
    /// `String`, moved it into the sync thread and dropped it un-wiped --
    /// one freed heap block holding the vault-unlocking session per Sync,
    /// for the life of the process, which is verbatim the hazard the count
    /// claims to prevent.
    ///
    /// So the wrap is pinned by placement, as a whole-body EQUALITY -- the
    /// same shape as
    /// [`the_delegated_fetch_is_a_real_bw_send_list_for_the_active_account`]
    /// and
    /// [`spawn_send_list_only_hands_the_real_fetch_to_the_tested_spawner`],
    /// which the reviewer attacked and could not defeat. Any inserted
    /// statement, any rebinding, any reordering, any extra argument and any
    /// swapped callee changes the compared string; a wrap that moved to a
    /// caller leaves this body without one and fails here whatever the
    /// file-wide count says.
    ///
    /// **Comments are blanked first**, so this pins the code and not the six
    /// lines of prose the wrap carries above it.
    ///
    /// `body_of` with an EMPTY indent: this function is at column zero, so
    /// its terminator is `\r\n}\r\n`, and a terminator that is required to
    /// be found rather than defaulted is what stops the slice quietly
    /// becoming "the rest of the file".
    #[test]
    fn the_sync_thread_wipes_the_session_it_was_handed() {
        let expected = squashed(&format!(
            "tx: mpsc::Sender<Result<(), String>>, session_token: String) {{ \
             let session_token = zeroize::{}(session_token); \
             std::thread::spawn(move || {{ let _ = tx.send(sync_the_selected_{}\
             (&session_token)); }});",
            concat!("Zeroizing::", "new"),
            "backend",
        ));
        let actual = squashed(&sanitized(&body_of(concat!("spawn_vault_", "sync"), "")));
        assert_eq!(
            actual, expected,
            "`spawn_vault_sync` is no longer exactly `wrap the session, then run the \
             SELECTED backend's sync on a thread with it`. A wrap that moved to a CALLER leaves this function \
             taking a bare `String`, moving it into the thread and dropping it un-wiped -- \
             one freed heap block holding the vault-unlocking token per Sync, for the life \
             of the process -- while the count of that line in the file is unchanged"
        );
    }

    /// **Both Sync call sites hand over the window's own session, and
    /// nothing rebinds that session in between.**
    ///
    /// The behavioural half of the sync path is
    /// `frame_promptness::the_windows_own_session_is_what_reaches_the_bw_sync_child`,
    /// which drives a real frame and reads back what ARRIVED at the
    /// `VaultFrameEnv::sync` pointer -- at both call sites, the auto-sync on
    /// the first real frame and the status pill's own press. That is the
    /// primary hold and it is what kills **M-C** (`String::new()` for the
    /// argument at both sites, measured green at 2101 / 0 / 0 warnings,
    /// every `bw sync` then running with `BW_SESSION=""` against a vault
    /// that answers `Locked`).
    ///
    /// What is left for source to hold is the two things driving a frame
    /// cannot see. First, that there is no THIRD call site spelled some
    /// other way -- the harness observes the sites it reaches, not the ones
    /// it does not. Second, that `session_token` inside the closure is the
    /// binding `build_frame` wrapped on its first line and not a shadow: a
    /// `let session_token = String::new();` written between the two presses
    /// would leave both call sites word-perfect and both arguments empty,
    /// and the whole-body equality one test up cannot see into the closure.
    ///
    /// **A count of one SPELLING is not a count of the call sites.** Measured
    /// on `328996b`, writing in the frame closure right after
    /// `send_fetch.note_screen(on_sends);`
    ///
    /// ```ignore
    /// if on_sends {
    ///     let sync_now = spawn_sync;
    ///     sync_now(sync_tx.clone(), String::new());
    /// }
    /// ```
    ///
    /// gave 2108 / 0 failed / 0 warnings. A local `let` alias changes the
    /// spelling, so `(spawn_sync)(` was still written exactly twice and the
    /// `let session_token` needle was untouched; and the behavioural half
    /// missed it because `press_sync` never visits the Sends screen. That is
    /// an UNBOUNDED per-frame stream of `bw sync` children, each with
    /// `BW_SESSION=""`, for as long as the Sends screen is up.
    ///
    /// So what is counted now is the NAME, not the call: `spawn_sync` may be
    /// written in the closure exactly twice, and both of those are the two
    /// `(spawn_sync)(` sites already counted. A third site must either spell
    /// the name (fails here, whatever the syntax around it -- a `let`, a
    /// struct field, a `match` arm, a closure) or obtain the pointer some
    /// other way, which the crate-wide map below refuses.
    ///
    /// **Three, since the window's heartbeat.** The third site is
    /// `heartbeat_sync_due`'s, and it IS a `bw sync` under a per-frame `if`
    /// -- the exact shape the paragraph above calls an unbounded stream. It
    /// is counted here on purpose rather than routed round this pin, and
    /// what bounds it is not its spelling: it never fires while a sync is
    /// out, never within `HEARTBEAT_FOCUS_GAP` of the last attempt by any
    /// door, and never within `HEARTBEAT_AFTER_FAILURE` of a failed one.
    /// Those floors are pinned where they are decided, in
    /// `heartbeat_sync_due`'s own tests; and the multi-frame scenarios in
    /// this module still count exactly the syncs they expect with the
    /// heartbeat compiled in, which is the behavioural half of "not a
    /// stream".
    #[test]
    fn both_sync_call_sites_pass_the_windows_own_session() {
        let closure = squashed(&frame_closure());
        let call =
            squashed(concat!("(spawn_", "sync)(sync_tx.clone(), session_token.to_string());"));
        let opener = concat!("(spawn_", "sync)(");
        assert_eq!(
            closure.matches(&call).count(),
            4,
            "{call:?} is not written in the frame closure exactly four times. The Sync \
             call sites are the auto-sync on the window's first real frame, the window's \
             heartbeat, the status pill's press and the list's offline Retry, and each must \
             hand over the window's \
             own session: a `bw sync` started with an empty `BW_SESSION` is answered \
             `Locked` by a real vault"
        );
        assert_eq!(
            closure.matches(opener).count(),
            4,
            "{opener:?} is called from the frame closure {} times, not four -- there is a \
             Sync call site spelled some other way, and the frame harness observes only \
             the sites it reaches",
            closure.matches(opener).count()
        );
        let rebind = concat!("let session_", "token");
        assert_eq!(
            closure.matches(rebind).count(),
            0,
            "{rebind:?} appears inside the frame closure. The session the two Sync call \
             sites read is then whatever the nearest shadow bound, not the \
             `Zeroizing<String>` `build_frame` wrapped on its first line -- and both call \
             sites stay word-perfect while both arguments go empty"
        );

        // The NAME, not the call. Substring matching is deliberate: a
        // `spawn_sync2` or a `my_spawn_sync` contains this and is counted
        // too, which is the right answer -- a near-miss name binding the
        // same pointer is a call site.
        let name = concat!("spawn_", "sync");
        assert_eq!(
            closure.matches(name).count(),
            4,
            "{name:?} is NAMED in the frame closure {} times, not four. The four times it \
             may be named are the four `(spawn_sync)(` call sites counted just above; any \
             further mention -- `let sync_now = spawn_sync;`, a struct field, a `match` \
             arm, a closure that forwards to it -- is a third `bw sync` call site whose \
             spelling no literal count reaches, and one written under a per-frame `if` is \
             an unbounded stream of un-jobbed children",
            closure.matches(name).count()
        );

        // And the pointer cannot be obtained WITHOUT naming `spawn_sync`
        // either -- not by re-reading the field, not by taking the real
        // spawner directly, and not from another file. Every one of these is
        // a whole-crate map with a file on it, so a fourth file that starts
        // naming any of them fails here and says which file.
        //
        // `main.rs`'s three `spawn_sync` are the TRAY's own unrelated
        // `fn spawn_sync(..)` and its TWO calls; they are pinned, not
        // exempted, so they cannot grow either.
        //
        // It was two until the cache-first startup arm landed. A login that
        // restores an encrypted copy from disk reaches the tray without
        // waiting for `bw serve`, so the backend is started and reconciled
        // *behind* the arm rather than above it -- a second call, on a path
        // that has no session to hand the window because no window is open
        // on it.
        //
        // **It is four in `main.rs` since the `bw serve` sign-in moved into
        // the `--ui` child**, and the fourth is that move's whole mechanism.
        // A child that signs in stores its token and rings the daemon; the
        // daemon answers by starting the backend, and it does that through
        // this same spawner rather than a second one, because doing it
        // inline would block the loop that answers the tray for up to ~30 s
        // -- the exact freeze the child was moved out to remove. The count
        // moved with a reason; it is still exact, and a fifth still fails.
        //
        // **And four in `vault_window/mod.rs` since the window's heartbeat**
        // -- the binding and now THREE calls, the third being
        // `heartbeat_sync_due`'s. See the doc on this test for what bounds
        // it; the count moved with the same kind of reason as `main.rs`'s.
        //
        // **Five since the list's offline banner** (spec 3.1): its Retry is
        // the pill's own sync, called from the same closure, a fourth call.
        for (needle, expected) in [
            (
                concat!("spawn_", "sync"),
                vec![("main.rs", 4usize), ("vault_window/mod.rs", 5)],
            ),
            (concat!("env.", "sync"), vec![("vault_window/mod.rs", 1)]),
            (concat!("spawn_vault_", "sync"), vec![("vault_window/mod.rs", 2)]),
            (
                concat!("VaultFrame", "Env"),
                // **Five in `mod.rs`, not four**, and the fifth is a
                // PARAMETER: `build_frame` forwards to
                // `build_frame_with_search`, so the type is written on both
                // signatures. A forwarded parameter cannot read the pointer
                // out of the env -- only `env.sync` does that, and it is
                // pinned to one, one file down -- so this is still the count
                // of every place that could.
                //
                // **Three in `main.rs`.** Two of them are the daemon's, and
                // it went four -> three -> two as the daemon stopped drawing:
                // first the startup door, which built a vault frame in this
                // process and named the type to do it and now asks
                // `UiWindows` for a process instead, and then
                // `RealVaultOps::open_window`, whose in-daemon host came out
                // whole -- see `no_route_left_in_the_daemon_draws_a_vault_
                // window`. What is left on this side is the startup branch's
                // own frame and the rebuild the in-window lock runs.
                //
                // **The third is the `--ui` child's own, and it is on the
                // other side of the boundary this pin is drawn around.** A
                // direct-REST child that opens on a sign-in card hosts the
                // vault stage itself, through `app_window::run`, and builds
                // the frame for it -- so it names the type exactly as the
                // daemon's remaining three do. It is a `production()` like the
                // others, which is the only constructor there is; nothing here
                // reads `env.sync`, and that read is still pinned to one, one
                // file down. So this is a fourth place the pointer EXISTS and
                // not a fourth place it can be reached from, which is the
                // property this count stands for.
                vec![("main.rs", 3), ("vault_window/mod.rs", 5)],
            ),
        ] {
            let files = crate_sources();
            assert!(
                files.len() > 30,
                "control: the crate walk found only {} source files, which is not this crate",
                files.len()
            );
            let seen: Vec<(&str, usize)> = files
                .iter()
                .map(|(path, text)| {
                    (path.as_str(), sanitized(&production_region(text)).matches(needle).count())
                })
                .filter(|(_, n)| *n > 0)
                .collect();
            assert_eq!(
                seen, expected,
                "{needle:?} is written in the crate's production at {seen:?}, not \
                 {expected:?}. `VaultFrameEnv::sync` is a `fn` pointer to a real `bw sync` \
                 spawner, and these counts are every way there is to get hold of one: \
                 the binding and its two calls (`spawn_sync` in `mod.rs`), the one read of \
                 the field (`env.sync`), the real spawner's own definition and the one \
                 place `VaultFrameEnv::production` names it, and the type itself -- which \
                 no file but `mod.rs` and `main.rs`'s three constructions may name, so a \
                 sibling cannot even take an `env` to read the pointer out of"
            );
        }
    }

    /// **The blocking fetch cannot be reached from the frame closure.**
    ///
    /// The property is "the up-to-sixty-second `bw send list` never runs on
    /// the eframe thread", and it has now been defeated twice by hoisting the
    /// call to a position the pin of the day did not look at. The last one
    /// was the frame closure itself -- measured on `c14afb2`, adding
    /// `let _ = real_send_list();` above the spawn gave 2050 lib + 217 bin,
    /// 0 failed, because nothing counted `real_send_list`'s call sites and
    /// the single textual `list_sends` call was still where it had always
    /// been.
    ///
    /// The primary hold is now the compiler: `real_send_list` is private to
    /// `mod send_fetch_thread`, so that line does not build. What is left for
    /// source to hold is the two ways round a privacy boundary -- writing a
    /// *fresh* blocking call in the frame (`use crate::send::list_sends;` and
    /// a bare call), or widening the module's exports until the sealed fetch
    /// leaks out through a wrapper. So: every mention of either name lives in
    /// the block, and the block exports exactly the two spawners.
    #[test]
    fn every_mention_of_the_blocking_fetch_is_sealed_inside_the_spawning_module() {
        // **The region read is the whole crate, not `mod.rs` alone.**
        //
        // `production()` is `production_region_source(include_str!("mod.rs"))`
        // -- ONE FILE. `real_send_list` is `pub(super)` inside `mod
        // send_fetch_thread`, and `pub(super)` there means "visible in
        // `vault_window`" -- which is `vault_window::send_ui` and
        // `vault_window::item_list` every bit as much as it is `mod.rs`. The
        // commit that traded privacy away for the behavioural test argued
        // this seal was the stronger lock because it "also refuses a call
        // written in a SIBLING file, which `pub(super)` never permitted but
        // `pub(crate)` would have". Both halves were false, and the second
        // was measured. On `c92c00c`, writing in THIS file's production
        //
        // ```ignore
        // pub fn blocking_prefetch(session: &str)
        //     -> Result<Vec<SendSummary>, crate::send::SendError> {
        //     super::send_fetch_thread::real_send_list(session)
        // }
        // ```
        //
        // plus `let _ = send_ui::blocking_prefetch(&session_token);` in the
        // frame closure gave 2101 lib / 217 bin / 0 failed / 0 warnings. It
        // COMPILED, which is the proof that `pub(super)` admits the sibling
        // file; the frame line spelled none of the four needles below; and
        // nothing `pub` was added inside the block, so the export list was
        // unchanged too. A sixty-second blocking `bw send list` on the eframe
        // thread, past every guard in this module.
        //
        // So the counts are taken over every `.rs` file under `src`, walked
        // rather than listed so that a file added next month is read. Both
        // sides are `sanitized`, so a mention in another file's prose is not a
        // mention and cannot inflate the total past what the block can account
        // for.
        //
        // **`send.rs` is IN the walk, and pinned rather than excluded.** It
        // used to be subtracted, an exclusion copied verbatim from
        // `the_blocking_fetch_has_exactly_one_call_site_in_the_whole_crate`,
        // where it is right because `list_sends` and `CliSendRunner` are
        // DEFINED there. Copying it here turned a definition-site exemption
        // into a CALL-site exemption, and `send.rs` is the most natural file
        // in the crate in which to write the forwarder. Measured on
        // `328996b`, adding to `send.rs`'s production
        //
        // ```ignore
        // pub fn blocking_prefetch(session: &str)
        //     -> Result<Vec<SendSummary>, SendError> {
        //     list_sends(&CliSendRunner::with_session(None, None, session))
        // }
        // ```
        //
        // plus `let _ = crate::send::blocking_prefetch(&session_token);` in
        // the frame closure gave 2108 lib / 217 bin / 0 failed / 0 warnings,
        // and 2094 passed again with `--skip frame_promptness --skip
        // vault_window::tests`, so it was not a frame-harness accident. Both
        // needles that line spells live in the one file nothing looked at.
        //
        // The fix is not a wider exclusion but a NARROWER one: `send.rs` may
        // spell each needle exactly the number of times its definitions do,
        // and that number is asserted here rather than subtracted silently.
        // A forwarder written there spells `list_sends(` or
        // `CliSendRunner::with_session(` -- it cannot forward without naming
        // what it forwards to -- so its count moves and this fails.
        let files = crate_sources();
        assert!(
            files.len() > 30,
            "control: the crate walk found only {} source files, which is not this crate",
            files.len()
        );
        for required in ["vault_window/mod.rs", "ui/vault_window/send_ui.rs"] {
            assert!(
                files.iter().any(|(p, _)| p == required),
                "control: the crate walk never reached {required:?}, so a blocking fetch \
                 written there would be counted by nothing at all"
            );
        }
        assert!(
            files.iter().any(|(p, _)| p == "send.rs"),
            "control: the crate walk never reached `send.rs`, so the definition counts \
             pinned below are pinned on nothing"
        );
        let production: String = files
            .iter()
            .map(|(_, text)| production_region(text))
            .collect::<Vec<_>>()
            .join("\r\n");
        // **`send.rs` AND EVERY DESCENDANT OF `crate::send`.** The counts
        // below used to read the single path `"send.rs"`, and privacy does
        // not stop at a file: a descendant module lives in another file and
        // sees the private type, its private fields and the private
        // `list_invocation` alike. See [`send_module_files`] for the measured
        // survivor -- a new `src/send/inner.rs` building the runner by struct
        // literal -- and for why the discovery is a transitive, fail-by-
        // default closure rather than a second path string.
        let send_module = send_module_files(&files);
        assert!(
            send_module.contains(&"send.rs".to_string()),
            "control: the `crate::send` closure is {send_module:?}, which does not contain \
             `send.rs`, so the definition counts pinned below are pinned on nothing"
        );
        let send_rs = sanitized(&send_module_production(&files));
        let block = sanitized(&sealed_module());

        // Control: the slice is a slice, not the whole file. Without this the
        // containment assertions below are trivially true.
        assert!(
            block.len() > 200,
            "control: the sealed-module slice is only {} bytes, which is not a module's worth",
            block.len()
        );
        let frame_only = concat!("send_fetch.note_", "screen(on_sends);");
        assert!(
            !block.contains(frame_only),
            "control: the sealed-module slice contains the frame closure, so it is not a slice \
             of the module and every containment assertion here is vacuous"
        );

        // `send.rs` DEFINES two of the four, so it cannot be required to
        // spell them zero times -- but the definitions are all it may spell.
        // `pub fn list_sends<R: SendRunner>` is one mention of `list_sends`
        // and no call; `pub struct CliSendRunner`, `impl<'a> CliSendRunner<'a>`
        // and `impl SendRunner for CliSendRunner<'_>` name the type but never
        // `CliSendRunner::with_session`, which is spelled `fn with_session(`
        // inside the `impl`. So the allowance is one, and it is one for the
        // FIRST needle only.
        //
        // **The last two rows are not seal needles; they are `send.rs`'s
        // CONSTRUCTORS.** Measured on this commit's first draft, with only the
        // four needles pinned, writing in `send.rs`'s production
        //
        // ```ignore
        // pub fn warm_cache(session: &str) -> Result<(), SendError> {
        //     let runner = CliSendRunner::new(None, None);
        //     let _ = runner.run(&list_invocation(Some(session)))?;
        //     Ok(())
        // }
        // ```
        //
        // plus `let _ = crate::send::warm_cache(&session_token);` in the frame
        // closure gave `source_pins` 20 passed / 0 failed. It is the same
        // sixty-second blocking `bw send list` -- built from the OTHER
        // constructor and driven through `SendRunner::run` and the private
        // `list_invocation` directly, so it spells not one of the four needles
        // above nor `list_sends(`. The same shape written in a FOURTH file is
        // an `E0603`, refused by rustc: `list_invocation` is private to
        // `send.rs`, so this route exists in `send.rs` alone -- which is
        // exactly the file the old exclusion made invisible.
        //
        // So the type itself is counted. Every way there is to obtain a
        // `CliSendRunner` names it: `CliSendRunner::new`,
        // `CliSendRunner::with_session`, or the struct literal (whose fields
        // are private to this file, so nowhere else can write it). Three
        // mentions is `pub struct CliSendRunner`, `impl<'a> CliSendRunner<'a>`
        // and `impl SendRunner for CliSendRunner<'_>` -- the definitions, and
        // no construction at all.
        //
        // **Updated for the privacy wall.** `list_sends` and
        // `CliSendRunner::with_session` are no longer spelled outside
        // `send.rs` at all -- `mod.rs` calls `cli_send_list`, the one `pub`
        // route into a real `bw` child that module has -- so requiring them
        // to be "inside the block" would assert nothing: their crate-wide
        // total, less their `send.rs` definitions, is zero, and the `total >
        // 0` control below would be the thing that fired. They stay here as
        // COUNTS over `send.rs` alone, which is the half of this pin that
        // catches a second construction written in that file; `cli_send_list`
        // takes over as the seal needle.
        // **`cli_send_list` is sealed in a DIFFERENT block from the other
        // two, and that split is the structural change this pin records.**
        // The blocking call is the CLI implementation of
        // `backend_tasks::BackendTasks` -- the one module in which this window
        // chooses between `bw send` and the built-in client for all four
        // Sends operations -- while `real_send_list` and
        // `spawn_send_list_with`, which are the thread boundary and nothing
        // else, stayed in `mod send_fetch_thread`. Every needle is still
        // confined to exactly ONE named module, which is the whole of what
        // this test ever asserted; the fourth column says which.
        let tasks = sanitized(&backend_tasks_module());
        assert!(
            tasks.len() > 200,
            "control: the `mod backend_tasks` slice is only {} bytes, which is not a module's \
             worth",
            tasks.len()
        );
        for (needle, defined_in_send_rs, is_seal_needle, in_backend_tasks) in [
            (concat!("cli_send_", "list"), 1usize, true, true),
            (concat!("real_send_", "list"), 0, true, false),
            (concat!("spawn_send_list_", "with"), 0, true, false),
            (concat!("list_", "sends"), 2, false, false),
            // **Both of these moved by one when `cli_send_delete` landed**,
            // and the move is the deliberate decision this comment records
            // rather than a number that drifted: `cli_send_delete`'s body
            // hands a `CliSendRunner::with_session(job, data_dir, session)`
            // to the generic revoke, which is one more `CliSendRunner` and one more
            // `CliSendRunner::with_session` than the file had. Five is now
            // `pub struct CliSendRunner`, `impl<'a> CliSendRunner<'a>`,
            // `impl SendRunner for CliSendRunner<'_>` and the two entry
            // points -- the definitions and the two pinned constructions, and
            // no third.
            // **Both of these moved by one AGAIN when `cli_send_create`
            // landed**, on step 4's terms: its body hands a
            // `CliSendRunner::with_session(job, data_dir, session)` to the
            // generic create, which is one more `CliSendRunner` and one more
            // `CliSendRunner::with_session` than the file had. Six is now
            // `pub struct CliSendRunner`, `impl<'a> CliSendRunner<'a>`,
            // `impl SendRunner for CliSendRunner<'_>` and the THREE entry
            // points -- the definitions and the three pinned constructions,
            // and no fourth.
            // **And AGAIN when `cli_send_extend` landed**, on step 4's terms
            // exactly: an Extend is authenticated at both of its halves, so
            // its body hands a `CliSendRunner::with_session(job, data_dir,
            // session)` to the generic extend -- one more of each. Eight is
            // now the three definitions and the FIVE entry points, and no
            // sixth; `CliSendRunner::new` below does not move.
            (concat!("CliSendRunner", "::with_session"), 4, false, false),
            // **Moved by one AGAIN when `cli_send_receive` landed**, and this
            // time on the OTHER constructor, which is the whole of what makes
            // the move worth recording rather than a number that drifted: a
            // receive is anonymous -- the link is the credential -- so
            // `cli_send_receive` builds `CliSendRunner::new(job, data_dir)`
            // and hands the child no `BW_SESSION` at all. Seven is now
            // `pub struct CliSendRunner`, `impl<'a> CliSendRunner<'a>`,
            // `impl SendRunner for CliSendRunner<'_>` and the FOUR entry
            // points, and no fifth.
            (concat!("CliSendRunner", ""), 8, false, false),
            // **One, and it was zero until the receive landed.** This row used
            // to be the whole of what refused the measured `warm_cache`
            // survivor -- a blocking `bw send list` built from the constructor
            // nothing in production used. It is not zero any more, so it no
            // longer refuses that shape by itself; what refuses it now is that
            // this row and the `CliSendRunner` row above must BOTH hold, and
            // the survivor spelled one more of each than the file accounts
            // for. The single production use is `cli_send_receive`'s, and a
            // second one is a second sessionless blocking child.
            (concat!("CliSendRunner", "::new"), 1, false, false),
            // The revoke's two, on the same terms as `list_sends` and
            // `list_invocation` above. `delete_send` is its definition plus
            // the one call in `cli_send_delete`; `delete_invocation` is its
            // definition plus the one use in `delete_send`. A third mention
            // of either is a second blocking `bw send delete` written inside
            // the privacy boundary, where the private runner and the private
            // `delete_invocation` are both still in scope.
            (concat!("delete_", "send"), 2, false, false),
            (concat!("delete_", "invocation"), 2, false, false),
            // **The bypass, counted.** `runner.run(&list_invocation(..))` is
            // a complete blocking `bw send list` that spells neither
            // `list_sends` nor `cli_send_list`; the author documented it for
            // the in-`send.rs` case and the measured `send/inner.rs` survivor
            // used exactly it, one file over. `list_invocation` is private to
            // `crate::send`, so this row and the closure above are together
            // the whole of what refuses a second use of it.
            (concat!("list_", "invocation"), 2, false, false),
            // **The create's two, on the same terms as the revoke's pair
            // above.** `create_send` is its definition plus the one call in
            // `cli_send_create`; `plan_to_invocation` is its definition plus
            // the one use in `create_send`. A third mention of either is a
            // second blocking `bw send create` written inside the privacy
            // boundary, where the private runner is still in scope -- and
            // `plan_to_invocation` is the create's exact counterpart of
            // `list_invocation`: `runner.run(&plan_to_invocation(..))` is a
            // whole blocking publish that spells neither `create_send` nor
            // `cli_send_create`.
            (concat!("create_", "send"), 2, false, false),
            (concat!("plan_to_", "invocation"), 2, false, false),
            // **The receive's three, on the same terms as the three families
            // above**, and they are counted HERE rather than sealed here: the
            // seal for the receive is
            // `vault_window::send_create_wiring::every_mention_of_the_blocking_receive_is_sealed_inside_its_own_module`,
            // which holds `mod send_receive_thread` the way this test holds
            // `mod send_fetch_thread`. What these rows add is the half that
            // seal cannot see, which is the half `send.rs` itself is the most
            // natural place to write: a SECOND blocking `bw send receive`
            // written inside the privacy boundary.
            //
            // `cli_send_receive` is its definition alone -- every call to it
            // is outside this module. `receive_send` is its definition plus
            // the one call in `cli_send_receive`. `receive_invocation` is its
            // definition plus the one use in `receive_send`, and it is the
            // receive's exact counterpart of `list_invocation`:
            // `runner.run(&receive_invocation(..))` is a whole blocking fetch
            // that spells neither of the other two -- and unlike
            // `list_invocation` this builder is `pub`, so the count is the
            // only thing standing between it and a second runner built beside
            // it.
            (concat!("cli_send_", "receive"), 1, false, false),
            (concat!("receive_", "send"), 2, false, false),
            (concat!("receive_", "invocation"), 2, false, false),
            // **The Extend's four, on the receive's terms.** `cli_send_extend`
            // is its definition alone; `extend_send` is its definition plus the
            // one call in `cli_send_extend`; `get_invocation` and
            // `edit_invocation` are each their definition plus the one use in
            // `extend_send`. Both builders are private, so a third mention of
            // either is a second blocking `bw send get` or `bw send edit`
            // written inside the privacy boundary -- and `edit_invocation` is
            // the one that carries a whole decrypted Send on its stdin.
            (concat!("cli_send_", "extend"), 1, false, false),
            (concat!("extend_", "send"), 2, false, false),
            (concat!("get_", "invocation"), 2, false, false),
            (concat!("edit_", "invocation"), 2, false, false),
        ] {
            assert_eq!(
                send_rs.matches(needle).count(),
                defined_in_send_rs,
                "the `crate::send` module ({send_module:?}) spells {needle:?} {} times, not the \
                 {defined_in_send_rs} its DEFINITIONS account for. The extra mention is a \
                 blocking `bw send list` written inside the privacy boundary -- in `send.rs` \
                 itself or in a DESCENDANT file, where the private runner, its private fields \
                 and the private `list_invocation` are all still in scope -- and a `pub fn` \
                 there is callable from the frame closure by a line that spells none of these \
                 needles at all",
                send_rs.matches(needle).count()
            );
            if !is_seal_needle {
                continue;
            }
            let total = production.matches(needle).count() - defined_in_send_rs;
            let (home, inside) = if in_backend_tasks {
                ("mod backend_tasks", tasks.matches(needle).count())
            } else {
                ("mod send_fetch_thread", block.matches(needle).count())
            };
            assert!(
                total > 0,
                "control: {needle:?} is not in production at all, so requiring it to be inside \
                 the sealed module asserts nothing"
            );
            assert_eq!(
                inside, total,
                "{needle:?} occurs {total} times in the CRATE's production (every file under \
                 `src`, less the {defined_in_send_rs} definition(s) in `send.rs`) but only \
                 {inside} of them are \
                 inside `{home}`. Every mention outside that block -- in \
                 `mod.rs` or in any sibling file, which `pub(super)` admits -- is a blocking \
                 `bw send list` reachable from the eframe frame closure, where it freezes the \
                 window -- titlebar included -- for up to sixty seconds"
            );
        }

        // The exports. A `pub(super) fn blocking_send_list()` added here that
        // merely forwards to the private fetch would keep every count above
        // unchanged and hand the frame closure the call back.
        //
        // **Read from EVERY `pub` in the block, not from `pub(super) fn `.**
        // The previous shape collected function headers only, and blacklisted
        // four wider spellings (`pub fn `, `pub(crate) `, `pub struct `,
        // `pub use `) -- none of which is a `pub(super)` non-`fn`. Measured on
        // `0eeb749`, adding
        //
        // ```ignore
        //     pub(super) const PREFETCH: fn() -> Result<..> = real_send_list;
        // ```
        //
        // to the block and `let _ = send_fetch_thread::PREFETCH();` to the
        // frame closure gave 2059 lib + 217 bin, 0 failed: the collected vec
        // was unchanged, every containment count above was unchanged (the
        // mention is inside the block, and the frame line names no needle),
        // and the eframe thread ran a sixty-second `bw send list`. A value
        // export needs no wrapper. So the list below is every `pub` token in
        // the block, whatever item it sits on, matched as whole lines.
        //
        // **The separator is any Rust whitespace, not a literal space.**
        // Measured on `4446e9a`: the previous filter required the character
        // after `pub` to be `(` or `' '`, and writing the same
        // function-pointer export with a TAB --
        //
        // ```ignore
        // \tpub\tconst PREFETCH: fn() -> Result<..> = real_send_list;
        // ```
        //
        // -- plus `let _ = send_fetch_thread::PREFETCH();` in the frame
        // closure gave 2061 lib + 217 bin, 0 failed. One space swapped for
        // one tab resurrected the exact previous-round survivor. `pub\r\nfn`
        // and `pub/*x*/fn` are the same hole. Comments are blanked by
        // `sanitized` first, which turns the third into whitespace too.
        let block = sanitized(&block);
        let block = block.as_str();
        let exported: Vec<String> = block
            .match_indices("pub")
            .filter(|(at, _)| {
                let before = block[..*at].chars().next_back();
                let after = block[at + "pub".len()..].chars().next();
                // A visibility keyword on a word boundary -- `pub(` or `pub`
                // followed by ANY whitespace -- and not the middle of
                // "published" in prose.
                !matches!(before, Some(c) if c.is_alphanumeric() || c == '_')
                    && matches!(after, Some(c) if c == '(' || c.is_whitespace())
            })
            .map(|(at, _)| block[at..].lines().next().unwrap_or_default().trim_end().to_string())
            .collect();
        assert_eq!(
            exported,
            vec![
                concat!("pub(super) fn real_send_", "list("),
                concat!(
                    "pub(super) fn sends_", "job() -> ",
                    "Option<&'static crate::job_object::KillOnCloseJob> {"
                ),
                concat!("pub(super) fn spawn_send_", "list("),
                concat!("pub(super) fn spawn_send_list_", "with<F>("),
            ],
            "`mod send_fetch_thread` no longer declares exactly the two spawners, the fetch and the job, and nothing \
             else. Every `pub` in the block is listed here whatever item it is on: a \
             `pub(super) const`, `static`, `type`, `use`, `mod` or `trait` is as good a handle \
             on the blocking fetch as a `pub(super) fn` wrapper is, and a function-pointer \
             constant is one with no wrapper at all"
        );

        // A trait method's visibility is the *trait's*, not the impl's, so an
        // `impl super::SomeTrait for ()` written in here would carry
        // `real_send_list` out to the frame closure without the token `pub`
        // appearing anywhere for the scan above to see, and without adding a
        // mention of any needle outside the block. A macro defined here and
        // expanded there is the same hole. These two are named needles, said
        // plainly: what closes them is that the block has no reason to hold
        // either, so the assertion is cheap and the mutant is loud.
        //
        // **As tokens, not as `"impl "`.** `block.contains("impl ")` misses
        // `impl<T: Trait> Foo for X`, `impl\tTrait for ()` and `impl\r\nTrait`
        // -- three spellings of the same leak, and the reason the previous
        // shape's KILLED verdict was good for one spelling only. `impl` is a
        // keyword, so a word-boundary scan is exact: nothing else can be
        // spelled `impl` on both boundaries.
        for leak in ["impl", concat!("macro_", "rules!")] {
            let found = block.match_indices(leak).any(|(at, _)| {
                let before = block[..at].chars().next_back();
                let after = block[at + leak.len()..].chars().next();
                let starts = !matches!(before, Some(c) if c.is_alphanumeric() || c == '_');
                // `!` already ends `macro_rules!`; `impl` needs a boundary of
                // its own, and `<` (a generic impl) is one.
                let ends = leak.ends_with('!')
                    || !matches!(after, Some(c) if c.is_alphanumeric() || c == '_');
                starts && ends
            });
            assert!(
                !found,
                "`mod send_fetch_thread` contains the token {leak:?}. The module is two spawners \
                 and one private fetch; an impl or a macro here is a way to name the fetch from \
                 outside that the visibility scan above cannot see. A trait method's visibility \
                 is the trait's, not the impl's, so it carries no `pub` for that scan to find"
            );
        }
    }

    /// **`crate::send`'s public surface is exactly these items -- an
    /// equality, over the whole module including its descendants.**
    ///
    /// This is the shape the previous round designed and did not write. Its
    /// doc comment said so in as many words: the counts above are counts, so
    /// they are "one spelling away from a survivor", and "the shape that
    /// would end the argument is an EQUALITY over this module's whole public
    /// surface, the way `mod send_fetch_thread`'s export list is an
    /// equality." Then a survivor arrived that was not one spelling away but
    /// one FILE away -- see [`send_module_files`] -- and adding that file
    /// needed no counted spelling at all.
    ///
    /// The counts above now read the whole closure, which kills that mutant
    /// on `CliSendRunner` and on `list_invocation`. This test is the half
    /// that does not depend on guessing which token the next one will spell.
    /// **Every `pub` in `crate::send` is listed here**, at any nesting depth
    /// -- module items, struct fields, inherent methods, trait methods -- so
    /// that a new door out of the module fails whether it is written at
    /// column zero of `send.rs`, inside an `impl` on an already-`pub` type,
    /// or in a brand-new descendant file. `pub mod inner;` is a new entry.
    /// So is `pub fn warm`, wherever it is put. So is a `pub use`.
    ///
    /// The list is deliberately literal rather than summarised: what makes it
    /// a wall instead of a count is that ADDING anything fails, and a
    /// summary is a thing an addition can be made to fit.
    ///
    /// **What still gets past it, said plainly.** A door does not have to be
    /// `pub`. `list_sends` is `pub(crate)`, `real_send_list` is
    /// `pub(super)`, and a `pub(crate) fn` written in `send.rs` carries the
    /// blocking fetch to every file in the crate while spelling no `pub `
    /// this scan collects. That is not an open hole today, because such a
    /// function cannot reach a `bw` child without spelling one of the needles
    /// counted above -- `CliSendRunner`, `list_invocation` or `list_sends`
    /// -- inside the closure, where all three are pinned to their definition
    /// counts. The two halves are load-bearing together and neither is
    /// sufficient alone.
    #[test]
    fn the_public_surface_of_the_send_module_is_exactly_these_items() {
        let files = crate_sources();
        let send_module = send_module_files(&files);
        assert!(
            send_module.contains(&"send.rs".to_string()),
            "control: the `crate::send` closure is {send_module:?}, which does not contain \
             `send.rs`"
        );

        // Every line of the module's production whose first token is `pub`,
        // squashed so this pins the code and not the formatter. The region is
        // `production_region`, so a `pub fn` written in a doc comment is
        // blanked and is not a door -- and a `#[cfg(test)]` item is not one
        // either.
        let mut surface: Vec<String> = Vec::new();
        for file in &send_module {
            let text = files
                .iter()
                .find(|(p, _)| p == file)
                .map(|(_, t)| production_region(t))
                .unwrap_or_else(|| panic!("`src/{file}` is in the closure but not the walk"));
            for line in text.lines() {
                let line = line.trim();
                if line == "pub" || line.starts_with("pub ") || line.starts_with("pub(") {
                    surface.push(format!("{file}: {}", squashed(line)));
                }
            }
        }

        // Control: the scan really found the module's declarations. Without
        // it an empty `surface` would match an empty expectation and this
        // test would pass over a module that had been deleted.
        assert!(
            surface.len() > 30,
            "control: the `pub` scan over {send_module:?} found only {} items, which is not \
             this module -- the region cut or the line test is wrong, and an equality against \
             nothing is not an equality",
            surface.len()
        );

        let expected: Vec<String> = SEND_PUBLIC_SURFACE.iter().map(|s| s.to_string()).collect();
        assert_eq!(
            surface, expected,
            "`crate::send`'s public surface is not the pinned one. An ADDITION here is a new \
             door out of the module the frame closure can call -- `pub mod inner;`, a \
             `pub fn warm`, a `pub use`, a `pub fn` bolted onto an already-`pub` type's \
             `impl`, in `send.rs` or in any descendant file -- and behind that door sit the \
             private runner, its private fields and the private `list_invocation`, which \
             together are an up-to-sixty-second blocking `bw send list` on the eframe thread. \
             A DELETION here is a route the counts elsewhere in this module are still pinned \
             to. Either way this list is the deliberate decision, so change it deliberately"
        );
    }

    /// Every `pub` declaration in `crate::send`'s production, file by file,
    /// in source order. See
    /// [`the_public_surface_of_the_send_module_is_exactly_these_items`].
    const SEND_PUBLIC_SURFACE: &[&str] = &[
        // The model, handed on from `core/send_model.rs`, whose own items are
        // pinned at the end of this list.
        "send.rs: pub use deskwarden_core::send_model::{",
        "send.rs: pub struct SendInvocation {",
        "send.rs: pub fn args(&self) -> &[String] {",
        "send.rs: pub fn stdin_json_b64(&self) -> &str {",
        "send.rs: pub fn session_token(&self) -> Option<&str> {",
        "send.rs: pub fn plan_to_invocation(",
        // **Added by the record-import plan's task 7, deliberately.** It is a
        // `pub fn` where `list_invocation` and `delete_invocation` beside it
        // are private, and that difference is the whole of the decision: those
        // two each have a `pub` entry point that RUNS them, so the builder
        // itself never had to be reachable. The fetch path has no runner yet,
        // so the import surface being built on top of it needs the builder.
        // Nothing behind this door spawns anything -- building a
        // `SendInvocation` starts no process, and there is still no `pub`
        // implementation of `SendRunner` in this crate to hand one to.
        "send.rs: pub fn receive_invocation(url: &str, password: Option<&str>) -> SendInvocation {",
        "send.rs: pub struct RawOutput {",
        "send.rs: pub exit_code: Option<i32>,",
        "send.rs: pub stdout: String,",
        "send.rs: pub stderr: String,",
        "send.rs: pub fn classify_failure(exit_code: Option<i32>, stdout: &str, stderr: &str) -> SendError {",
        "send.rs: pub fn parse_created_send(stdout: &str) -> Result<CreatedSend, SendError> {",
        "send.rs: pub fn parse_send_list(stdout: &str) -> Result<Vec<SendSummary>, SendError> {",
        "send.rs: pub trait SendRunner {",
        "send.rs: pub fn create_send<R: SendRunner>(",
        "send.rs: pub(crate) fn list_sends<R: SendRunner>(runner: &R) -> Result<Vec<SendSummary>, SendError> {",
        "send.rs: pub fn delete_send<R: SendRunner>(runner: &R, id: &str) -> Result<(), SendError> {",
        "send.rs: pub const SEND_TIMEOUT: Duration = Duration::from_secs(60);",
        "send.rs: pub enum WaitDecision {",
        "send.rs: pub fn wait_decision(exited: bool, elapsed: Duration, cap: Duration) -> WaitDecision {",
        "send.rs: pub fn raw_output_from(exit_code: Option<i32>, stdout: &[u8], stderr: &[u8]) -> RawOutput {",
        "send.rs: pub fn cli_send_list(",
        // **Added by Sends step 4, deliberately.** `delete_send` is generic
        // over `SendRunner` and this crate has no `pub` implementation of
        // that trait, so a revoke wired from `vault_window` had a choice
        // between one new door here and making the runner nameable from
        // outside -- and the second is the wall itself. It is the exact
        // counterpart of the line above it and carries the same three
        // parameters plus the id.
        "send.rs: pub fn cli_send_delete(",
        // **Added by Sends step 5, deliberately**, and for the line above's
        // reason word for word: `create_send` is generic over `SendRunner`,
        // this crate has no `pub` implementation of that trait, and the only
        // alternative to one new door here was making the runner nameable
        // from outside -- which is the wall itself. It carries the same three
        // parameters the other two do, plus the plan and the clock.
        "send.rs: pub fn cli_send_create(",
        // **Added by the record import's wiring, deliberately, and it is the
        // only item that work adds to this wall.** `receive_send` -- the
        // generic half beside `create_send`, `list_sends` and `delete_send` --
        // is deliberately PRIVATE, so it is not on this list at all: nothing
        // outside `crate::send` needs to drive a receive against a substituted
        // runner, and this module's own tests are the ones that do. That left
        // exactly the choice the three rows above it record: one `pub` entry
        // point that builds the private runner itself, or making
        // `CliSendRunner` nameable from outside -- which is the wall itself.
        //
        // **It takes no session, and it is the only one of the four that does
        // not.** Fetching a Send is anonymous -- the link is the credential --
        // so this door builds its runner with `CliSendRunner::new` rather than
        // `with_session`, and `BW_SESSION`, which unlocks the whole vault, is
        // never handed to a child that has no use for it. That is why the
        // `CliSendRunner::new` row in the seal above moves from 0 to 1 with
        // this commit while `CliSendRunner::with_session` does not move at all.
        "send.rs: pub fn cli_send_receive(",
        // **Added by design 5b's Extend, deliberately**, for the four rows
        // above's reason word for word: `extend_send` needs a `SendRunner`,
        // there is no `pub` implementation of that trait in this crate, and
        // the only alternative to one new door was making the runner nameable
        // from outside -- which is the wall itself. It carries the session,
        // like the delete and unlike the receive: both of its children are
        // authenticated. Its one caller is sealed by
        // `extend_is_one_worker_verb_and_one_door_on_each_backend`.
        "send.rs: pub fn cli_send_extend(",
        // **Re-pinned by the nine-choice lifetime pass, and a widening of
        // nothing this wall guards.** The lifetime stopped being a `u32` of
        // hours -- a duration cannot say "3 months" without lying about how
        // long a month is, cannot say "the 14th of March" at all, and cannot
        // say "never" except as a sentinel wearing a duration's clothes -- so
        // it is an enum of the four shapes that answer is given in, with the
        // choices, the default, the wire sentinel, the picker's bound and the
        // two special labels beside it.
        //
        // Not one of these reaches a runner, an invocation or a child. They
        // are read by `validate_access`, by `deletion_date`'s arithmetic and
        // by the control that draws them; the enum's two `impl` methods below
        // are civil-date arithmetic and nothing else.
        "core/send_model.rs: pub enum SendLifetime {",
        "core/send_model.rs: pub const LIFETIME_CHOICES: [Option<SendLifetime>; 9] = [",
        "core/send_model.rs: pub const DEFAULT_LIFETIME: SendLifetime = SendLifetime::Hours(24 * 7);",
        "core/send_model.rs: pub const NEVER_DELETION_DATE: &str = \" \";",
        "core/send_model.rs: pub const MAX_PICKED_MONTHS: u32 = 12;",
        // Two limits and three sentences, private while the tests that read
        // them were in the same file.
        "core/send_model.rs: pub const LIFETIME_CHOICES_SENTENCE: &str =",
        "core/send_model.rs: pub const LIFETIME_DATE_PASSED: &str = \" \";",
        "core/send_model.rs: pub const LIFETIME_DATE_TOO_FAR: &str =",
        "core/send_model.rs: pub const MAX_NAME_LEN: usize = 200;",
        "core/send_model.rs: pub const MAX_TEXT_LEN: usize = 100_000;",
        "core/send_model.rs: pub struct SendPlan {",
        "core/send_model.rs: pub name: String,",
        "core/send_model.rs: pub text: Zeroizing<String>,",
        "core/send_model.rs: pub hidden: bool,",
        "core/send_model.rs: pub lifetime: SendLifetime,",
        "core/send_model.rs: pub password: Option<Zeroizing<String>>,",
        "core/send_model.rs: pub max_access_count: Option<u32>,",
        // Private in effect: what `SendInvocation`'s `Debug` prints in place of
        // a secret, a count of its bytes.
        "core/send_model.rs: pub struct Redacted(pub usize);",
        "core/send_model.rs: pub fn validate_plan(plan: &SendPlan, now: &dyn SendClock) -> Option<&'static str> {",
        // **Added by the design §5a Access block, deliberately, and it is the
        // second and last item that work adds to this wall.** It is
        // `validate_plan`'s own last three rules, split out so that
        // `record_ui`'s composer -- which has an Access block and no name or
        // body yet, because the record is re-resolved by id at submit time --
        // can run exactly the rules that apply to it. The two alternatives
        // were both worse and are written out on the function: restate the
        // three sentences in `record_ui`, or hand `validate_plan` an invented
        // name and body, which meant cloning a share password out of a
        // `Zeroizing` buffer on every frame that validated.
        //
        // It is not a door in the sense this list guards. It takes three
        // scalars and a `&str`, returns a `&'static str`, reaches no runner,
        // no invocation and no child, and `validate_plan` -- already on this
        // list, one line up -- is now written in terms of it.
        "core/send_model.rs: pub fn validate_access(",
        "core/send_model.rs: pub trait SendClock {",
        "core/send_model.rs: pub struct FixedClock(pub i64);",
        "core/send_model.rs: pub struct SystemClock;",
        // Re-pinned by `2026-08-30-sends-without-the-cli`, and a
        // widening of exactly nothing that this wall guards: it computes
        // a date string and reaches no runner, no invocation and no
        // child. It went from private to `pub(crate)` so that
        // `crate::rest::send` stamps the SAME instant in the SAME format
        // as the CLI path, rather than growing a second copy of the
        // arithmetic that the two backends could then disagree over.
        "core/send_model.rs: pub fn deletion_date(lifetime: SendLifetime, now: &dyn SendClock) -> String {",
        // The instant behind `deletion_date`, which the Send words file reads to say the day.
        "core/send_model.rs: pub fn deletion_instant(lifetime: SendLifetime, now: &dyn SendClock) -> Option<i64> {",
        // The enum's own two methods, and the window the calendar offers.
        // `on_local_day` is the single place a picked `(year, month, day)`
        // becomes an instant; `local_day` is the inverse, for a calendar that
        // has to open on the answer already in force; `pickable_window` is the
        // bound `validate_access` enforces, stated once so the control and the
        // validator cannot disagree. All three are integer arithmetic over a
        // clock and an offset that are both injected.
        "core/send_model.rs: pub fn on_local_day(year: i64, month: u32, day: u32, zone: &dyn LocalOffset) -> Self {",
        "core/send_model.rs: pub fn local_day(self, now: &dyn SendClock, zone: &dyn LocalOffset) -> Option<(i64, u32, u32)> {",
        "core/send_model.rs: pub fn pickable_window(",
        "core/send_model.rs: pub struct CreatedSend {",
        "core/send_model.rs: pub id: String,",
        "core/send_model.rs: pub name: String,",
        "core/send_model.rs: pub access_url: String,",
        "core/send_model.rs: pub deletion_date: String,",
        "core/send_model.rs: pub struct SendSummary {",
        "core/send_model.rs: pub id: String,",
        "core/send_model.rs: pub name: String,",
        "core/send_model.rs: pub access_url: String,",
        "core/send_model.rs: pub deletion_date: String,",
        "core/send_model.rs: pub is_file: bool,",
        // **The five fields and two functions the §5b/§5c states pass adds,
        // deliberately, and it is the whole of what that work adds to this
        // wall.**
        //
        // The five fields are the server's own answer, which this client
        // already received on every `bw send list` and every `GET /api/sends`
        // and then dropped on the floor. They are read by
        // `send_state` below them and by the row's subtitle, and not one of
        // them reaches a runner, an invocation or a child -- they are two
        // integers, two flags and a date string.
        //
        // **`has_password` is a `bool` where the wire carries a hash**, and
        // that is a narrowing rather than a widening: the server's `password`
        // field is a credential verifier, so the choice was between a new
        // `String` on a type whose `Debug` is hand-written precisely because
        // it already carries one secret, and the single bit the screen
        // actually draws. It is the bit.
        "core/send_model.rs: pub max_access_count: Option<u32>,",
        "core/send_model.rs: pub access_count: u32,",
        "core/send_model.rs: pub disabled: bool,",
        "core/send_model.rs: pub expiration_date: String,",
        "core/send_model.rs: pub has_password: bool,",
        // The derivation and its four answers. A pure function of a summary
        // and a clock, returning a fieldless enum: no runner, no invocation,
        // no child, and nothing behind the door but four comparisons. It is
        // `pub` rather than `pub(crate)` for the reason `lifetime_label`
        // above it is -- the screen that draws the pill is a different module
        // -- and it is in THIS module rather than in `send_ui` so that the
        // rule lives beside the fields it reads.
        "core/send_model.rs: pub enum SendState {",
        // **`is_live`, added with `Opened`, deliberately.** A `bool` read off
        // a fieldless enum: "does this link still answer" asked once, rather
        // than `== Waiting` in five places that would each have called an
        // opened link dead. No runner, no invocation, no child.
        "core/send_model.rs: pub fn is_live(self) -> bool {",
        "core/send_model.rs: pub fn send_state(send: &SendSummary, now: &dyn SendClock) -> SendState {",
        // **Moved here from `send_ui`, and the move is the point.** It was
        // the Sends screen's own date parser, and `send_state` needs the same
        // bytes read the same way against the same clock. Two parsers for one
        // wire format agree only by coincidence, which is the exact reason
        // `lifetime_label` is on this list a few rows up. `send_ui`
        // re-exports this one under its old name, so `record_ui` -- the only
        // caller outside that file -- is untouched.
        //
        // Integer arithmetic over a `&str` and one call to
        // `crate::local_time::days_from_civil`, which this file already made
        // for the other direction.
        "core/send_model.rs: pub fn parse_iso_utc_millis(text: &str) -> Option<i64> {",
        // Re-pinned deliberately. `ElidedAccessUrl` is a zero-sized `Debug`
        // stand-in and NOT a door out of the module in the sense this wall
        // guards: it carries no data, reaches no `bw` child, and its whole
        // behaviour is to write one sentence saying a URL was withheld. It
        // was widened from private to `pub(crate)` so the vault window's
        // `SendCreateReport` -- which holds a copy of an access URL and used
        // to derive `Debug` over it -- elides that URL through the same type,
        // rather than growing a second stand-in beside a second copy of the
        // "do not split on `#`" reasoning.
        "core/send_model.rs: pub struct ElidedAccessUrl;",
        "core/send_model.rs: pub enum SendError {",
        "core/send_model.rs: pub fn is_ambiguous(&self) -> bool {",
        // **Added by design 5b's Extend, deliberately, and none of the three
        // is a door in the sense this wall guards.** The period is a number.
        // `extend_dates` moves two date strings on a JSON object it is handed
        // and `extend_confirmed` reads one back; both are `pub(crate)` for
        // `deletion_date`'s reason, so `crate::rest::send` extends through the
        // same arithmetic as the CLI path rather than a second copy of it.
        // None reaches a runner, an invocation or a child -- the generic
        // `extend_send` beside them is private, like `receive_send`.
        "core/send_model.rs: pub const EXTEND_BY_DAYS: i64 = 7;",
        "core/send_model.rs: pub fn extend_dates(",
        "core/send_model.rs: pub fn extend_confirmed(answer: &serde_json::Value, asked: i64) -> bool {",
    ];

    /// **Nothing waits on the Sends channel from the frame's own thread.**
    ///
    /// The freeze has two ends. The fetch end is held by the seal above; this
    /// is the channel end, and it was held by a single literal `contains` of
    /// `send_rx.recv()`. Measured on `0eeb749`, replacing the drain with
    ///
    /// ```ignore
    /// if let Ok((tag, result)) = send_rx.recv_timeout(Duration::from_secs(60)) {
    /// ```
    ///
    /// gave 2059 lib + 217 bin, 0 failed -- the identical sixty-second freeze
    /// the banned spelling describes, under a name nobody had banned.
    /// `recv_deadline`, `send_rx.iter()`, `for .. in send_rx` and
    /// `into_iter()` were all unbanned too.
    ///
    /// Needles, said plainly. Two of them, and they are complementary: the
    /// blocking method names are banned outright in both files' production
    /// (so renaming the binding does not help), and every occurrence of the
    /// receiver itself must be followed by `try_recv` or by nothing at all
    /// (so an iterator over it, which has no `.recv` in its text, is caught
    /// as well).
    ///
    /// **And both of them were beaten, so the primary hold is now a type.**
    /// Measured on `4446e9a`: because `this_files_production()` cut this file
    /// at line 718, a `pub(super) struct RxHolder(Receiver<Answer>)` with
    /// `fn wait(&self) { self.0.recv().ok() }` written BELOW that cut -- still
    /// compiled production -- plus, in the frame closure,
    ///
    /// ```ignore
    /// let waiter = send_ui::RxHolder::new(send_rx);
    /// if let Some((tag, result)) = waiter.wait() { .. }
    /// ```
    ///
    /// gave 2061 lib + 217 bin, 0 failed: every `send_rx` token still passed
    /// the follow-character rule, `seen` was still 2, and the frame closure
    /// blocked on `recv()` for sixty seconds. Both ends of that are fixed --
    /// the region is no longer cut (see [`production_region`]) and, more to
    /// the point, `send_rx` is a `send_channel::SendListReceiver` now, which
    /// has no blocking drain to move anywhere. The needles below stay as the
    /// second line: they are what catches a *new* raw `mpsc::Receiver` being
    /// introduced beside the sealed one.
    #[test]
    fn the_sends_answer_is_never_waited_for_on_the_frames_own_thread() {
        // Sanitized on both sides: a `.recv()` written inside a doc comment
        // explaining why `.recv()` is banned is not a call, and a guard that
        // cannot survive its own explanation gets deleted.
        for (file, text) in
            [("mod.rs", sanitized(&production())), ("send_ui.rs", this_files_production())]
        {
            for banned in
                [concat!(".recv", "()"), concat!(".recv_", "timeout("), concat!(".recv_", "deadline(")]
            {
                assert!(
                    !text.contains(banned),
                    "{file}'s production contains {banned:?} -- something on the eframe thread \
                     waits for a channel instead of draining it with `try_recv`, which is the \
                     window freeze the whole off-thread fetch exists to prevent"
                );
            }
        }

        let production = sanitized(&production());
        let production = production.as_str();
        let name = concat!("send_", "rx");
        let mut seen = 0usize;
        for (at, _) in production.match_indices(name) {
            let before = production[..at].chars().next_back();
            if matches!(before, Some(c) if c.is_alphanumeric() || c == '_') {
                continue;
            }
            seen += 1;
            let after = &production[at + name.len()..];
            if after.starts_with('.') {
                assert!(
                    after.starts_with(concat!(".try_", "recv()")),
                    "the Sends receiver is used as {:?} -- the only non-blocking drain is \
                     `try_recv`, and everything else waits on the eframe thread",
                    after.chars().take(32).collect::<String>()
                );
            }
            let head = production[..at].trim_end();
            assert!(
                !head.ends_with(" in") && !head.ends_with('&'),
                "the Sends receiver is iterated ({:?}). A `for` over a receiver blocks on every \
                 step exactly as `recv()` does, and has no `.recv` in its text",
                head.chars().rev().take(24).collect::<String>().chars().rev().collect::<String>()
            );
        }
        // **Exactly two, and the second one is the drain, at the frame
        // closure's own indentation.**
        //
        // `>= 2` was a control against the channel being deleted; it is a
        // requirement now, because the last freeze left is one this file
        // cannot see any other way. Measured on this change before this
        // paragraph existed:
        //
        // ```ignore
        // let blocked = loop {
        //     if let Ok(v) = send_rx.try_recv() { break Some(v); }
        // };
        // ```
        //
        // gave 2068 lib + 217 bin, 0 failed. Every guard was satisfied --
        // `try_recv` is the only drain, the receiver has no blocking method,
        // nothing is aliased -- and the eframe thread spun until an answer
        // came, which is the same sixty seconds with the CPU pinned. A
        // non-blocking drain in a loop is a blocking drain.
        //
        // Needle, said plainly: two occurrences, and the drain is the exact
        // line, at exactly the closure's top-level indentation. A `loop`
        // wrapped round it indents it and adds a third mention. What beats
        // this is writing the loop *without* re-indenting; what catches that
        // is that nothing else in this file is written that way and rustfmt
        // does not produce it. The receiver's type is the primary hold; this
        // is the second line.
        assert_eq!(
            seen, 2,
            "{name:?} occurs {seen} times in production as its own token, not twice. It is \
             bound once and drained once; a third mention is the receiver being read from a \
             second place, and the shape that matters is a spin loop -- `try_recv` called \
             round and round on the eframe thread is a blocking wait with the CPU pinned"
        );
        let drain = concat!("\r\n        if let Ok((tag, result)) = send_rx.try_", "recv() {\r\n");
        assert_eq!(
            production.matches(drain).count(),
            1,
            "{drain:?} is not in production exactly once at the frame closure's top level. \
             Indented further, the drain is inside a conditional or a loop; the loop is the \
             freeze this whole design exists to prevent, spelled with the permitted method"
        );
    }

    /// The frame closure's whole text, from the `{` of
    /// `let vault_frame_fn = move |ui: &mut egui::Ui ..` to its matching `}`,
    /// sanitized.
    ///
    /// Sanitized, and the braces counted over the sanitized text, because a
    /// `{` inside a doc comment or a string would otherwise shift every depth
    /// below it -- and this file's comments are full of both.
    fn frame_closure() -> String {
        let production = sanitized(&production());
        let head = concat!("let vault_frame_fn = ", "move |ui: &mut egui::Ui");
        assert_eq!(
            production.matches(head).count(),
            1,
            "{head:?} is not in production exactly once -- the frame closure has been renamed \
             or duplicated, and every assertion taken over its body below is reading nothing"
        );
        let at = production.find(head).expect("counted just above");
        let rest = &production[at..];
        let open = rest.find('{').expect("the frame closure has no body");
        let b = rest.as_bytes();
        let mut depth = 0usize;
        let mut i = open;
        let end = loop {
            assert!(i < b.len(), "the frame closure's body is never closed");
            match b[i] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        break i + 1;
                    }
                }
                _ => {}
            }
            i += 1;
        };
        rest[open..end].to_string()
    }

    /// **The Sends drain sits at the closure's own statement level.**
    ///
    /// The property that the frame does not WAIT is no longer held here. It
    /// is held behaviourally, by running the real closure and timing it --
    /// see `frame_promptness::the_loaded_vault_returns_promptly` at the
    /// bottom of this file. What used to be here beside this assertion was a
    /// ban on `loop {` and a ten-word list of `std::sync::mpsc` vocabulary,
    /// and both were DELETED in the same commit that added the harness,
    /// because they were measured not to hold the property they claimed:
    ///
    ///  * **M-A** -- `let t = Instant::now(); while t.elapsed().as_secs() <
    ///    60 { std::hint::spin_loop(); }` at the closure's own statement
    ///    level. `while`, not `loop`; none of the ten words; drain still at
    ///    depth 1. Sixty seconds per frame and a core burnt.
    ///  * **M-I** -- a plain `fn settle_before_paint()` defined one line
    ///    ABOVE the closure and called from inside it. The scan has no reach
    ///    past the closure at all.
    ///  * **M-B**, **M-C**, **M-13** -- `Mutex::lock` on a mutex this thread
    ///    already holds, `JoinHandle::join` on a sixty-second thread, and
    ///    `stdin().lock().read_line(..)`. `lock`, `join` and `read_line` are
    ///    not `mpsc` vocabulary and were never on any list.
    ///
    /// All five were measured green at 2072 lib + 217 bin, 0 failed. The
    /// class of ways to make a frame wait is unbounded and text scanning
    /// cannot enumerate it, so the list was theatre and the maintenance cost
    /// of theatre is real. What survives here is the ONE thing the harness
    /// does not subsume, and it earns its place because **M-E** -- the drain
    /// moved to brace depth 2, i.e. wrapped in a `loop`/`while`/`if` -- was
    /// measured to die on it:
    ///
    ///  * The drain sits at **brace depth 1**, counted, not inferred from
    ///    leading spaces. **M-2** was a spin loop written without
    ///    re-indenting the drain; the indentation pin it beat held nothing,
    ///    because indentation is a convention and a mutation is not obliged
    ///    to follow it.
    ///
    /// A drain wrapped in a `loop` is also a frame that never returns, so
    /// the harness kills it too. This is the cheap, precise half, and it
    /// names the defect instead of reporting a stopwatch.
    #[test]
    fn the_sends_drain_is_at_the_closures_own_statement_level() {
        let closure = frame_closure();
        assert!(
            closure.len() > 50_000,
            "control: the frame closure slice is only {} bytes, so the assertions below are \
             reading a fragment",
            closure.len()
        );

        let drain = concat!("if let Ok((tag, result)) = send_rx.try_", "recv() {");
        assert_eq!(
            closure.matches(drain).count(),
            1,
            "{drain:?} is not in the frame closure exactly once"
        );
        let before = &closure[..closure.find(drain).expect("counted just above")];
        let depth = before.matches('{').count() as isize - before.matches('}').count() as isize;
        assert_eq!(
            depth, 1,
            "the Sends drain sits at brace depth {depth} inside the frame closure, not at the \
             closure's own statement level. Anything deeper is a `loop`, a `while` or an `if` \
             wrapped round it -- and a `try_recv` called round and round on the eframe thread \
             is a blocking wait with a core burnt as well. Indentation is not what is measured \
             here, precisely because a mutation is free to ignore it"
        );

    }

    /// **The Sends receiver has no blocking drain, by type.**
    ///
    /// This is the structural half of the test above, and the part that does
    /// not depend on any needle: the frame closure never holds an
    /// `mpsc::Receiver` for this channel at all. It holds a
    /// `send_channel::SendListReceiver`, whose only method is `try_recv` and
    /// whose wrapped receiver is private to `mod send_channel` -- a module
    /// with no descendants, so unlike a private field of `vault_window`
    /// itself, `vault_window::send_ui` cannot reach it either. Wrapping the
    /// value in a holder struct, in this file or any other, carries nothing
    /// to wait on; reaching past it is an `E0616`.
    ///
    /// What source has to hold is the shape of the boundary: that the channel
    /// really is built through it, and that the module does not grow a way
    /// out.
    #[test]
    fn the_sends_receiver_is_a_type_with_no_blocking_drain() {
        let production = sanitized(&production());
        let production = production.as_str();

        let build = concat!("send_channel::send_list_", "channel()");
        assert_eq!(
            production.matches(build).count(),
            1,
            "{build:?} is not in production exactly once -- the Sends channel is built somewhere \
             other than behind its sealing constructor, which means a raw `mpsc::Receiver` for \
             it exists for somebody to keep and block on"
        );

        // The module's block, sliced the way `sealed_module` slices the other
        // one, and every `pub` in it listed whatever item it sits on.
        let opener = concat!("mod send_", "channel {\r\n");
        assert_eq!(
            production.matches(opener).count(),
            1,
            "{opener:?} is not in production exactly once"
        );
        let start = production.find(opener).expect("counted just above");
        let rest = &production[start + opener.len()..];
        let end = rest.find("\r\n}\r\n").expect("`mod send_channel` has no column-zero close");
        let block = &rest[..end];
        assert!(block.len() > 200, "control: the slice is only {} bytes", block.len());

        let exported: Vec<String> = block
            .match_indices("pub")
            .filter(|(at, _)| {
                let before = block[..*at].chars().next_back();
                let after = block[at + "pub".len()..].chars().next();
                !matches!(before, Some(c) if c.is_alphanumeric() || c == '_')
                    && matches!(after, Some(c) if c == '(' || c.is_whitespace())
            })
            .map(|(at, _)| block[at..].lines().next().unwrap_or_default().trim_end().to_string())
            .collect();
        assert_eq!(
            exported,
            vec![
                concat!("pub(super) type SendList", "Answer ="),
                concat!("pub(super) struct SendList", "Receiver(mpsc::Receiver<SendListAnswer>);"),
                concat!("pub(super) fn try_", "recv(&self) -> Result<SendListAnswer, mpsc::TryRecvError> {"),
                concat!("pub(super) fn send_list_", "channel() -> (super::SendListSender, SendListReceiver) {"),
            ],
            "`mod send_channel` no longer exports exactly the answer type, the sealed receiver, \
             its one non-blocking drain and the constructor. Anything else here -- an \
             `into_inner`, a `pub(super)` field, a `Deref`, a `pub(super) use` of \
             `mpsc::Receiver` -- hands the raw receiver back out, and a raw receiver in the \
             frame closure is a sixty-second freeze one `.recv()` away"
        );
        // A trait impl carries methods out without a `pub` for the scan above
        // to see; `Deref<Target = mpsc::Receiver<_>>` would hand back every
        // blocking method at once.
        for leak in ["impl", concat!("macro_", "rules!")] {
            let found = block.match_indices(leak).any(|(at, _)| {
                let before = block[..at].chars().next_back();
                let after = block[at + leak.len()..].chars().next();
                !matches!(before, Some(c) if c.is_alphanumeric() || c == '_')
                    && (leak.ends_with('!')
                        || !matches!(after, Some(c) if c.is_alphanumeric() || c == '_'))
            });
            // The one permitted `impl` is the inherent block holding
            // `try_recv`, so this is a count and not an absence.
            if leak == "impl" {
                let opener = concat!("impl SendList", "Receiver {");
                assert_eq!(
                    block.matches("impl").count(),
                    1,
                    "`mod send_channel` has more than one `impl`. The only one permitted is \
                     {opener:?}; a trait impl here carries methods out with no `pub` to see"
                );
                assert!(block.contains(opener), "the inherent impl is not {opener:?}");
            } else {
                assert!(!found, "`mod send_channel` contains {leak:?}");
            }
        }
    }

    /// **The drain goes through `apply_answer`.** That function is where the
    /// late-answer rule and the `in_flight` clear are both tested; a drain
    /// that writes `send_fetch.result` itself is a drain that has neither.
    #[test]
    fn the_sends_drain_applies_the_answer_rather_than_storing_it_directly() {
        let production = production();
        let apply = concat!("send_fetch.apply_", "answer(tag, result)");
        assert_eq!(
            production.matches(apply).count(),
            1,
            "{apply:?} is not in production exactly once -- the Sends drain is not going \
             through the tested rule, so an answer from a visit the user has left can be \
             written in as though it were current"
        );
        let direct = concat!("send_fetch.result = ", "Some(");
        assert!(
            !production.contains(direct),
            "production writes {direct:?} directly, bypassing the generation check"
        );
    }

    /// Leaving the screen drops the list. This is the refetch policy, and it
    /// is an **absence** in the wrong shape: with it gone, every pure test in
    /// this file still passes and the only symptom is a Sends list that
    /// silently stops matching the server.
    ///
    /// **What changed, and why this pin is now thin.** It used to be an `if`
    /// in the frame closure, guarded by a predicate pinned once and an
    /// `invalidate();` that only had to exist *somewhere*. Measured on
    /// `c14afb2`, replacing the `if`'s body with a `log::trace!` and adding a
    /// semicolon to the unrelated notice-arm `invalidate()` gave 2050 lib +
    /// 217 bin, 0 failed: the refetch policy entirely deleted, green. The
    /// decision lives in `SendFetch::note_screen` now, where
    /// `leaving_the_sends_screen_and_returning_asks_the_server_again` and its
    /// three siblings run it for real. The frame's whole part is one call
    /// with one argument, so there is no body left to hollow out and nothing
    /// this pin has to describe except that the call is made, once, at the
    /// closure's top level, and made *before* the fetch gate reads the state
    /// it clears.
    #[test]
    fn leaving_the_sends_screen_invalidates_the_list() {
        let production = production();

        // The leading newline and eight spaces put this at the frame
        // closure's own top level -- the same indentation `if !show_sends {`
        // sits at. A call moved inside any conditional is indented further
        // and fails here, which matters because "invalidate only sometimes"
        // is exactly the mutation this file has already been beaten by.
        let call = concat!("\r\n        send_fetch.note_", "screen(on_sends);\r\n");
        assert_eq!(
            production.matches(call).count(),
            1,
            "{call:?} is not in production exactly once at the frame closure's top level -- the \
             Sends list is never refreshed, so a Send deleted or expired elsewhere keeps its \
             Copy link button forever"
        );

        // Ordering. The call above and the gate below both pass, in either
        // order, but only one order works: `note_screen` after the gate means
        // the frame the user returns on still sees the previous visit's
        // `Some(..)`, and the stale list is drawn with no refetch ever -- the
        // very defect the policy exists for.
        //
        // **The gate is `wants_fetch_now()` and no longer takes the screen**,
        // and the ordering this test is about is unchanged by that. Design 5d
        // gave the list two readers on the VAULT screen -- the `shared` pill
        // on every row and the read pane's `SHARING` card -- so a fetch gated
        // on the Sends screen is a pill that only appears after a detour
        // through a screen the user had no reason to visit.
        //
        // What that changes, and it is worth being plain about: leaving the
        // Sends screen invalidates, and the very next frame is on the vault
        // screen and refetches. That is one extra `bw send list` per exit --
        // and it is the right one, because the user may have just revoked
        // something, and the pills behind them have to stop claiming it can
        // be opened.
        //
        // The narrowing this comment used to record still stands where it
        // was made: `note_screen(on_sends)` above takes `on_sends` and not
        // `show_sends`, so `Shared with me` -- which reads a local file --
        // still does not invalidate a list it has no question about.
        let gate = concat!("send_fetch.wants_", "fetch_now()");
        assert_eq!(
            production.matches(gate).count(),
            1,
            "{gate:?} is not in production exactly once, so the ordering assertion below reads \
             the wrong gate"
        );
        assert!(
            production.find(call).expect("counted above")
                < production.find(gate).expect("counted above"),
            "the Sends fetch gate is consulted BEFORE the leave rule is applied, so a visit \
             returning to Sends reads the previous visit's list as current and never refetches"
        );

        // The predicate is no longer consulted from the frame at all: it is
        // `note_screen`'s, in a file with tests that can run it.
        let old = concat!("should_invalidate_on_", "leave");
        assert!(
            !production.contains(old),
            "the frame closure consults {old:?} directly again. The point of `note_screen` is \
             that the rule, the action and the remembering cannot be separated -- spelled out \
             in the closure they can be, and were"
        );
    }

    // -----------------------------------------------------------------
    // Design 5d -- the link between a record and a live Send
    // -----------------------------------------------------------------

    use crate::vault_window::send_ui::{live_send_in, live_send_named, shared_names};
    use crate::send::{SendError, SendSummary};

    /// **The pill means "someone can open this right now", and nothing else.**
    ///
    /// 5d's own sentence, and the whole specification of `live_send_named`:
    /// "The pill disappears on its own when the Send expires or is revoked --
    /// it always means someone can open this right now, never 'was shared
    /// once'." So every state but `Waiting` answers `None`, and this walks all
    /// four rather than asserting the one -- a match arm that let `Revoked`
    /// through would be a pill on a link the owner has already turned off.
    #[test]
    fn only_a_live_send_lights_a_record() {
        let now = crate::send::FixedClock(1_700_000_000_000);
        let live = SendSummary {
            id: "s-1".into(),
            name: "SAP Production".into(),
            access_url: "https://example.test/#k".into(),
            deletion_date: "2099-01-01T00:00:00.000Z".into(),
            is_file: false,
            max_access_count: None,
            access_count: 0,
            disabled: false,
            expiration_date: String::new(),
            has_password: false,
        };
        assert_eq!(
            live_send_named(std::slice::from_ref(&live), "SAP Production", &now).map(|s| &s.id),
            Some(&"s-1".to_string()),
            "a live Send does not light its record"
        );

        // Revoked, spent and expired: three ways to be dead, none of them a
        // pill.
        let revoked = SendSummary { disabled: true, ..live.clone() };
        let spent = SendSummary { max_access_count: Some(1), access_count: 1, ..live.clone() };
        let expired = SendSummary {
            deletion_date: "2000-01-01T00:00:00.000Z".into(),
            ..live.clone()
        };
        for (what, send) in [("revoked", revoked), ("spent", spent), ("expired", expired)] {
            assert!(
                live_send_named(std::slice::from_ref(&send), "SAP Production", &now).is_none(),
                "a {what} Send still lights its record, so the pill says a dead link can be \
                 opened"
            );
        }

        // A different record's Send is not this record's.
        assert!(live_send_named(std::slice::from_ref(&live), "Ledgerline", &now).is_none());
    }

    /// **A fetch that has not happened, and one that failed, light nothing.**
    ///
    /// The pill is a positive claim -- it says something can be opened -- so
    /// "we do not know" has to look like no pill. This is the same rule
    /// `badge_count` makes for the sidebar's number, asserted here for the
    /// three-state answer the pill reads.
    #[test]
    fn an_unknown_sends_list_lights_nothing() {
        let now = crate::send::FixedClock(1_700_000_000_000);
        assert!(live_send_in(None, "SAP Production", &now).is_none(), "not asked yet");
        let failed: Result<Vec<SendSummary>, SendError> = Err(SendError::Offline);
        assert!(
            live_send_in(Some(&failed), "SAP Production", &now).is_none(),
            "a failed fetch claims a record is shared"
        );
        assert!(shared_names(Some(&failed), &now).is_empty());
        assert!(shared_names(None, &now).is_empty());
    }

    /// The set the item list reads and the lookup the read pane reads agree.
    ///
    /// Two functions answering one question is two chances to disagree, and
    /// the disagreement would be visible: a pill on a row whose detail pane
    /// shows no card.
    #[test]
    fn the_pill_and_the_card_agree_about_what_is_shared() {
        let now = crate::send::FixedClock(1_700_000_000_000);
        let send = |name: &str, disabled: bool| SendSummary {
            id: format!("s-{name}"),
            name: name.into(),
            access_url: "https://example.test/#k".into(),
            deletion_date: "2099-01-01T00:00:00.000Z".into(),
            is_file: false,
            max_access_count: None,
            access_count: 0,
            disabled,
            expiration_date: String::new(),
            has_password: false,
        };
        let sends = vec![send("SAP Production", false), send("Ledgerline", true)];
        let fetched: Result<Vec<SendSummary>, SendError> = Ok(sends);
        let names = shared_names(Some(&fetched), &now);
        for name in ["SAP Production", "Ledgerline", "Nothing"] {
            assert_eq!(
                names.contains(name),
                live_send_in(Some(&fetched), name, &now).is_some(),
                "the row's pill and the pane's card disagree about {name:?}"
            );
        }
    }

    /// The Sends screen replaces the item list rather than being drawn beside
    /// it, and the item list is not asked to render Sends.
    ///
    /// **This pins the coverage, not the gate.** Counting the gate alone
    /// says only that it exists somewhere; a second, ungated
    /// `draw_item_list` leaves that count at one and puts the item list back
    /// on the Sends screen. So the gate's own block is sliced out -- to the
    /// next `}` at the gate's indentation -- and the item list panel and its
    /// draw call are required to be inside *it*, and to exist nowhere else.
    ///
    /// **The gate is `!show_sends && !on_health && !on_sequence`**, because
    /// the item-list column now has two more screens that take it over: the
    /// Password health report (`vault_window::password_health`) and design
    /// 4a's sequence builder (`vault_window::sequence_builder`). Nothing here
    /// was weakened to let either in -- neither draws an item list, so the
    /// `Panel::left("vault-item-list")` count below still says "the item list
    /// is drawn exactly once" and the block slice still says "and that once is
    /// under this gate". `password_health` carries the mirror of this test for
    /// its own pane.
    ///
    /// **4a's term has gone from this gate**, and that is the change rather
    /// than a term quietly dropped: the sequence builder was a screen that
    /// took the window, and it is a modal now -- the panels behind it lay out
    /// exactly as they do in Read or Edit, and what disables them is the
    /// scrim. The needle is still the whole line, which is what makes a term
    /// dropped by accident a failure here.
    #[test]
    fn the_item_list_is_drawn_only_inside_the_not_sends_gate() {
        let production = production();
        let gate = concat!("        if !show_", "sends && !on_health && !editing && !generator_selected && !settings_selected {\r\n");
        assert_eq!(
            production.matches(gate).count(),
            1,
            "{gate:?} is not in production exactly once -- the item list has been given a \
             second gate, or the gate has moved out of the frame closure's top level"
        );
        let start = production.find(gate).expect("gate");
        let rest = &production[start + gate.len()..];
        let end = rest
            .find("\r\n        }\r\n")
            .expect("the `!show_sends` block has no closing brace at its own indentation");
        let block = &rest[..end];

        for needle in [
            concat!("egui::Panel::", "left(\"vault-item-list\")"),
            concat!("draw_item_", "list("),
        ] {
            assert_eq!(
                production.matches(needle).count(),
                1,
                "{needle:?} appears in production {} times, not once -- a second one is an \
                 item list drawn on the Sends screen",
                production.matches(needle).count()
            );
            assert!(
                block.contains(needle),
                "{needle:?} is outside the `!show_sends` block, so the item list is drawn on \
                 the Sends screen"
            );
        }

        // Squashed, because this call is wrapped over a dozen lines. The
        // needle is still the WHOLE call -- the argument list included -- so
        // a second draw site, or a site handed a delete state, a view or a
        // selection that is not the window's own, fails here.
        //
        // **The view and the selection joined it with the detail pane**, and
        // pinning them is the point rather than an overhead: the
        // `if on_received` written inline is what makes `Shared with me` and
        // the account's own Sends one pane, and a `let` for it above the
        // panel would be a name upstream of the pane -- the exact shape
        // `the_applier_takes_the_panel_with_no_binding_between` exists to
        // refuse. A comment cannot keep it inline; this can.
        //
        // **Design 6c's `&mut people_rows` is the last argument**: the frame's
        // share rows and the stop two-step, built above the applier and read
        // back after it. It is not a gate on what the pane is asked for -- the
        // Sends model is still the inline `state` -- and pinning it here keeps
        // the pane handed the window's one `PeopleRows` rather than a
        // `none()` that would quietly list no share.
        let pane = squashed(concat!(
            "send_ui::draw_send_", "pane( ui, state, notice_message.as_deref(), \
             send_delete.view(), if on_received { send_ui::SendView::Received(&received) } \
             else { send_ui::SendView::Mine(send_scope) }, &mut selected_send, \
             send_ui::RecordTiles { items: &items, icons: Some(&icons.textures) }, \
             &mut people_rows, )"
        ));
        assert_eq!(
            squashed(&production).matches(pane.as_str()).count(),
            1,
            "{pane:?} is not in production exactly once -- the Sends pane is drawn from more \
             than one place, from none, or with a delete state that is not the window's own"
        );
    }

    /// **A receive is recorded in exactly one place, and that place is AFTER
    /// the item exists.**
    ///
    /// Design 5b's `Shared with me` counts imports, so the count is only
    /// worth anything if the thing counted really happened. A record written
    /// when the LINK was fetched would claim an import that the passphrase
    /// step, the collision answer or `create_item` itself can still refuse,
    /// and the row would count Sends this vault never received.
    ///
    /// Pinned three ways, because each alone is weak. The record is
    /// constructed once; it is constructed inside the block that runs after a
    /// successful `create_item`, which is sliced out by the line that pushes
    /// the created item into the vault; and the whole file mentions the
    /// history's writer once, so a second append somewhere else is refused
    /// rather than merely unobserved.
    #[test]
    fn a_receive_is_recorded_once_and_only_after_the_item_exists() {
        let production = production();
        let record = concat!("crate::receive_history::Received", "Record {");
        assert_eq!(
            production.matches(record).count(),
            1,
            "{record:?} is built {} times in production, not once -- a second construction is \
             a second definition of what `Shared with me` counts",
            production.matches(record).count()
        );
        let append = concat!("crate::receive_history::", "append(");
        assert_eq!(
            production.matches(append).count(),
            1,
            "{append:?} is called {} times in production, not once",
            production.matches(append).count()
        );

        // The construction is BELOW the create's own success line and ABOVE
        // the push that ends the arm, which is what puts it inside the
        // branch a failed create never reaches.
        let pushed = concat!("items.push(", "created);");
        let created_at = production.find(record).expect("counted above");
        let push_at = production[created_at..]
            .find(pushed)
            .map(|at| created_at + at)
            .expect("the import arm no longer pushes the created item after recording");
        let earlier_failure = concat!("state.failure = Some(item_write_", "failure_message(");
        assert!(
            production[created_at..push_at].find(earlier_failure).is_none(),
            "the receive record is built on a path that can still report a write failure, so \
             `Shared with me` counts imports that did not happen"
        );

        // And nothing else in the window reads or writes the history file.
        let module = concat!("crate::receive_", "history::");
        let mentions = production.matches(module).count();
        assert_eq!(
            mentions, 4,
            "`receive_history` is named {mentions} times in production, not the four this \
             window has: the path, the load, the record and the append. A fifth is a second \
             route to a file whose whole point is that it holds no link"
        );
    }

    /// **Nothing outside `send.rs` builds a Send invocation of its own.**
    ///
    /// Step 4 landed the revoke, so the old wording -- "this step is the
    /// read-only one; a call site appearing here is the whole ordering
    /// undone" -- is no longer what this holds. It is narrowed rather than
    /// deleted, because what is left is still load-bearing: `delete_send` is
    /// the GENERIC entry point, over any `SendRunner`, and the window may not
    /// reach it. The window's one route is `crate::send::cli_send_delete`,
    /// which is the only one that carries the job, the profile directory and
    /// the session together. `create_send` is step 5 and still has no call
    /// site anywhere.
    #[test]
    fn this_window_can_neither_create_nor_delete_a_send() {
        let source = include_str!("mod.rs");
        for forbidden in [concat!("create_", "send("), concat!("delete_", "send(")] {
            assert!(
                !source.contains(forbidden),
                "{forbidden:?} has a call site in the vault window -- this step is read-only, \
                 and revoke is step 4"
            );
        }
        let here = include_str!("../ui/vault_window/send_ui.rs");
        for forbidden in [concat!("create_", "send("), concat!("delete_", "send(")] {
            assert!(!here.contains(forbidden), "{forbidden:?} has a call site in `send_ui`");
        }
    }

    // -----------------------------------------------------------------
    // The region of `mod.rs` BELOW the cut -- the half no pin here reads.
    //
    // `production()` is `mod.rs` up to its first `#[cfg(test)]` and nothing
    // else, and every pin in this module -- plus the ten identical
    // `production()` copies inside `mod.rs`'s own test modules -- is blind to
    // everything past it. Nothing asserted that the region past it was only
    // test modules. It is today, but "is" is not "stays": a real `pub fn`
    // appended at the end of `mod.rs` could spawn a process, or duplicate a
    // call site pinned at exactly one here, with the suite green. Measured in
    // exactly that shape on `send.rs` at `708a34d`. Same walk `breach.rs`,
    // `send.rs` and `vault_export.rs` carry.
    //
    // `mod.rs` carries a sibling of this walk of its own
    // (`nothing_but_gated_test_modules_lives_below_the_guards_cut`) and today
    // the two cut at the same byte. That is a fact, not a guarantee: it lives
    // in another module, over a marker of its own, and this file's pins would
    // go blind without a word if it were renamed, retargeted or deleted. So
    // this one is written independently and cut from THIS module's
    // `production()` -- assertion 1 below is what ties them. The exact
    // module count is left to the sibling; what is asserted here is the
    // shape, plus the self-controls (LF/CRLF agreement, and three mutants fed
    // to the walk) that the sibling does not carry.
    // -----------------------------------------------------------------

    /// The `cfg` attribute that makes a module test-only, split so this
    /// constant is not itself one and cannot be found by a search for the
    /// real attribute.
    const CUT_GATE: &str = concat!("#[cfg(", "test)]");

    /// Column-0 lines below the cut that are the CONTENTS OF A STRING LITERAL
    /// rather than source. Empty today, and controlled by the walk.
    const BELOW_CUT_STRING_LINES: &[&str] = &[];

    /// Where [`production`] cuts `mod.rs`: its FIRST [`CUT_GATE`].
    ///
    /// Deliberately the same rule -- a plain first-occurrence find -- rather
    /// than a better one, because the point of this walk is to inspect the
    /// region the pins are actually blind to, not a region a smarter cut
    /// would have given them. The equality control below ties the two.
    fn cut_index(source: &str) -> usize {
        source.find(CUT_GATE).expect("no `cfg(test)` attribute in `mod.rs`")
    }

    /// `true` for `mod NAME {`, `pub mod NAME {` and `pub(crate) mod NAME {`,
    /// and for nothing else. Exact rather than a `starts_with`: a whole
    /// module written on one line is not a module opener here and must fail.
    fn below_cut_is_module_opener(line: &str) -> bool {
        let t = line.strip_prefix("pub(crate) ").unwrap_or(line);
        let t = t.strip_prefix("pub ").unwrap_or(t);
        let rest = match t.strip_prefix("mod ") {
            Some(rest) => rest,
            None => return false,
        };
        let name = match rest.strip_suffix(" {") {
            Some(name) => name,
            None => return false,
        };
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }

    /// What the region below `mod.rs`'s cut is walked under.
    ///
    /// The walk itself is [`crate::below_cut::walk`] and is NOT written here.
    /// It used to be, in fifteen near-identical copies, which is how the
    /// escaped-quote off-by-one in the brace matcher reached three files at
    /// once and how every fix since has had to be applied N times or silently
    /// fail to propagate. What the copies really disagreed about is this
    /// struct's worth of text, so that is what stayed local.
    ///
    /// Every knob here is the one the inline walk this replaced actually had,
    /// field by field: `gated_at_start: false` is its `let mut gated = false`,
    /// so the region begins with the gate itself and nothing outside it is
    /// taken on trust; `gate_at_column_zero: false` is its `trimmed ==
    /// CUT_GATE`; `string_lines` is the same [`BELOW_CUT_STRING_LINES`]; and
    /// the `line == "}"` close rule is the shared walk's, with the byte-offset
    /// check the inline copy did not have added on top. Nothing the old walk
    /// caught stopped being caught.
    ///
    /// `is_module_opener` is this module's OWN [`below_cut_is_module_opener`]
    /// and not [`crate::below_cut::is_module_opener`], deliberately: the
    /// `modules == column_zero_module_openers(..)` cross-check compares the
    /// walk's count against that OTHER instance, so a one-edit widening of
    /// either predicate desynchronizes the two and reds the suite. Pointing
    /// the walk at the shared predicate would make both sides move together
    /// and throw that property away.
    const BELOW_CUT_RULES: crate::below_cut::WalkRules = crate::below_cut::WalkRules {
        gate: CUT_GATE,
        gated_at_start: false,
        gate_at_column_zero: false,
        is_module_opener: below_cut_is_module_opener,
        string_lines: BELOW_CUT_STRING_LINES,
        top_level_item_note:
            "Every pin in this module reads only the half of `mod.rs` ABOVE the cut, so an \
             item down here is read by none of them: it can spawn a process on the eframe \
             thread, reintroduce a blocking `list_sends`, or duplicate a call site pinned at \
             exactly one -- and the suite stays green.",
        ungated_module_note:
            "A `pub(crate) mod ext { .. }` written down there is the same escape, one `mod` \
             deep.",
    };

    /// `(visited, modules, closes, depth)` for the region below `mod.rs`'s
    /// cut, by the one shared walk, so the caller can control it for
    /// non-vacuity.
    ///
    /// **Line-ending agnostic on purpose**: the shared walk strips a trailing
    /// carriage return from every line, so every comparison is against the
    /// line's real text on a CRLF tree and on an LF one alike.
    fn walk_below_the_cut(source: &str) -> (usize, usize, usize, usize) {
        let cut = cut_index(source);
        crate::below_cut::walk(&source[cut..], &BELOW_CUT_RULES)
    }

    #[test]
    fn nothing_but_gated_test_modules_lives_below_the_pins_cut() {
        let source = include_str!("mod.rs");
        let lf = source.replace("\r\n", "\n");

        // 1. The cut this control walks from agrees with what `production`
        //    actually returns, or the walk proves nothing about the region
        //    the pins can see.
        //
        //    **Not equality any more, and the difference is the point.**
        //    `production` used to BE this cut; it goes through
        //    `production_region_source` now, which removes each gated item
        //    and keeps everything between them -- so below the cut it keeps
        //    the blank lines separating the test modules, and above the cut
        //    it ignores a gate spelled inside a comment or a string, which a
        //    raw `find` cannot. What must still hold is the containment:
        //    everything before the cut is in the region, and everything the
        //    region has after it is whitespace. That is the same claim, said
        //    in the shape the region can answer -- and it fails loudly if a
        //    live production item ever appears below the first test module.
        let cut = cut_index(&lf);
        let region = production().replace("\r\n", "\n");
        assert!(
            region.starts_with(&lf[..cut]),
            "the production region does not begin with everything above the first test gate, \
             so `production_region_source` is dropping code the pins are supposed to read"
        );
        //    "Whitespace" is measured after [`sanitized`], and that is not a
        //    dodge: a doc comment written ABOVE a `#[cfg(test)] mod ..` sits
        //    before the attribute, so the region keeps it, and it is prose
        //    either way. What must not be down there is *code*, and blanking
        //    the comments is exactly how this control says so.
        let below = sanitized(&region[lf[..cut].len()..]);
        assert!(
            below.trim().is_empty(),
            "the production region contains {} bytes of live code BELOW the first test gate: \
             {:?}. Every pin in this module reads that region, so an item down there is an \
             item nothing above has looked at",
            below.trim().len(),
            below.trim().chars().take(200).collect::<String>()
        );

        // 2. Positive control on WHERE the cut is: the production half still
        //    reaches the last production item in the file. Were the cut to
        //    move UP -- into a doc comment or a string that happened to spell
        //    the gate -- this anchor would fall below it and every pin
        //    downstream would be reading a truncated file.
        const LAST_PRODUCTION_ITEM: &str =
            concat!("windows::Win32::UI::WindowsAndMessaging::SW_", "SHOWNORMAL,");
        assert_eq!(
            lf.matches(LAST_PRODUCTION_ITEM).count(),
            1,
            "control: the anchor is not in `mod.rs` exactly once, so it pins nothing -- \
             repoint it at the last production item above the first test module"
        );
        let anchor = lf.find(LAST_PRODUCTION_ITEM).expect("counted just above");
        assert!(
            anchor < cut,
            "the last production item this control knows about is BELOW the cut, so the cut \
             moved up and the production half every pin reads is truncated"
        );
        assert!(
            cut - anchor < 4_000,
            "the cut is more than 4000 bytes past the last production item this control knows \
             about: either production was appended below the anchor (repoint the anchor) or \
             the cut moved down"
        );

        // 3. The walk, over an LF copy and a CRLF copy of the same text,
        //    which must agree. Built both ways rather than compared against
        //    the bytes on disk: this repository stores LF blobs and only
        //    `core.autocrlf=true` makes a working tree CRLF, so a control
        //    that asserted "this file is CRLF" would pass here and fail on
        //    Linux.
        let crlf = lf.replace('\n', "\r\n");
        assert_ne!(
            lf, crlf,
            "control: the two copies are the same string, so comparing the walk over them \
             compares it with itself -- this file has no line endings at all"
        );
        assert_eq!(
            walk_below_the_cut(&lf),
            walk_below_the_cut(&crlf),
            "the walk gives a different answer on an LF copy of `mod.rs` than on a CRLF one"
        );
        let on_disk = walk_below_the_cut(source);
        assert!(
            on_disk == walk_below_the_cut(&lf) || on_disk == walk_below_the_cut(&crlf),
            "`mod.rs`'s line endings are mixed: the walk over it agrees with neither the \
             all-LF nor the all-CRLF copy of its own text"
        );

        // 4. The walk is not vacuous, and it finished.
        let (visited, modules, closes, depth) = on_disk;
        assert!(
            visited > 1_000,
            "control: the walk visited only {visited} lines below the cut, which is not this \
             file's worth of test modules -- the slice is empty and this test proves nothing"
        );
        assert_eq!(
            modules, closes,
            "below the cut {modules} test modules are opened and {closes} closed"
        );
        assert_eq!(depth, 0, "the walk ended inside a module, at depth {depth}");
        assert!(
            modules > 40,
            "control: only {modules} test modules were found below the cut, far fewer than \
             `mod.rs` has -- the walk stopped early"
        );

        // 5. Control on the walk itself: it really refuses production code
        //    down there. Without this the walk could be a no-op that visits
        //    lines and asserts nothing.
        let with_an_appended_item = format!("{lf}\npub fn sneaked() {{}}\n");
        assert!(
            std::panic::catch_unwind(|| walk_below_the_cut(&with_an_appended_item)).is_err(),
            "control: the walk accepted a `pub fn` appended below the test modules, which is \
             the exact mutation it exists to catch"
        );
        // And an INDENTED one, which a column-0-only filter would miss.
        let with_an_indented_item = format!("{lf}\n    struct Sneaked(u8);\n");
        assert!(
            std::panic::catch_unwind(|| walk_below_the_cut(&with_an_indented_item)).is_err(),
            "control: the walk accepted an INDENTED top-level item appended below the test \
             modules"
        );
        // And an ungated module, which ships.
        let with_an_ungated_module = format!("{lf}\nmod shipped {{\n}}\n");
        assert!(
            std::panic::catch_unwind(|| walk_below_the_cut(&with_an_ungated_module)).is_err(),
            "control: the walk accepted an UNGATED module below the cut, which ships"
        );
    }

    // -----------------------------------------------------------------
    // The region of THIS FILE below ITS OWN cut -- which nothing read.
    //
    // The walk above reads `mod.rs`, and `mod.rs`'s own sibling guard reads
    // `mod.rs` too. Nothing in the crate read `send_ui.rs`'s tail: this file
    // has no guard over itself at all, and `job_object`'s crate-wide tail
    // fence covers `bw_path.rs` and `job_object.rs` only.
    //
    // Measured at `8906835`: a column-0
    // `pub fn shipped(x: u64) -> u64 { x.wrapping_mul(97) }` appended at EOF
    // SURVIVED the whole suite at 2224 lib / 217 bin / 0 failed / 0 warnings
    // in BOTH profiles and shipped three times over in the lib's DEBUG LLVM
    // IR. One edit, zero guard edits -- the cheapest surviving route to a
    // shipping `pub fn` below a cut anywhere in the crate. The identical
    // payload is KILLED in `signature.rs` by that file's guard and in
    // `send.rs` by its `runner_tests` sibling; the difference was that those
    // files are read and this one was not. This is the guard that reads it.
    // -----------------------------------------------------------------

    /// The FIRST [`CUT_GATE`] in `source` that begins a line.
    ///
    /// **Not a plain `find`, and that is the whole reason this helper exists.**
    /// This file spells the gate inside a doc comment some five hundred lines
    /// above its first test module -- the paragraph about the abandonment
    /// counter's two hard assertions being test-only -- so
    /// [`cut_index`]'s first-occurrence rule would cut there and hand the walk
    /// a region beginning in the middle of production code. Every line of that
    /// production half would then be refused as top-level source, which is a
    /// guard that fails for a reason that is not the one it names, and the tail
    /// it exists to read would never be reached.
    ///
    /// The line-start rule is also, by itself, the protection the anchor
    /// control below gives after the fact: a gate spelled inside a string or a
    /// comment cannot satisfy it. Both are kept -- the anchor also catches the
    /// cut moving DOWN, which the line-start rule cannot see.
    fn own_cut_index(source: &str) -> usize {
        let bytes = source.as_bytes();
        source
            .match_indices(CUT_GATE)
            .map(|(at, _)| at)
            .find(|&at| at == 0 || bytes[at - 1] == b'\n')
            .expect("no column-0 test gate in `send_ui.rs`, so this file has no cut to walk from")
    }

    /// What the region below THIS file's cut is walked under.
    ///
    /// A second [`crate::below_cut::WalkRules`] rather than a reuse of
    /// [`BELOW_CUT_RULES`]: the notes name the concrete damage, and the damage
    /// an item below THIS file's cut does is not the damage an item below
    /// `mod.rs`'s cut does. The predicate is the same local
    /// [`below_cut_is_module_opener`], which is what keeps the
    /// `column_zero_module_openers` cross-check below comparing two genuinely
    /// different instances.
    const OWN_BELOW_CUT_RULES: crate::below_cut::WalkRules = crate::below_cut::WalkRules {
        gate: CUT_GATE,
        gated_at_start: false,
        gate_at_column_zero: false,
        is_module_opener: below_cut_is_module_opener,
        string_lines: BELOW_CUT_STRING_LINES,
        top_level_item_note:
            "Nothing in this crate reads the tail of `send_ui.rs`: the pins in this module \
             read `mod.rs`, the source pins above slice this file at its first test gate and \
             read only what is ABOVE it, and the crate-wide tail fence in `job_object` names \
             `bw_path.rs` and `job_object.rs`. An item down here ships and no guard has \
             looked at it.",
        ungated_module_note:
            "A `pub(crate) mod ext { .. }` written down there is the same escape, one `mod` \
             deep, and its contents are read by nothing either.",
    };

    /// `(visited, modules, closes, depth)` for the region below THIS file's
    /// own cut.
    ///
    /// The cut is recomputed INSIDE the string being sliced, every time. A
    /// byte offset taken in [`include_str!`]'s CRLF working-tree bytes and
    /// used to slice an LF copy is off by one byte per line -- measured at
    /// 7355 bytes in `below_cut.rs`, which landed a control's slice in the
    /// middle of a function body and made it pass forever for the wrong
    /// reason.
    fn walk_below_this_files_own_cut(source: &str) -> (usize, usize, usize, usize) {
        let cut = own_cut_index(source);
        crate::below_cut::walk(&source[cut..], &OWN_BELOW_CUT_RULES)
    }

    /// **Below THIS file's own cut there is nothing but test-only modules.**
    ///
    /// See the block comment above for what was measured shipping through the
    /// hole this closes.
    #[test]
    fn nothing_but_gated_test_modules_lives_below_this_files_own_cut() {
        let source = include_str!("../ui/vault_window/send_ui.rs");

        // 1. The cut lands at the start of a line, so the gate was matched at
        //    a real attribute and not inside a comment or a string.
        let cut = own_cut_index(source);
        assert!(
            cut > 0 && source.as_bytes()[cut - 1] == b'\n',
            "the cut landed in the MIDDLE of a line, so the gate was matched inside a comment \
             or a string literal rather than at a real attribute"
        );

        // 2. Positive control on WHERE the cut is: the last production item in
        //    this file is still above it, and close to it. Were the cut to
        //    move UP -- into the doc comment that spells the gate, say -- this
        //    anchor would fall below it instead.
        const LAST_PRODUCTION_ITEM: &str =
            concat!("CornerRadius::same(6), ", "p.blue_wash");
        assert_eq!(
            source.matches(LAST_PRODUCTION_ITEM).count(),
            1,
            "control: {LAST_PRODUCTION_ITEM:?} is not in this file exactly once, so it pins \
             nothing -- repoint it at the last production item above the first test module"
        );
        let anchor = source.find(LAST_PRODUCTION_ITEM).expect("counted just above");
        assert!(
            anchor < cut,
            "the last production item this control knows about is BELOW the cut, so the cut \
             moved up and the region walked below it is not this file's test half"
        );
        assert!(
            cut - anchor < 4_000,
            "the cut is more than 4000 bytes past the last production item this control knows \
             about: either production was appended below the anchor (repoint the anchor) or \
             the cut moved down"
        );

        // 3. The walk, over an LF copy and a CRLF copy of the same text, which
        //    must agree. Built both ways rather than compared against the bytes
        //    on disk: this repository stores LF blobs and only
        //    `core.autocrlf=true` makes a working tree CRLF, so a control that
        //    asserted "this file is CRLF" would pass here and fail on Linux.
        let lf = source.replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        assert_ne!(
            lf, crlf,
            "control: the two copies are the same string, so comparing the walk over them \
             compares it with itself -- this file has no line endings at all"
        );
        let as_lf = walk_below_this_files_own_cut(&lf);
        let as_crlf = walk_below_this_files_own_cut(&crlf);
        assert_eq!(
            as_lf, as_crlf,
            "the walk gives a different answer on an LF copy of this file than on a CRLF one, \
             so something in it is sensitive to line endings"
        );
        let on_disk = walk_below_this_files_own_cut(source);
        assert!(
            on_disk == as_lf || on_disk == as_crlf,
            "this file's line endings are mixed: the walk over it agrees with neither the \
             all-LF nor the all-CRLF copy of its own text"
        );

        // 4. The walk is not vacuous, and it finished.
        let (visited, modules, closes, depth) = on_disk;
        assert!(
            visited > 1_000,
            "control: the walk visited only {visited} lines below this file's cut, which is \
             not this file's worth of test modules -- the slice is empty and this test proves \
             nothing"
        );
        assert_eq!(
            closes, modules,
            "below this file's cut {modules} test modules are opened and {closes} closed"
        );
        assert_eq!(depth, 0, "the walk ended inside a module, at depth {depth}");
        assert_eq!(
            // 7 with `seen_password_tests` (spec B §7). 4 since three of them --
            // the fetch thread's, these pins and the frame promptness ones --
            // went to the Windows app with the screen's move to `deskwarden-ui`.
            modules, 4,
            "the number of top-level test modules below this file's cut changed. That is fine \
             -- but this count is the control that proves the walk really visited them, so \
             update it deliberately rather than loosening it"
        );

        // The opener count, cross-checked against a SECOND instance of the
        // opener predicate. `column_zero_module_openers` uses
        // `below_cut::is_module_opener`; the walk used this module's own
        // `below_cut_is_module_opener`. Widening either one alone
        // desynchronizes them and fails here, which is the property that
        // sharing a single predicate would have cost.
        assert_eq!(
            modules,
            crate::below_cut::column_zero_module_openers(&source[cut..]),
            "the walk opened {modules} modules but there are {} column-0 gated module openers \
             below this file's cut -- the walk's opener predicate and \
             `below_cut::is_module_opener` no longer agree",
            crate::below_cut::column_zero_module_openers(&source[cut..])
        );

        // 5. Controls on the walk itself. Without these it could be a no-op
        //    that visits lines and asserts nothing.
        //
        //    THE measured survivor, at its measured site: a column-0 `pub fn`
        //    appended at EOF.
        let appended = format!("{source}\npub fn sneaked(x: u64) -> u64 {{ x }}\n");
        assert!(
            std::panic::catch_unwind(|| walk_below_this_files_own_cut(&appended)).is_err(),
            "control: the walk accepted a `pub fn` appended below this file's test modules -- \
             the exact payload measured surviving the whole suite green and shipping in the \
             lib's DEBUG LLVM IR"
        );
        // An INDENTED top-level item, which a column-0-only filter would miss.
        // The payload is an indented, GATED module opener and not a `struct`:
        // a struct is refused whether or not indentation is checked, because
        // it is not a module opener either way, so it leaves the indentation
        // rule unmeasured. This shape the opener predicate ACCEPTS, so only
        // the indentation rule can refuse it -- and the trailing column-0 `}`
        // makes it a payload the walk would otherwise take.
        let indented = format!("{source}\n{CUT_GATE}\n    mod sneaked_indented {{\n}}\n");
        assert!(
            std::panic::catch_unwind(|| walk_below_this_files_own_cut(&indented)).is_err(),
            "control: the walk accepted an INDENTED, gated module opener appended below this \
             file's test modules, which a column-0-only filter would miss"
        );
        // An ungated module, which ships.
        let ungated = format!("{source}\nmod shipped {{\n}}\n");
        assert!(
            std::panic::catch_unwind(|| walk_below_this_files_own_cut(&ungated)).is_err(),
            "control: the walk accepted an UNGATED module below this file's cut, which ships"
        );
        // And the one a LINE walk cannot catch: this file's own text with its
        // last test module closed by an INDENTED brace, a `pub fn` at file
        // scope after it, and a column-0 `}` further down to rebalance the
        // count. Perfectly balanced source, no lexer trick -- every payload
        // line is indented, so a line walk's `depth == 1` branch skips all of
        // it and ends with `closes == modules` and `depth == 0`. Only the
        // byte-offset close check in the shared walk kills it.
        let balanced = format!(
            "{}    }}\n    pub fn sneaked(x: u64) -> u64 {{ x }}\n    \
             #[allow(dead_code)]\n    mod filler {{\n}}\n",
            lf.strip_suffix("}\n").expect("this file ends with a column-0 closing brace")
        );
        assert!(
            std::panic::catch_unwind(|| walk_below_this_files_own_cut(&balanced)).is_err(),
            "control: the walk accepted this file's last test module closed by an INDENTED \
             brace with a `pub fn` at file scope after it"
        );
        // Liveness for all four at the identical site: the file as it really
        // is must still be ACCEPTED, or a walk that refuses everything would
        // pass every control above.
        assert!(
            crate::below_cut::try_walk(&lf[own_cut_index(&lf)..], &OWN_BELOW_CUT_RULES).is_ok(),
            "control: the walk refuses this file as it actually is, so the four refusals above \
             measure nothing"
        );
    }

    /// **The frame closure behaves the same way in a test build as in the
    /// shipped one.**
    ///
    /// The one thing a behavioural harness cannot measure about itself.
    /// `frame_promptness::the_loaded_vault_returns_promptly` drives the real
    /// closure and times it, which kills every wait it can REACH -- but a
    /// frame that asked which build it was in could return promptly for the
    /// harness and freeze for the user:
    ///
    /// ```ignore
    /// if !cfg!(test) {
    ///     let t = Instant::now();
    ///     while t.elapsed().as_secs() < 60 { std::hint::spin_loop(); }
    /// }
    /// ```
    ///
    /// **M-N2**, measured green against the harness at 2075 lib + 217 bin,
    /// and green it would stay however long the wall clock were given,
    /// because the test binary cannot execute the branch the user gets.
    ///
    /// This is a needle, and the previous round's needles were deleted this
    /// same commit for being theatre -- so the difference matters. Those
    /// enumerated an OPEN class (the ways to wait, of which there are
    /// unboundedly many). This closes a CLOSED one: the whole vocabulary for
    /// asking about the build configuration from inside an expression is
    /// `cfg!`, and the whole vocabulary for asking about it from an item is
    /// `#[cfg`. Both are here. Neither has a synonym, because the compiler
    /// defines them, and there is nothing else for the frame to key on --
    /// every value it holds is one the harness supplies deliberately.
    ///
    /// **Kept, though it is redundant today, and the redundancy is stated
    /// here rather than discovered again.** The crate-wide
    /// `job_object::tests::nothing_in_this_crate_is_compiled_differently_when_it_is_tested`
    /// already kills M-N2, and kills a hoisted variant
    /// (`fn shipping_build() -> bool { !cfg!(test) }` written ABOVE the
    /// closure) that this test cannot see, because this one only reads the
    /// closure's own body. So it is strictly weaker and buys nothing while
    /// that test stands. It stays for one reason: this is the only guard of
    /// the property that lives in the file the property is about. A crate-wide
    /// scan in another module is exactly the kind of thing that gets narrowed
    /// by an unrelated change, and the failure mode when it is -- a frame that
    /// freezes only for the user -- is the one this whole harness exists for.
    /// Two cheap guards for a sixty-second dead window is the right trade; if
    /// it is ever deleted, delete it for being wrong, not for being second.
    #[test]
    fn the_frame_closure_behaves_the_same_way_in_both_builds() {
        let closure = frame_closure();
        assert!(
            closure.len() > 50_000,
            "control: the frame closure slice is only {} bytes",
            closure.len()
        );
        for asking in [concat!("cfg", "!("), concat!("#[cfg", "(")] {
            assert!(
                !closure.contains(asking),
                "the frame closure contains {asking:?}, so what it does depends on which \
                 build it is. `the_loaded_vault_returns_promptly` drives it in the TEST \
                 build and can only ever measure that half; a frame that waits in the other \
                 half is a frozen window for the user and a green suite for whoever ships \
                 it. The window's behaviour is decided by the values `build_frame` is \
                 handed, never by the configuration it was compiled under"
            );
        }
    }

    /// **A shipping build has exactly one `VaultFrameEnv`, and it is the real
    /// one.**
    ///
    /// The seam `build_frame` grew this round is what lets
    /// `frame_promptness::the_loaded_vault_returns_promptly` drive the real
    /// frame closure without a `bw` spawn, an HTTP call or a read of the real
    /// `settings.json`. The objection a seam like that has to answer is that
    /// it might ALSO be a new way for production to reach a spawn nothing
    /// guards. It is not, and the reason is in the source rather than in this
    /// paragraph: the substitute constructor lives in a module gated to the
    /// test configuration, so it is not compiled into the binary the user
    /// runs, and **every field is private**, so nothing outside
    /// `mod vault_window` can build one any other way. What is left is one
    /// constructor whose body names the same spawn functions the call sites
    /// used to name directly, plus the settings path they used to compute
    /// inline -- and, since a needle list is only ever as long as somebody
    /// remembered to make it, a count of the assignments it really makes
    /// against `vault_window::export_wiring::VAULT_FRAME_ENV_FIELDS`.
    ///
    /// **What this holds is SPELLING, and that is not the whole seam.** Every
    /// needle below is a name. A wrapper written at module level --
    /// `fn export_when_enabled(..) { if ENABLED { export_thread::spawn_export(..) } }`
    /// with `ENABLED` false, handed to the field instead -- still spells
    /// `export_thread::spawn_export` inside the constructor's body region,
    /// still leaves the constructor defining nothing of its own, and still
    /// draws no warning, while the Export row is inert for every user
    /// forever. That mutant was measured green against the whole suite. What
    /// catches it is `vault_window::export_wiring::
    /// production_hands_the_window_the_real_functions`, which compares each
    /// field of the value `production()` really builds against the real
    /// function BY ADDRESS. This test and that one answer different
    /// questions: this one that the constructor is the only one and that it
    /// invents nothing, that one that what it hands over is real.
    #[test]
    fn production_is_the_only_env_a_shipping_build_has() {
        let production = sanitized(&production());
        assert_eq!(
            production.matches(concat!("impl VaultFrame", "Env {")).count(),
            1,
            "`VaultFrameEnv` has more than one impl block in production, so the constructors \
             are not all where this test is looking"
        );
        assert_eq!(
            production.matches(concat!("fn stub", "bed(")).count(),
            0,
            "`frame_env_seam::stubbed` is in the PRODUCTION region -- its gate has been \
             removed or weakened, so the binary the user runs now contains a way to hand \
             this window any spawn at all"
        );
        let opener = concat!("pub fn produc", "tion() -> Self {");
        assert_eq!(
            production.matches(opener).count(),
            1,
            "`VaultFrameEnv::production` is not in production exactly once"
        );
        let at = production.find(opener).expect("counted just above");
        let body = &production[at..];
        let body = &body[..body.find(concat!("\r\n", "    }", "\r\n")).expect("unterminated")];
        // Past the opener, so the constructor's own signature is not
        // counted as a definition made inside it.
        let inside = &body[opener.len()..];
        // **Whole-identifier matching, not substring.** These needles used to
        // be counted with `matches(..).count() == 1`, so an HONEST new field
        // whose spawn is called `spawn_aux_load_2` made the `spawn_aux_load`
        // needle match twice and reddened this test for doing the right
        // thing. The reviewer who hit it renamed the honest function to get
        // around it. A guard that reds on legitimate work gets weakened by
        // whoever hits it next, and two of the holes in this wiring were made
        // exactly that way -- so the guard is fixed instead of the name.
        fn whole_identifier_matches(hay: &str, needle: &str) -> usize {
            let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
            let mut count = 0;
            let mut from = 0;
            while let Some(at) = hay[from..].find(needle) {
                let start = from + at;
                let end = start + needle.len();
                let before = hay[..start].chars().next_back();
                let after = hay[end..].chars().next();
                if before.is_none_or(|c| !ident(c)) && after.is_none_or(|c| !ident(c)) {
                    count += 1;
                }
                from = start + 1;
            }
            count
        }
        // CONTROL: the anchoring really discriminates, both ways. A needle
        // that is a strict prefix of a longer identifier does not match it,
        // and the same needle standing alone does -- otherwise this could be
        // anchored so tightly that it matches nothing and every assertion
        // below passes vacuously.
        assert_eq!(
            whole_identifier_matches("a spawn_aux_load_2(x)", concat!("spawn_aux_", "load")),
            0,
            "control: whole-identifier matching still matches a strict prefix of a longer \
             name, so an honest sibling field reds the needle for the field it is a sibling of"
        );
        assert_eq!(
            whole_identifier_matches("a spawn_aux_load(x)", concat!("spawn_aux_", "load")),
            1,
            "control: whole-identifier matching does not match the identifier itself, so \
             every needle assertion below is vacuous"
        );
        for named in [
            "spawn_vault_sync",
            "spawn_vault_load",
            concat!("send_fetch_thread::spawn_send_", "list"),
            concat!("export_thread::spawn_", "export"),
            concat!("send_delete_thread::spawn_send_", "delete"),
            // The spawner that PUBLISHES. It was absent from this list from
            // the day the field landed, and absent from the address pin too,
            // so a forwarder in its slot -- `if plan.password.is_none() {
            // real(..) }` -- was green across the whole suite with no warning
            // while every password-protected Send silently failed to start.
            concat!("send_create_thread::spawn_send_", "create"),
            concat!("spawn_aux_", "load"),
        ] {
            assert_eq!(
                whole_identifier_matches(body, named),
                1,
                "`VaultFrameEnv::production` does not name {named:?} exactly once: {body}"
            );
        }
        // **DERIVED, not enumerated.** The list above is a list of names, and
        // a list of names cannot notice a name nobody added to it -- which is
        // precisely how `aux_load` and then `send_create` each shipped with
        // nothing pinning them. This counts the field assignments the
        // constructor actually makes and requires the number `VaultFrameEnv`
        // really has, so a ninth field is red HERE even if its author never
        // touches this list.
        //
        // **This is now the WEAKEST of the three walls over that struct, and
        // it is written down as such.** It still reads TEXT, and the previous
        // spelling of this filter required the line to contain `": "` -- so
        // mutation `m14` wrote the ninth assignment in field-init shorthand
        // (`aux_load_2,`, fed by a `let` above the literal) and this counter
        // saw 8, silently. `aux_load_2:fake,` with no space did the same. Both
        // spellings are accepted below, which closes those two, but the
        // lesson is that a text counter is a list of the spellings its author
        // thought of. What actually stops a ninth field now is
        // `vault_window::export_wiring::a_ninth_field_cannot_be_added_to_the_frame_env_without_being_named`,
        // which compares `size_of::<VaultFrameEnv>()` against the fields that
        // module pins: rustc's layout of the real struct, which has no
        // spelling to get wrong. This stays because it answers a question
        // that one does not -- whether the CONSTRUCTOR assigns the fields the
        // struct has -- and because two cheap guards over the field that
        // publishes public links is the right trade.
        let assigned = body
            .lines()
            .filter(|line| {
                let line = line.trim_end();
                if !(line.starts_with("            ") && line.ends_with(',')) {
                    return false;
                }
                let line = line.trim_start();
                if !line.starts_with(|c: char| c.is_ascii_lowercase()) {
                    return false;
                }
                let name_len = line
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(0);
                let rest = &line[name_len..];
                // `field: value,` in ANY spacing -- including none at all --
                // or field-init SHORTHAND, where the whole line is the name
                // and a comma. Each of the last two is a measured survivor of
                // the spelling this filter used to have.
                rest.starts_with(':') || rest == ","
            })
            .count();
        assert_eq!(
            assigned,
            crate::vault_window::export_wiring::VAULT_FRAME_ENV_FIELDS,
            "`VaultFrameEnv::production` assigns {assigned} fields but `VaultFrameEnv` has \
             {} of them. Every field of that struct is a way for the frame closure to reach \
             outside this process, so one that appears in the constructor without appearing \
             in the needle list above -- or in the address pin -- is a field a wrapper can \
             occupy with the whole suite green: {body}",
            crate::vault_window::export_wiring::VAULT_FRAME_ENV_FIELDS
        );
        assert_eq!(
            inside.matches("fn ").count(),
            0,
            "`VaultFrameEnv::production` defines something of its own, so what it hands the \
             window is no longer just the module-level spawns named above: {body}"
        );
    }
}

/// **The vault frame closure returns promptly -- measured by running it, on
/// every screen the window has.**
///
/// See `the_sends_drain_is_at_the_closures_own_statement_level` for the seven
/// rounds of source scanning this replaces and the five mutants that walked
/// through them. The move is from asking what the closure is SPELLED with to
/// asking what the user experiences: the frame came back, or it did not.
///
/// **How a frame that never returns FAILS instead of hanging the suite.**
/// The whole vault window is built and driven on a worker thread, and the
/// test thread waits on a bounded `recv_timeout`. The `Rc<RefCell<_>>` in
/// the closure never crosses a thread boundary -- `build_frame` is CALLED on
/// the worker, so every cell it makes is born there and dies there; the only
/// things that cross are a `Duration` and a `Vec<String>` of painted labels.
/// A frame that spins, deadlocks, joins or reads stdin leaves that worker
/// thread stuck, the `recv_timeout` expires, and the test panics with the
/// budget it blew. The stuck thread is deliberately LEAKED rather than joined
/// -- joining it is exactly the hang this design exists to avoid -- and the
/// test process reaps it on exit.
///
/// **What was missing until this round, and why it mattered.** The first
/// version of this harness drove ONE scenario: `pre_styled: true` over a
/// loader that never answered. That leaves the window on `VaultBodyState::
/// Loading`, whose arm `return`s about a third of the way down the closure --
/// so roughly two thirds of the frame, including *both screens a user
/// actually looks at*, was never executed by any test and was covered by
/// source scanning alone. Two mutants were measured green against it:
///
///  * a sixty-second spin in the first-frame `if !styled { .. }` block, which
///    no test entered because every test passed `pre_styled: true` while
///    `vault_window::run` and `main.rs` both pass `false`. That block is the
///    window's very first painted frame: a freeze there IS the reported
///    dead-window symptom.
///  * a sixty-second spin in the `Vault | Sends` arm -- the loaded window,
///    where the user spends all of their time.
///
/// Both are killed now, by [`the_first_painted_frame_returns_promptly`] and
/// [`the_loaded_vault_returns_promptly`] respectively.
///
/// **Why none of this is vacuous.** A harness that quietly failed to enter
/// the screen it claims to drive would pass against anything, so every
/// scenario carries a POSITIVE CONTROL that the arm really ran, and each one
/// is a fact about the arm that no other arm produces:
///
///  * every scenario -- the load spawn was reached (`build_frame`'s own body)
///    and the sync spawn was reached (inside the closure, past `styled`, past
///    `draw_resize_handles`, past the repaint schedule).
///  * `Loading` -- the spinner's own label is on screen.
///  * the first painted frame -- the harness does NOT call `theme::apply`, so
///    the ONLY way any later frame can lay out a label in the bundled Archivo
///    faces is that the `!styled` block called it. Additionally the
///    single-frame run must NOT reach the auto-sync, which is what proves the
///    early `return` inside that block was taken.
///  * `Unavailable` -- the error page's heading and *the loader's own reason
///    string*, which this test chose, so a heading painted over some other
///    reason is not accepted.
///  * `Vault` -- the fixture item's name (the item list ran) AND a label only
///    the read detail pane paints (the detail pane ran).
///  * `Sends` -- the Sends fetch was spawned, which only the Sends screen
///    does; the Send the stub answered with is on screen, which is the pane's
///    `Ok` arm (the previous round's disclosed survivor M-N3); and the fixture
///    item's name is ABSENT, which is the item list being replaced rather than
///    merely coexisting.
///
/// **Nothing here leaves the process.** The three spawns are stubbed through
/// [`VaultFrameEnv`](crate::vault_window::VaultFrameEnv)'s seam, `server_url` is
/// `None` so no favicon is fetched, `check_breaches` defaults to `false` so
/// no password is ever looked up, the fixture carries no TOTP seed so no code
/// is polled, and the settings path points inside a per-process scratch
/// directory that [`Scratch`] deletes on the way in and on the way out.
#[cfg(test)]
mod frame_promptness {
    use crate::vault_window::frame_env_seam::stubbed;
    use crate::vault_window::{
        build_frame, SendListSender, VaultLoadFailure, VaultLoadRequest,
    };
    use crate::login_ui::{BwStatus, BwStatusDetails};
    use crate::vault_bridge::VaultItem;
    use crate::vault_cache::{VaultCache, VaultSnapshot};
    use eframe::egui;
    use std::cell::{Cell, RefCell};
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// How long a scenario is allowed to take, end to end, including building
    /// the window and egui's font atlas.
    ///
    /// Generous on purpose. The number that matters is the gap between this
    /// and a frame that WAITS: every mutant this harness was measured against
    /// waits sixty seconds, and the slowest scenario here measures well under
    /// a second on the machine this was written on. A budget in that gap
    /// fails the mutants without turning a slow machine red.
    const BUDGET: Duration = Duration::from_secs(20);

    /// How many frames a scenario drives before it looks at the result. More
    /// than one because the closure's first frame and its later ones are
    /// different code: `styled` and `auto_synced` both flip on the first, the
    /// drains run on all of them, and a load answered during `build_frame` is
    /// not applied until the frame after the one that started it.
    const FRAMES: usize = 3;

    /// The window the frames are laid out in. Wide enough for the sidebar,
    /// the item list and the detail pane to all have room: a viewport too
    /// narrow for a panel makes egui cull it, and a culled pane is an arm
    /// that "ran" and painted nothing -- exactly the vacuity the controls
    /// below exist to catch, arrived at by accident.
    const VIEWPORT: egui::Vec2 = egui::vec2(1280.0, 860.0);

    /// The reason [`load_that_fails`] hands back, and the reason
    /// [`the_unavailable_body_returns_promptly`] then requires to be on
    /// screen. Distinctive so that the error page cannot satisfy it with a
    /// canned string of its own.
    const HARNESS_FAILURE: &str = "the harness refused this load on purpose";

    /// The fixture vault's one login. Its name is the item list's positive
    /// control.
    const LOGIN_NAME: &str = "Harness Login";
    /// Its username. **Not a control**, and the reason the two below exist.
    ///
    /// It was one, on the claim that "the item-list row does not paint it".
    /// The row DOES paint it -- `item_list.rs`'s row subtitle -- and the
    /// harness's own painted dump shows this string twice. Measured: with
    /// `draw_read_arm` returning `DetailAction::None` at its top, so the read
    /// pane paints nothing at all, the old control SURVIVED; with
    /// `draw_item_list` returning at its top, it SURVIVED again. Only killing
    /// both together turned it red, which is the whole of "at least one of
    /// the two panes drew something". Kept as the fixture's username because
    /// the item list still needs a username to put in a row.
    const LOGIN_USERNAME: &str = "harness-detail-username";
    /// **The read detail pane's control**: the copy chord drawn beside its
    /// username row, painted by `detail::draw_detail_read` and by nothing
    /// else in this window -- not the item list, not the sidebar, not the
    /// titlebar, and not the edit form, which has no copy affordances at
    /// all. See [`the_loaded_vault_returns_promptly`].
    ///
    /// **It used to be `LOGIN CREDENTIALS`**, the card's heading, and that
    /// stopped being exclusive the day the EDIT form's cards took §8a's
    /// `text-transform: uppercase` and started drawing the same words. The
    /// tests here are about WHICH PANE is on screen, so a control both panes
    /// paint answers nothing -- which is what
    /// [`the_item_editor_returns_promptly`] caught.
    ///
    /// Not the sidebar's `CTRL+K` and not the composer's: this is `CTRL+U`,
    /// and `detail::copy_shortcut_label` is the only thing in this window
    /// that produces it.
    fn detail_pane_only() -> &'static str {
        // v2: the read pane's footer ("Updated recently · ..."), which
        // neither the list nor the editor paints.
        "Updated "
    }
    /// **The item list's control**: its header's `+ New`, which
    /// `draw_item_list` is the only thing in this window that paints. (It was
    /// the search field's hint until the v2 top bar took the search out of
    /// the list.)
    /// **The `DetailMode::Edit` arm's control**: the footer's own Save, which
    /// `draw_detail_edit` is the only thing in this crate that draws.
    ///
    /// It was `detail_edit::form_title`'s `Edit login`, which the form no
    /// longer says: the owner asked for that subtitle to read exactly what the
    /// READ pane's does -- "should be just regular same as on details page
    /// label along with folder" -- so the one string this test used to tell
    /// the two panes apart became a string they share. `Save changes` is the
    /// better sentinel anyway: it is the control that makes this an editor,
    /// and the read pane has no button by that name.
    // v2: both forms' Save says "Save changes"; the header's kind line
    // tells an edit from a create.
    const EDITOR_EDIT_TITLE: &str = "Editing login";
    /// **The `DetailMode::Create` arm's control.**
    ///
    /// It was `detail_edit::form_title`'s `New login`, drawn under the name
    /// box; that line is gone entirely -- the owner: "Login under title -
    /// remove, it will go in a separate block" -- so the string that told the
    /// two arms apart no longer exists on either.
    ///
    /// `detail_edit::TOTP_CREATE_NOTICE` replaces it, and it is a better
    /// sentinel than the heading was: the form draws it exactly when there is
    /// no saved item to hang a one-time code on, which is `creating` itself
    /// rather than a label that happened to follow it. The EDIT arm draws a
    /// real TOTP row there instead, so the two arms still differ by this
    /// string alone.
    const EDITOR_CREATE_TITLE: &str = crate::vault_window::detail_edit::TOTP_CREATE_NOTICE;
    /// **The item row context menu's control.** `item_list::menu_entries`
    /// produces it and `response.context_menu`'s closure is the only thing
    /// that draws it; no pane on this screen has a "Move to folder" of its
    /// own.
    const ROW_MENU_ONLY: &str = crate::vault_window::item_list::MOVE_TO_FOLDER_LABEL;
    /// **The preferences modal's control**: the General section's subtitle,
    /// which `prefs_ui::section_heading` paints and nothing in this window
    /// does. Deliberately NOT `prefs_ui::MODAL_TITLE` ("Preferences"), which
    /// is also the tune button's hover text -- the pointer is resting on that
    /// button when the modal opens, so its tooltip would satisfy a control
    /// that meant to be about the modal.
    // **Read from the page, not transcribed from it.** This was a copy of
    // the General subtitle and it went stale the day that subtitle gained
    // "the shortcut it answers" -- leaving a permanently red test that was
    // about a sentence rather than about the modal it exists to detect.
    // Sourced from `Section::subtitle`, the drift cannot happen again.
    //
    // Slice 7: Settings is a screen now, so this is the v2 General page's
    // subtitle (and the old modal's subtitle is no longer on screen at all).
    fn prefs_modal_only() -> String {
        crate::prefs_ui::settings_v2::Page::General.subtitle().expect("General has a subtitle")
    }
    /// The one Send [`counted_send_list`] hands back, and the Sends screen's
    /// second positive control: a row with this name on it can only have been
    /// painted by `draw_send_pane`'s `Ok` arm.
    const SEND_NAME: &str = "Harness Send";

    /// The vault session this harness's window is opened with -- the one
    /// value `build_frame` is handed for it, so a scenario cannot be
    /// measuring one token while asserting about another.
    ///
    /// Long enough to be an unmistakable substring, and distinct from every
    /// other fixture string here, so
    /// [`the_windows_own_session_is_what_reaches_the_bw_child`] cannot be
    /// satisfied by some other value that happens to travel the same path.
    const HARNESS_SESSION: &str = "harness-session-token";

    /// The failure [`counted_sync`] answers with, and so the reason the sync pill
    /// carries when [`SYNC_PILL_LABEL`] is on screen.
    ///
    /// A FAILED sync, deliberately, and this is the whole of the flake fix -- see
    /// [`SYNC_ANSWERS`] for the defect it closes. Nothing this scenario asserts is
    /// about the sync's OUTCOME: it is about the session token that reached both
    /// `(spawn_sync)` call sites, which is recorded by the stub before it answers
    /// anything at all.
    const HARNESS_SYNC_FAILURE: &str = "the harness failed this sync on purpose";

    /// What the toolbar pill reads once [`counted_sync`]'s answer has been drained:
    /// `sync_pill`'s `(Some(Err(_)), _)` arm, whose label is a CONSTANT.
    ///
    /// Not `sync_pill`'s success arm, whose label is `format!("Synced {}", synced_ago_text(..))`
    /// -- a string built out of `last_sync_at.elapsed()`. Nothing about this
    /// harness's `press_sync` scenario has any wall clock in it now, which is the
    /// point.
    const SYNC_PILL_LABEL: &str = "Sync failed";

    // Counted per THREAD, not per process. Each scenario runs on its own
    // freshly spawned worker and every stub below is called synchronously on
    // that worker (the "spawns" are stubs; they spawn nothing), so a
    // thread-local is exactly the right scope: two scenarios running in
    // parallel under `cargo test` cannot see each other's counts, and a
    // scenario reads its own totals inside `drive` before they cross the
    // channel. A process-wide `AtomicUsize` could only ever support `>= 1`.
    thread_local! {
        static SYNC_SPAWNS: Cell<usize> = const { Cell::new(0) };
        static LOAD_SPAWNS: Cell<usize> = const { Cell::new(0) };
        static SEND_LIST_SPAWNS: Cell<usize> = const { Cell::new(0) };
        /// The session each Sends spawn ARRIVED with, in order. Same scope
        /// and same reasoning as the counters above.
        static SEND_LIST_SESSIONS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        /// The session each `bw sync` spawn ARRIVED with, in order. Same
        /// scope and same reasoning as the counters above, and the reason
        /// it exists is `source_pins::both_sync_call_sites_pass_the_windows_own_session`'s
        /// measured survivor **M-C**.
        static SYNC_SESSIONS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        /// Whether [`counted_sync`] ANSWERS on the channel it is handed.
        ///
        /// Off for every scenario but the one that presses the Sync pill,
        /// and off by default deliberately: an answered sync clears
        /// `sync_in_progress` and relabels the pill, so switching it on for
        /// everybody would change what every other scenario in this module
        /// measures. The pill refuses its own click while
        /// `sync_in_progress`, so the one scenario that presses it cannot
        /// reach that call site without this.
        ///
        /// **The answer is a FAILURE, and that is what un-flaked this** (it was
        /// `Ok(())`, and `the_windows_own_session_is_what_reaches_the_bw_sync_child`
        /// redded intermittently under a parallel suite for about a day). A
        /// SUCCESSFUL sync makes `run`'s sync drain start a forced vault reload --
        /// and it starts it through `spawn_vault_load` DIRECTLY, not through the
        /// `spawn_load` seam this harness stubs, so that one load is real. It dials
        /// the deliberately dead `http://127.0.0.1:1` bridge this harness builds the
        /// cache on, spends `vault_bridge::CONNECT_TIMEOUT` (3s) getting nowhere, and
        /// reports `VaultLoadFailure::Refresh`; `apply_vault_load_result` then
        /// OVERRIDES `sync_status` from `Some(Ok(()))` to `Some(Err(..))`, because a
        /// "Synced just now" pill over a vault that was never refreshed is a lie it
        /// exists to correct. So the pill turned from "Synced just now" into
        /// "Sync failed" partway through the scenario, and whether that happened
        /// before or after the frame the pill is located on was a pure race between
        /// this module's frame loop and a three-second network timeout on a detached
        /// thread. Idle, the frames cost ~0.8s and won; under `cargo test -j 8` they
        /// cost seconds and lost. Measured on `0fec1e9`: 11 reds in 40 runs of this
        /// module under CPU contention, every one of them
        /// `the toolbar's sync pill painted no "Synced just now" to press ... ["Sync
        /// failed", ..]`; and with a 5s settle forced in before the locate, 5 reds
        /// in 5, which is the same race decided the other way.
        ///
        /// A failed sync takes the `else` of that `if result.is_ok()`, so **no load
        /// is spawned at all** and no thread outlives the frame that made it. The
        /// pill's label is then a constant ([`SYNC_PILL_LABEL`]) rather than one
        /// built out of `last_sync_at.elapsed()`. Neither the count nor the sessions
        /// this scenario asserts is about the sync's outcome -- `counted_sync`
        /// records the token it was handed BEFORE it answers anything -- and the
        /// pill's click gate is `!sync_in_progress`, which a failure clears exactly
        /// as a success does. So the second `(spawn_sync)` call site is still
        /// reached, by the one control that reaches it, and is still asserted on.
        static SYNC_ANSWERS: Cell<bool> = const { Cell::new(false) };
    }

    fn bump(counter: &'static std::thread::LocalKey<Cell<usize>>) {
        counter.with(|c| c.set(c.get() + 1));
    }

    fn read(counter: &'static std::thread::LocalKey<Cell<usize>>) -> usize {
        counter.with(Cell::get)
    }

    /// Stands in for `spawn_vault_sync`, which shells out to `bw sync`.
    ///
    /// It RECORDS the session it was handed, for the same reason
    /// [`counted_send_list`] does: `(spawn_sync)(sync_tx.clone(),
    /// String::new())` at both call sites was measured green on `c92c00c`
    /// at 2101 lib / 217 bin / 0 failed, and every `bw sync` then ran with
    /// `BW_SESSION=""`, which a real vault answers `Locked`. Recorded and
    /// not asserted here: this runs inside the frame, where a panic is an
    /// eframe panic rather than a test failure with a message. See
    /// [`the_windows_own_session_is_what_reaches_the_bw_sync_child`].
    fn counted_sync(tx: mpsc::Sender<Result<(), String>>, session_token: String) {
        bump(&SYNC_SPAWNS);
        SYNC_SESSIONS.with(|s| s.borrow_mut().push(session_token));
        // Synchronous, not spawned, so the answer is on the channel before
        // the drain three hundred lines further down the same frame reads
        // it -- which is what makes the pill clickable on a fixed frame
        // rather than on a race. Off unless the scenario asks, and a
        // FAILURE when it is asked -- see [`SYNC_ANSWERS`] for the race a
        // successful answer started, on a thread that outlived the frame.
        if SYNC_ANSWERS.with(Cell::get) {
            let _ = tx.send(Err(HARNESS_SYNC_FAILURE.to_string()));
        }
    }

    /// Stands in for `send_fetch_thread::spawn_send_list`, which runs a real
    /// `bw send list` on a background thread.
    ///
    /// It **answers**, for the same reason [`load_that_answers`] does: a
    /// silent stub leaves `send_fetch.result` at `None`, `pane_state` on its
    /// "still asking" branch, and the pane's `Ok` arm -- the rows a user
    /// actually reads -- unreachable by any test. That was the previous
    /// round's disclosed survivor **M-N3**, a sleep in exactly that arm.
    ///
    /// Synchronous, not spawned, so the answer is on the channel before the
    /// next frame drains it and the frame count is fixed rather than a race.
    fn counted_send_list(
        _ctx: egui::Context,
        tx: SendListSender,
        generation: u64,
        session: zeroize::Zeroizing<String>,
    ) {
        bump(&SEND_LIST_SPAWNS);
        // Recorded, not asserted here: this stub runs inside the frame, and
        // a panic in there is an eframe panic rather than a test failure with
        // a message. See `the_windows_own_session_is_what_reaches_the_bw_child`.
        SEND_LIST_SESSIONS.with(|s| s.borrow_mut().push(session.to_string()));
        let _ = tx.send((
            generation,
            Ok(vec![crate::send::SendSummary {
                id: "harness-send".to_string(),
                name: SEND_NAME.to_string(),
                access_url: "https://send.example.invalid/harness".to_string(),
                // Far enough out that no clock this test could run under
                // makes it expired, which would be a different row.
                deletion_date: "2999-01-01T00:00:00.000Z".to_string(),
                is_file: false,
                // Untouched, so the harness row is `Waiting` under any clock.
                max_access_count: None,
                access_count: 0,
                disabled: false,
                expiration_date: String::new(),
                has_password: false,
            }]),
        ));
    }

    /// Stands in for `spawn_vault_load`, which talks to `bw serve` over HTTP.
    /// Sends nothing back, so the window stays on its loading branch -- which
    /// is the state that reaches the auto-sync and every drain, and reaches
    /// no row, no favicon fetch and no breach lookup.
    fn load_that_never_answers(
        _cache: Arc<VaultCache>,
        _tx: mpsc::Sender<(u64, Result<VaultSnapshot, VaultLoadFailure>)>,
        _request: VaultLoadRequest,
    ) {
        bump(&LOAD_SPAWNS);
    }

    /// A loader that ANSWERS, which is what it takes to get the window off
    /// its spinner and onto the two screens a user looks at.
    ///
    /// Synchronous on the caller's thread -- deliberately. The real one
    /// spawns; this one does not need to, and not spawning means the answer
    /// is on the channel before the first frame runs, so the frame count a
    /// scenario needs is fixed rather than a race. It carries the request's
    /// own `generation`, because `apply_vault_load_result` drops anything
    /// else as superseded and the window would sit on the spinner forever --
    /// which the controls would then catch, but as a confusing failure.
    fn load_that_answers(
        _cache: Arc<VaultCache>,
        tx: mpsc::Sender<(u64, Result<VaultSnapshot, VaultLoadFailure>)>,
        request: VaultLoadRequest,
    ) {
        bump(&LOAD_SPAWNS);
        let _ = tx.send((request.generation, Ok(harness_vault())));
    }

    /// The same, for a load that gave up. `Refresh` and not `Superseded`:
    /// the latter is the vault-session-is-gone path, which tears the window
    /// down rather than drawing the error page this scenario is about.
    fn load_that_fails(
        _cache: Arc<VaultCache>,
        tx: mpsc::Sender<(u64, Result<VaultSnapshot, VaultLoadFailure>)>,
        request: VaultLoadRequest,
    ) {
        bump(&LOAD_SPAWNS);
        let _ = tx.send((
            request.generation,
            Err(VaultLoadFailure::Refresh(HARNESS_FAILURE.to_string())),
        ));
    }

    /// Two items and no folders.
    ///
    /// Built through `serde` rather than by naming fields, so a `VaultItem`
    /// that grows one does not break this fixture -- and so the fixture is
    /// the same shape `bw serve` actually sends. No `totp`, so no code is
    /// polled; no `uris`, so nothing has a host a favicon could be fetched
    /// for even if `server_url` were set.
    fn harness_vault() -> VaultSnapshot {
        let item = |value: serde_json::Value| -> VaultItem {
            serde_json::from_value(value).expect("the harness fixture is not a `VaultItem`")
        };
        VaultSnapshot {
            items: vec![
                item(serde_json::json!({
                    "id": "harness-login",
                    "name": LOGIN_NAME,
                    "type": 1,
                    "login": { "username": LOGIN_USERNAME, "password": "harness-password" },
                })),
                item(serde_json::json!({
                    "id": "harness-note",
                    "name": "Harness Note",
                    "type": 2,
                    "notes": "nothing secret lives in a test fixture",
                })),
            ],
            folders: Vec::new(),
        }
    }

    /// A per-process scratch directory, empty on entry and **removed on the
    /// way out**.
    ///
    /// The removal is the point. `FillStats::new` and the icons path both
    /// create this directory, and the first version of this harness never
    /// deleted it -- one abandoned `%TEMP%\deskwarden-frame-harness-<pid>`
    /// per test process, forever. It is created and destroyed by the TEST
    /// thread, around the worker, so a worker left stuck by a mutant does not
    /// leave the directory behind either.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("deskwarden-frame-harness-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// One end-to-end run of the real window: what it is handed, and how many
    /// frames it is driven for.
    #[derive(Clone, Copy)]
    struct Scenario {
        /// What `build_frame`'s `pre_styled` is handed. `false` is what
        /// production passes, and it is the *only* way into the `!styled`
        /// block -- see [`the_first_painted_frame_returns_promptly`].
        pre_styled: bool,
        /// The stub `VaultFrameEnv::load` is built from.
        load: crate::vault_window::VaultLoadSpawner,
        /// How many frames to drive before reading the result.
        frames: usize,
        /// Whether to press the sidebar's **Sends** row partway through. The
        /// only way into `VaultBodyState::Sends`: `sends_selected` starts
        /// `false` and `draw_sidebar` is the sole thing that writes it, so
        /// this arm cannot be reached except by clicking.
        press_sends: bool,
        /// Whether to press the read detail pane's **Edit** button once the
        /// vault is up. The only producer of `DetailAction::Edit`, which is
        /// the only thing that writes `DetailMode::Edit` -- so, like the
        /// Sends row, there is no back door and this drives the sequence of
        /// frames a user's click produces.
        press_edit: bool,
        /// Whether to press the titlebar's **Preferences** control (the tune
        /// mark), the only writer of the `prefs` cell and so the only way
        /// into the modal block at the very end of the closure.
        press_prefs: bool,
        /// Whether to send **Ctrl+N**, the only other producer of
        /// `DetailMode::Create` besides the sidebar's own new-item menu, and
        /// the one that needs no control located on screen first.
        press_ctrl_n: bool,
        /// Whether to press the toolbar's **Sync** status pill, the second
        /// of the two `VaultFrameEnv::sync` call sites -- the first being
        /// the auto-sync every scenario already runs on its first real
        /// frame. Turning this on also turns [`SYNC_ANSWERS`] on, because
        /// `theme::status_pill_button(..).clicked() && !sync_in_progress`
        /// is the production gate and an unanswered auto-sync never lets
        /// go of `sync_in_progress`. What that answer SAYS, and why it is a
        /// failure rather than a success, is [`SYNC_ANSWERS`]'s own doc.
        press_sync: bool,
        /// Whether to RIGHT-click the fixture login's row, which is the only
        /// way into `item_list.rs`'s `response.context_menu` closure --
        /// measured, a sixty-second spin in it survived the whole previous
        /// harness.
        press_row_menu: bool,
    }

    impl Scenario {
        /// The shape every scenario starts from: production's `pre_styled`,
        /// a loader that answers, [`FRAMES`] frames, no click.
        fn new() -> Self {
            Self {
                pre_styled: false,
                load: load_that_answers,
                frames: FRAMES,
                press_sends: false,
                press_edit: false,
                press_prefs: false,
                press_ctrl_n: false,
                press_sync: false,
                press_row_menu: false,
            }
        }
    }

    /// What crosses back from the worker. Every field is `Send`; not one
    /// `Rc` or `egui::Context` is in here, which is what keeps the closure's
    /// cells on the thread that made them.
    struct Outcome {
        elapsed: Duration,
        /// Every label painted on the LAST frame driven.
        painted: Vec<String>,
        sync_spawns: usize,
        load_spawns: usize,
        send_list_spawns: usize,
        /// The session each Sends spawn was handed, in order.
        send_list_sessions: Vec<String>,
        /// The session each `bw sync` spawn was handed, in order.
        sync_sessions: Vec<String>,
        /// The item list's header `+` was drawn on the last frame: the list
        /// alone draws it, so this is "`draw_item_list` ran".
        list_drew: bool,
    }

    impl Outcome {
        fn painted(&self, needle: &str) -> bool {
            self.painted.iter().any(|label| label.contains(needle))
        }

        /// Asserts `needle` is on screen, printing what WAS on screen if it
        /// is not -- a positive control that fails silently is worth nothing.
        #[track_caller]
        fn expect_painted(&self, needle: &str, why: &str) {
            assert!(
                self.painted(needle),
                "{why}: nothing on the last frame painted {needle:?}. What was painted: {:?}",
                self.painted
            );
        }
    }

    /// The two ways [`within`] fails, kept apart.
    ///
    /// They used to be one `Err(())`, and every failure therefore read "did
    /// not come back within 20s -- either one frame is WAITING ... or the
    /// frame panicked". A panic *arrived* as a timeout because the only
    /// signal was the sender being dropped, so an epaint panic in the frame
    /// burned the whole budget and then reported the wrong diagnosis first.
    /// The panic is caught on the worker now, so the report is immediate and
    /// says which of the two happened.
    #[derive(Debug)]
    enum Halt {
        /// The budget ran out. The worker is still running; see this module's
        /// doc for why it is left that way.
        Timeout,
        /// The body unwound, and this is what it said.
        Panicked(String),
    }

    /// What a caught panic payload actually said, for the two payload types
    /// `panic!` produces. Anything else is a type this harness cannot name,
    /// and saying so beats printing nothing.
    fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
        if let Some(message) = payload.downcast_ref::<&'static str>() {
            (*message).to_string()
        } else if let Some(message) = payload.downcast_ref::<String>() {
            message.clone()
        } else {
            "a panic payload that is neither `&str` nor `String`".to_string()
        }
    }

    /// Runs `work` on its own thread and gives it `budget` to answer.
    ///
    /// `Err(Halt::Timeout)` is "it did not answer in time", and the thread is
    /// left running -- see this module's doc. `Err(Halt::Panicked(_))` is the
    /// body unwinding, caught on the worker so it is reported the moment it
    /// happens rather than at the end of the budget.
    fn within<T: Send + 'static>(
        budget: Duration,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, Halt> {
        let (tx, rx) = mpsc::channel::<Result<T, String>>();
        std::thread::Builder::new()
            .name("vault-frame-harness".to_string())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                // `AssertUnwindSafe` because `work` is a closure this module
                // wrote, run on a thread that is thrown away either way:
                // nothing it could leave half-written outlives the catch.
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                    .map_err(panic_message);
                let _ = tx.send(outcome);
            })
            .expect("could not start the harness thread");
        match rx.recv_timeout(budget) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(message)) => Err(Halt::Panicked(message)),
            // The sender dropped without sending is only reachable if the
            // catch itself failed to run; reported as the timeout it is
            // indistinguishable from.
            Err(_) => Err(Halt::Timeout),
        }
    }

    fn collect_labelled_rects(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(text) => {
                out.push((text.galley.text().to_string(), text.visual_bounding_rect()))
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_labelled_rects(shape, out);
                }
            }
            _ => {}
        }
    }

    /// The centre of the label reading exactly `needle` on `output`, or a
    /// failure naming everything that WAS painted.
    ///
    /// Exact equality, not `contains`: "Edit" as a substring matches the
    /// editor's own "Edit login" heading, and a scenario that clicked the
    /// heading it was supposed to produce would be a click on nothing dressed
    /// up as a driven arm.
    #[track_caller]
    fn locate_label(output: &egui::FullOutput, needle: &str, owner: &str) -> egui::Pos2 {
        let labels = labels_of(output);
        labels
            .iter()
            .find(|(text, _)| text == needle)
            .map(|(_, rect)| rect.center())
            .unwrap_or_else(|| {
                panic!(
                    "{owner} painted no {needle:?} to press, so this scenario cannot reach \
                     what it is about at all. What was painted: {:?}",
                    labels.iter().map(|(t, _)| t).collect::<Vec<_>>()
                )
            })
    }

    fn labels_of(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
        let mut out = Vec::new();
        for clipped in &output.shapes {
            collect_labelled_rects(&clipped.shape, &mut out);
        }
        out
    }

    /// Builds the real vault window and drives `scenario` through a headless
    /// `egui::Context`, reporting how long that took and what ended up on
    /// screen.
    ///
    /// Everything is built HERE, on whatever thread this runs on, because the
    /// frame closure is full of `Rc` and cannot be moved between threads.
    /// `VaultFrameHandles::finish` is deliberately NOT called: it writes the
    /// window geometry to `settings.json`, and this test owns no real one.
    ///
    /// **`theme::apply` is never called by the harness.** The closure's own
    /// `!styled` block calls it, and letting that be the only call is what
    /// turns "the first painted frame ran" into something a test can
    /// observe rather than assume: without it, the bundled Archivo families
    /// do not exist and the first label this window lays out panics inside
    /// epaint. Scenarios that hand `pre_styled: true` therefore run one
    /// throwaway frame against an empty `Ui` first, exactly as `sidebar.rs`
    /// and `detail.rs` do, and call it themselves.
    fn drive(scenario: Scenario, scratch: &std::path::Path) -> Outcome {
        // Before the first frame, because the auto-sync fires inside it.
        SYNC_ANSWERS.with(|c| c.set(scenario.press_sync));
        let (_options, mut frame_fn, handles) = build_frame(
            // A base URL nothing listens on. It is never dialled anyway --
            // the only thing that would dial it is the load spawn, and that
            // is one of the stubs above.
            Arc::new(VaultCache::new(crate::vault_bridge::VaultBridge::new(
                "http://127.0.0.1:1",
            ))),
            crate::fill_stats::FillStats::new(scratch.join("fill-stats.json")),
            // `Ready`, so no `bw status` channel and no drain waiting on one.
            BwStatusDetails {
                status: BwStatus::Unlocked,
                user_email: Some("harness@example.invalid".to_string()),
                // `None`, so no favicon is fetched for any host.
                server_url: None,
            },
            HARNESS_SESSION.to_string(),
            scratch.join("icons"),
            // `Never`, so the auto-lock countdown cannot end the session
            // underneath the measurement.
            crate::settings::AutoLock::Never,
            // The load spawn is stubbed, so this only says the readiness wait
            // would have been skipped.
            true,
            None,
            scenario.pre_styled,
            stubbed(
                counted_sync,
                scenario.load,
                counted_send_list,
                // Under the scratch directory, so no frame reads or writes
                // the real `%APPDATA%\Deskwarden`. Absent on disk, so
                // `Settings::load` returns the default -- whose
                // `check_breaches` is `false`, which is why a fixture with a
                // real password looks nothing up.
                Some(scratch.join("settings.json")),
            ),
        );
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, VIEWPORT)),
            ..Default::default()
        };
        if scenario.pre_styled {
            // Somebody else owns this window's first frame, so somebody else
            // called `theme::apply` -- three stages before handing the frame
            // over. Modelled the way the other painted-output tests in this
            // crate model it: a throwaway frame, then the call, then another
            // throwaway so the families exist from the next frame on.
            let _ = ctx.run_ui(input(), |_ui| {});
            crate::theme::apply(&ctx);
            let _ = ctx.run_ui(input(), |_ui| {});
        }
        let started = Instant::now();
        let mut output = ctx.run_ui(input(), |ui| frame_fn(ui));
        for _ in 1..scenario.frames {
            output = ctx.run_ui(input(), |ui| frame_fn(ui));
        }
        // A press AND a release is what egui counts as a click, and the frame
        // that locates a control cannot be the frame that clicks it.
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let click = |ctx: &egui::Context,
                     frame_fn: &mut dyn FnMut(&mut egui::Ui),
                     pos: egui::Pos2| {
            let _ = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::PointerMoved(pos), button(pos, true)],
                    ..input()
                },
                |ui| frame_fn(ui),
            );
            let _ = ctx.run_ui(
                egui::RawInput { events: vec![button(pos, false)], ..input() },
                |ui| frame_fn(ui),
            );
        };
        if scenario.press_sync {
            // The pill is the only control that reaches the SECOND
            // `(spawn_sync)` call site. It is found by the words it paints
            // once the auto-sync has been answered and drained --
            // `sync_pill`'s `(Some(Err(_)), _)` arm, which is the arm
            // [`SYNC_ANSWERS`] puts the window in and whose label is a
            // constant. This line USED to look for the success arm's
            // "Synced just now", and that arm's label is not stable for the
            // life of the scenario: see [`SYNC_ANSWERS`].
            let pos = locate_label(&output, SYNC_PILL_LABEL, "the toolbar's sync pill");
            click(&ctx, &mut *frame_fn, pos);
            output = ctx.run_ui(input(), |ui| frame_fn(ui));
        }
        if scenario.press_sends {
            // The Sends screen is the gear menu's first row: two clicks, the
            // gear and then the row, exactly as it is for a user.
            let gear = ctx
                .read_response(crate::vault_window::top_bar::gear_id())
                .map(|r| r.rect.center())
                .unwrap_or_else(|| panic!("the top bar drew no Settings gear to open the menu with"));
            click(&ctx, &mut *frame_fn, gear);
            let _ = ctx.run_ui(input(), |ui| frame_fn(ui));
            output = ctx.run_ui(input(), |ui| frame_fn(ui));
            let pos = locate_label(&output, crate::vault_window::sidebar::SENDS_ROW_LABEL, "the gear menu");
            click(&ctx, &mut *frame_fn, pos);
            // Two more settled frames, so what is read below is the Sends
            // screen at rest rather than the frame the click landed on: the
            // fetch is started by the frame that first draws the screen, and
            // its answer is not drained until the frame after that.
            let _ = ctx.run_ui(input(), |ui| frame_fn(ui));
            output = ctx.run_ui(input(), |ui| frame_fn(ui));
        }
        if scenario.press_edit {
            // Edit lives inside the read pane's OVERFLOW MENU, at the user's
            // direction -- so reaching it is two clicks, exactly as it is for
            // a user. The kebab paints no text either; `kebab_dots` finds it
            // the same way `tune_icons` finds the tune mark, and
            // `theme::kebab_button` has exactly one production call site (the
            // one being pressed here), so "the first mark found" is not a
            // guess.
            // v2: Edit is a button on the header's action row.
            let pos = locate_label(&output, "Edit", "the read pane's action row");
            click(&ctx, &mut *frame_fn, pos);
            // The click is applied by the frame after the release, and the
            // editor is drawn by the frame after that.
            let _ = ctx.run_ui(input(), |ui| frame_fn(ui));
            output = ctx.run_ui(input(), |ui| frame_fn(ui));
        }
        if scenario.press_ctrl_n {
            let key = |pressed| egui::Event::Key {
                key: egui::Key::N,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            };
            // `RawInput::modifiers` as well as the event's: the closure asks
            // `i.modifiers.ctrl && i.key_pressed(N)`, and `modifiers` is the
            // frame's own held-key state rather than anything derived from
            // the event list. Setting only the event's leaves Ctrl+N reading
            // as a bare N, which is nothing at all.
            let _ = ctx.run_ui(
                egui::RawInput {
                    events: vec![key(true)],
                    modifiers: egui::Modifiers::CTRL,
                    ..input()
                },
                |ui| frame_fn(ui),
            );
            let _ = ctx.run_ui(
                egui::RawInput { events: vec![key(false)], ..input() },
                |ui| frame_fn(ui),
            );
            output = ctx.run_ui(input(), |ui| frame_fn(ui));
        }
        if scenario.press_row_menu {
            let pos = locate_label(&output, LOGIN_NAME, "the item list");
            let secondary = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: Default::default(),
            };
            let _ = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::PointerMoved(pos), secondary(true)],
                    ..input()
                },
                |ui| frame_fn(ui),
            );
            let _ = ctx.run_ui(
                egui::RawInput { events: vec![secondary(false)], ..input() },
                |ui| frame_fn(ui),
            );
            output = ctx.run_ui(input(), |ui| frame_fn(ui));
        }
        if scenario.press_prefs {
            // The top bar's gear menu's Settings row: the gear first, then the
            // row, found by its label like every other control here. Its
            // click is answered on the next frame (a shell request), hence
            // the extra frame below.
            let gear = ctx
                .read_response(crate::vault_window::top_bar::gear_id())
                .map(|r| r.rect.center())
                .unwrap_or_else(|| panic!("the top bar drew no Settings gear to open the menu with"));
            click(&ctx, &mut *frame_fn, gear);
            let _ = ctx.run_ui(input(), |ui| frame_fn(ui));
            output = ctx.run_ui(input(), |ui| frame_fn(ui));
            let label = crate::vault_window::sidebar::SETTINGS_ROW_LABEL;
            let rect = labels_of(&output)
                .into_iter()
                .find(|(text, _)| text == label)
                .map(|(_, rect)| rect)
                .unwrap_or_else(|| {
                    panic!(
                        "the gear menu painted no {label:?} row to press, so this scenario cannot \
                         open the preferences modal at all. What was painted: {:?}",
                        labels_of(&output).into_iter().map(|(t, _)| t).collect::<Vec<_>>()
                    )
                });
            click(&ctx, &mut *frame_fn, rect.center());
            let _ = ctx.run_ui(input(), |ui| frame_fn(ui));
            let _ = ctx.run_ui(input(), |ui| frame_fn(ui));
            output = ctx.run_ui(input(), |ui| frame_fn(ui));
        }
        let elapsed = started.elapsed();
        let outcome = Outcome {
            elapsed,
            painted: labels_of(&output).into_iter().map(|(text, _)| text).collect(),
            sync_spawns: read(&SYNC_SPAWNS),
            load_spawns: read(&LOAD_SPAWNS),
            send_list_spawns: read(&SEND_LIST_SPAWNS),
            send_list_sessions: SEND_LIST_SESSIONS.with(|s| s.borrow().clone()),
            sync_sessions: SYNC_SESSIONS.with(|s| s.borrow().clone()),
            list_drew: ctx.read_response(crate::vault_window::item_list::new_button_id()).is_some(),
        };
        drop(frame_fn);
        drop(handles);
        outcome
    }

    /// Runs `scenario` under [`BUDGET`] and reports a timeout as the failure
    /// this whole design exists to produce instead of a hang.
    ///
    /// `tag` names the scratch directory so two scenarios running in parallel
    /// cannot delete each other's, and appears in the failure message.
    fn measured(tag: &'static str, scenario: Scenario) -> Outcome {
        let scratch = Scratch::new(tag);
        let path = scratch.0.clone();
        let outcome = within(BUDGET, move || drive(scenario, &path)).unwrap_or_else(|halt| match halt
        {
            Halt::Panicked(message) => panic!(
                "the {tag} scenario's {} frames of the vault window PANICKED: {message}. Not a \
                 timeout -- this is reported the moment it happens rather than after \
                 {BUDGET:?}, which is what it used to cost to find out",
                scenario.frames
            ),
            Halt::Timeout => panic!(
                "the {tag} scenario's {} frames of the vault window did not come back within \
                 {BUDGET:?}. One frame is WAITING -- on a channel, a lock, a thread, a \
                 process, a file handle, a busy spin, anything at all; the user cannot tell \
                 those apart and neither does this test. (It is NOT a panic: a panic is \
                 caught and reported as one.) This is the whole property: the eframe thread \
                 is the only thread this window has, and a frame that does not return is a \
                 frozen window, no repaint and no input, for as long as it takes",
                scenario.frames
            ),
        });
        assert!(
            outcome.elapsed < BUDGET,
            "control: the {tag} scenario reported {:?}, which is not inside the budget it was \
             admitted under",
            outcome.elapsed
        );
        assert!(
            outcome.load_spawns >= 1,
            "the {tag} scenario built the window without reaching the initial vault load, so \
             it is not measuring `build_frame`'s body at all"
        );
        outcome
    }

    /// The control every scenario that means to run a whole frame shares: the
    /// auto-sync sits inside the closure past the `styled` guard, past
    /// `draw_resize_handles` and past the repaint schedule, so reaching it is
    /// proof the frame body was entered rather than returned out of.
    #[track_caller]
    fn assert_the_body_was_entered(tag: &str, outcome: &Outcome) {
        assert!(
            outcome.sync_spawns >= 1,
            "the {tag} scenario ran its frames without reaching the auto-sync, which sits \
             inside the closure past the `styled` guard, `draw_resize_handles` and the \
             repaint schedule. Whatever those frames measured, it was not the closure's body \
             -- this test would be green against a closure that waited for a minute further \
             down"
        );
    }

    /// **The loading screen returns promptly.** The original scenario, kept
    /// byte-for-byte in behaviour: a loader that never answers leaves the
    /// window on `VaultBodyState::Loading`, which is the state that reaches
    /// the auto-sync and every drain.
    ///
    /// Positive control: the spinner's own label is on screen, so the frame
    /// really did take the `Loading` arm and not one of the other three.
    #[test]
    fn the_loading_screen_returns_promptly() {
        let outcome = measured(
            "loading",
            Scenario { pre_styled: true, load: load_that_never_answers, ..Scenario::new() },
        );
        assert_the_body_was_entered("loading", &outcome);
        outcome.expect_painted(
            "Loading your vault",
            "the loading scenario did not reach the `VaultBodyState::Loading` arm",
        );
    }

    /// **The window's FIRST PAINTED FRAME returns promptly** -- the one
    /// production actually gets, and the one no test entered until now.
    ///
    /// `vault_window::run` and `main.rs`'s `RealVaultOps` path both pass
    /// `pre_styled: false`, so on a fresh window the very first frame runs
    /// the `if !styled { .. }` block: it paints the background, applies the
    /// theme, rounds the window's corners, raises it, and returns. **M-X1**,
    /// a sixty-second spin inserted into that block, was measured green
    /// against the previous harness at 2076 lib + 217 bin, because every
    /// scenario there handed `pre_styled: true` and the block was dead code
    /// to the whole suite. A freeze there is the reported dead-window
    /// symptom exactly: the window appears and never draws anything else.
    ///
    /// **Two positive controls, and they point in opposite directions.**
    ///
    ///  * ONE frame must NOT reach the auto-sync. The `!styled` block ends in
    ///    a `return`, so a single frame that got past it would mean the block
    ///    was skipped and this test is not driving what it says it is.
    ///  * FOUR frames must reach it, and must paint the vault. The harness
    ///    never calls `theme::apply` on this path, so the only call is the
    ///    one inside the block -- and without it, the first label this window
    ///    lays out panics inside epaint. A green run is therefore a statement
    ///    that the block's body executed, not merely that the branch was
    ///    taken.
    #[test]
    fn the_first_painted_frame_returns_promptly() {
        let styling = measured("first-frame", Scenario { frames: 1, ..Scenario::new() });
        assert_eq!(
            styling.sync_spawns, 0,
            "the window's first frame with `pre_styled: false` reached the auto-sync, so it \
             did not take the `if !styled` branch and return -- this test is no longer \
             driving the first painted frame, and M-X1 has nothing looking at it"
        );

        let settled = measured("first-frame-settled", Scenario { frames: 4, ..Scenario::new() });
        assert_the_body_was_entered("first-frame-settled", &settled);
        settled.expect_painted(
            LOGIN_NAME,
            "the frames after the styling frame painted no vault, so the `!styled` block \
             either never ran or never handed over",
        );
    }

    /// **The loaded vault window returns promptly** -- item list AND detail
    /// pane, the screen the user spends all their time on.
    ///
    /// This is the `VaultBodyState::Vault | VaultBodyState::Sends => {}` arm
    /// and everything below it, which is the majority of the closure by line
    /// count and was unreachable while the harness's only loader stayed
    /// silent. **M-X2**, a sixty-second spin in that arm, was measured green
    /// against the previous harness at 2076 lib + 217 bin.
    ///
    /// Positive controls, one per pane, because "the arm ran" and "both panes
    /// drew" are different claims and only the second is worth having:
    ///
    ///  * `Outcome::list_drew`, the list header's `+` -- `draw_item_list` ran.
    ///  * [`detail_pane_only`], the LOGIN CREDENTIALS card's heading -- the
    ///    read detail pane ran.
    ///
    /// **Both were vacuous before.** They were the fixture's name and its
    /// USERNAME, on the claim that the list row does not paint the username.
    /// It does, as its subtitle. Measured: an early return at the top of
    /// `draw_read_arm` SURVIVED, an early return at the top of
    /// `draw_item_list` SURVIVED, and only both together were caught -- so
    /// this test asserted nothing more than "at least one of the two panes
    /// drew the fixture item". The two strings above are each produced by
    /// exactly one of the panes, and each mutant now fails ALONE.
    #[test]
    fn the_loaded_vault_returns_promptly() {
        let outcome = measured("vault", Scenario::new());
        assert_the_body_was_entered("vault", &outcome);
        assert!(
            outcome.list_drew,
            "the loaded window drew no list header +, so `draw_item_list` never drew -- the + \
             is the one thing on that half of the screen the detail pane cannot produce"
        );
        outcome.expect_painted(
            detail_pane_only(),
            "the loaded window painted no LOGIN CREDENTIALS card, so the READ DETAIL PANE \
             never drew -- the list alone is half this screen, and a frame that waits in the \
             pane beside it is the same frozen window",
        );
    }

    /// **The item EDITOR returns promptly** -- `DetailMode::Edit`, reached
    /// the only way a user can reach it: by pressing the read pane's Edit
    /// button.
    ///
    /// This arm and the one below sit in `mod.rs` 2716..3241, the largest
    /// blind region the coverage instrumentation found: 525 consecutive
    /// lines, 22% of the closure, not one statement of which any scenario
    /// executed. Measured against the previous harness, a sixty-second spin
    /// at the top of each of the two editor arms SURVIVED -- 7 passed in
    /// 0.45s.
    ///
    /// Two positive controls:
    ///
    ///  * [`EDITOR_EDIT_TITLE`] is on screen. Only `draw_detail_edit` with
    ///    `creating: false` paints it, and the button that was pressed reads
    ///    "Edit" alone, so the click really did change the mode.
    ///  * [`detail_pane_only`] is NOT. The editor REPLACES the read pane; a
    ///    window showing both would mean the press landed somewhere else and
    ///    this test measured the read arm over again.
    #[test]
    fn the_item_editor_returns_promptly() {
        let outcome = measured("edit", Scenario { press_edit: true, ..Scenario::new() });
        assert_the_body_was_entered("edit", &outcome);
        outcome.expect_painted(
            EDITOR_EDIT_TITLE,
            "the Edit button was pressed and no edit form is on screen, so `DetailMode::Edit` \
             was never entered and this test is measuring the read pane again",
        );
        assert!(
            !outcome.painted(detail_pane_only()),
            "the edit form is up and the read pane's {:?} control is still \
             painted, so the pane was not replaced -- the click did not take. What was \
             painted: {:?}",
            detail_pane_only(),
            outcome.painted
        );
    }

    /// **The new-item form returns promptly** -- `DetailMode::Create`,
    /// reached by Ctrl+N, which `mod.rs`'s keyboard block is the only
    /// producer of besides the sidebar's own menu.
    ///
    /// Controls mirror the editor's, in the other direction:
    ///
    ///  * [`EDITOR_CREATE_TITLE`] is on screen -- `draw_detail_edit` with
    ///    `creating: true`, which only the `Create` arm passes.
    ///  * [`EDITOR_EDIT_TITLE`] is NOT, which is what separates this arm from
    ///    the one above. The two differ by a single `bool` and every other
    ///    label on the form is shared, so without this the two scenarios
    ///    would be the same test written twice.
    #[test]
    fn the_new_item_form_returns_promptly() {
        let outcome = measured("create", Scenario { press_ctrl_n: true, ..Scenario::new() });
        assert_the_body_was_entered("create", &outcome);
        outcome.expect_painted(
            EDITOR_CREATE_TITLE,
            "Ctrl+N was pressed and no new-item form is on screen, so `DetailMode::Create` \
             was never entered",
        );
        assert!(
            !outcome.painted(EDITOR_EDIT_TITLE),
            "the form on screen is the EDIT form, not the create form -- this scenario is \
             measuring the arm the test above already measures. What was painted: {:?}",
            outcome.painted
        );
    }

    /// **The item row's context menu returns promptly.**
    ///
    /// `item_list.rs`'s `response.context_menu` closure, which builds and
    /// draws every per-row command. Nothing right-clicked a row until now, so
    /// a sixty-second spin at the top of that closure was measured green
    /// against the whole previous suite -- and a menu that never comes back
    /// freezes the window under it, because it is drawn by the same frame.
    ///
    /// Positive control: [`ROW_MENU_ONLY`], an entry that exists nowhere but
    /// in that menu. The row itself, the detail pane and the sidebar all stay
    /// on screen while a context menu is up, so nothing weaker would
    /// distinguish "the menu opened" from "the right-click did nothing".
    #[test]
    fn the_item_row_menu_returns_promptly() {
        let outcome = measured("row-menu", Scenario { press_row_menu: true, ..Scenario::new() });
        assert_the_body_was_entered("row-menu", &outcome);
        outcome.expect_painted(
            ROW_MENU_ONLY,
            "the item row was right-clicked and no context menu is on screen, so \
             `response.context_menu`'s closure never ran",
        );
    }

    /// **The preferences modal returns promptly.**
    ///
    /// The block at the very end of the closure, past every `return` in the
    /// body match. It is drawn over this window rather than in a window of
    /// its own, so a frame that waits inside `draw_prefs_modal` freezes the
    /// vault window behind it too -- and a sixty-second spin there was
    /// measured green against the previous harness.
    ///
    /// Reached by pressing the titlebar's tune mark, the only writer of the
    /// `prefs` cell. Two positive controls:
    ///
    ///  * [`prefs_modal_only()`] is on screen -- the General section's
    ///    subtitle, which only `prefs_ui` paints.
    ///  * the vault behind it is STILL painted. The modal is an overlay, not
    ///    a screen: if the item list vanished, the click did something other
    ///    than open the modal and this scenario is not measuring an overlay
    ///    at all.
    #[test]
    fn the_settings_screen_returns_promptly() {
        let outcome = measured("prefs", Scenario { press_prefs: true, ..Scenario::new() });
        assert_the_body_was_entered("prefs", &outcome);
        outcome.expect_painted(
            &prefs_modal_only(),
            "the Settings row was pressed and the Settings screen is not on screen, so the \
             block that draws it never ran",
        );
        assert!(
            !outcome.list_drew,
            "the Settings screen is up and the item list is still drawn beside it, so this is \
             not the screen-in-place-of-the-list this test is about"
        );
    }

    /// **The Sends screen returns promptly.**
    ///
    /// Reached the only way it can be: by pressing the sidebar's Sends row.
    /// `sends_selected` starts `false` and `draw_sidebar` is the sole writer,
    /// so there is no back door and this scenario drives the same sequence of
    /// frames a user's click produces.
    ///
    /// Two positive controls:
    ///
    ///  * the Sends fetch was spawned. Only `send_fetch.wants_fetch(
    ///    show_sends)` does that, and `show_sends` is `matches!(body,
    ///    VaultBodyState::Sends)` -- so a spawn is the body state itself,
    ///    observed rather than assumed.
    ///  * the fixture item's name is NOT on screen. The Sends screen REPLACES
    ///    the item list and the detail pane; a window showing both would mean
    ///    the click selected nothing and this test measured the Vault arm
    ///    over again.
    #[test]
    fn the_sends_screen_returns_promptly() {
        let outcome = measured("sends", Scenario { press_sends: true, ..Scenario::new() });
        assert_the_body_was_entered("sends", &outcome);
        assert!(
            outcome.send_list_spawns >= 1,
            "the Sends row was pressed and no Sends fetch was started, so the window is not \
             on `VaultBodyState::Sends` and this test is measuring some other screen. What \
             was painted: {:?}",
            outcome.painted
        );
        outcome.expect_painted(
            SEND_NAME,
            "the Sends screen is up and the fetch answered, but the Send it answered with is not \
             on screen -- `draw_send_pane`'s `Ok` arm, which is the rows a user reads, was not \
             executed",
        );
        assert!(
            !outcome.painted(LOGIN_NAME),
            "the Sends screen is up and the vault item {LOGIN_NAME:?} is still painted, so \
             the item list was not replaced -- the click did not take. What was painted: \
             {:?}",
            outcome.painted
        );
    }

    /// **The window's own session is what a real `bw send list` runs with.**
    ///
    /// This replaces `tests::the_list_invocation_still_carries_no_session_token`,
    /// which asserted the opposite -- that the list invocation carried no
    /// session at all -- and which is deleted this commit. That test drove a
    /// FAKE runner the test itself constructed, so under the design this
    /// commit lands its assertion can never fire again whatever production
    /// does: it documented a gap that no longer exists.
    ///
    /// The chain has two links and both are measured here.
    ///
    ///  1. **Window -> spawn.** A real frame is driven to the Sends screen
    ///     the only way there is (the sidebar row), and the stub records the
    ///     token that ARRIVED at the `send_list` pointer. Not the token this
    ///     harness passed in -- the one the frame closure chose to hand over
    ///     -- so a session dropped, defaulted, or read from anywhere but
    ///     `build_frame`'s own `session_token` fails right here.
    ///  2. **Spawn -> child.** That very value, and not a constant written
    ///     out a second time, is then given to the runner `real_send_list`
    ///     builds and driven through the real `list_sends` and the real
    ///     `spawn_in_job` with the spawn probe armed. What is read back is
    ///     the environment overlay that reached the spawn, and every element
    ///     of argv: a process's argument vector is readable by every other
    ///     process on the machine, so the token that unlocks the whole vault
    ///     must appear in none of it.
    ///
    /// **No child is started.** The probe refuses the spawn and `list_sends`
    /// maps the refusal through the ordinary failure path, which is the same
    /// path a real spawn error takes.
    ///
    /// What this does NOT assert, said plainly: that `real_send_list` is the
    /// function on the far side of the pointer in a shipping build, and that
    /// it hands its `session` parameter to the runner rather than dropping
    /// it. The seam substitutes the pointer, so no test that drives the frame
    /// can see that. It is held from the source by
    /// [`source_pins::the_delegated_fetch_is_a_real_bw_send_list_for_the_active_account`]
    /// and by `production_is_the_only_env_a_shipping_build_has`.
    #[test]
    fn the_windows_own_session_is_what_reaches_the_bw_child() {
        let outcome = measured("session", Scenario { press_sends: true, ..Scenario::new() });
        assert!(
            outcome.send_list_spawns >= 1,
            "control: the Sends row was pressed and no Sends fetch was started at all, so \
             there is no session to be right or wrong about. What was painted: {:?}",
            outcome.painted
        );
        assert!(
            HARNESS_SESSION.len() > 8,
            "control: the token this test compares against is too short to be an \
             unmistakable match, so the assertions below could be satisfied by an accident"
        );
        assert_eq!(
            outcome.send_list_sessions,
            vec![HARNESS_SESSION.to_string(); outcome.send_list_spawns],
            "the Sends fetch was not handed the session this window was opened with. A real \
             `bw send list` started without it inherits no BW_SESSION and answers `locked` -- \
             which is exactly what this screen used to show against a real vault"
        );

        // Link 2. From here on the value under test is the one that came back
        // out of the frame, so nothing below can pass on a token the window
        // did not actually hand over.
        let arrived = outcome.send_list_sessions.into_iter().next().expect("counted above");

        // The verified CLI path `bw_job_command_in` refuses without. A path
        // that does not exist and never will: nothing is executed, because
        // the probe below refuses every spawn before `CreateProcess`.
        crate::bw_path::remember_verified_bw_exe(std::path::PathBuf::from(
            r"C:\deskwarden-test\first\bw.exe",
        ));
        let probe = crate::job_object::spawn_probe::SpawnProbe::arm();
        let refused = crate::send::cli_send_list(None, None, &arrived);
        // Plain strings, deliberately: the recorded type belongs to
        // `job_object`, and what this test is about is what the CHILD would
        // have been given, not the recorder's shape.
        // one-off test table; an alias would only be read here
        #[allow(clippy::type_complexity)]
        let attempts: Vec<(Vec<String>, Vec<(String, Option<String>)>)> = probe
            .attempts()
            .into_iter()
            .map(|a| {
                (
                    a.args.iter().map(|s| s.to_string_lossy().into_owned()).collect(),
                    a.envs
                        .iter()
                        .map(|(k, v)| {
                            (
                                k.to_string_lossy().into_owned(),
                                v.as_ref().map(|v| v.to_string_lossy().into_owned()),
                            )
                        })
                        .collect(),
                )
            })
            .collect();
        drop(probe);

        assert!(
            refused.is_err(),
            "the probe refused the only spawn this read may make, yet it answered {refused:?} \
             -- so a child was started by a route the probe cannot see"
        );
        assert_eq!(
            attempts.len(),
            1,
            "the read path did not reach the one spawn exactly once, so any assertion about \
             what it carried is about nothing: {attempts:?}"
        );
        let (args, envs) = attempts.into_iter().next().expect("just counted one");

        assert_eq!(
            envs.iter()
                .filter(|(k, _)| k == "BW_SESSION")
                .map(|(_, v)| v.clone())
                .collect::<Vec<_>>(),
            vec![Some(HARNESS_SESSION.to_string())],
            "`BW_SESSION` did not arrive at the child set exactly once to the session the \
             window holds, so a real `bw send list` answers `locked`. The overlay that \
             arrived was {envs:?}"
        );
        assert_eq!(
            args,
            vec!["send".to_string(), "list".to_string()],
            "control: the recorded spawn does not carry this list's arguments, so the argv \
             check below is about some other command"
        );
        for arg in &args {
            assert!(
                !arg.contains(HARNESS_SESSION),
                "the session token is in argv, where every other process on the machine can \
                 read it: {arg}"
            );
        }
    }

    /// **The window's own session is what a real `bw sync` runs with.**
    ///
    /// The sync path's counterpart to
    /// [`the_windows_own_session_is_what_reaches_the_bw_child`], and it
    /// exists because the sync path had the identical defect one function
    /// over. Measured on `c92c00c`, **M-C**: `(spawn_sync)(sync_tx.clone(),
    /// String::new())` at BOTH call sites -- the auto-sync on the first
    /// real frame and the status pill's press -- gave 2101 lib / 217 bin /
    /// 0 failed / 0 warnings. Every `bw sync` then ran with
    /// `BW_SESSION=""`, which a real vault answers `Locked`: Sync silently
    /// stops syncing and the window keeps painting whatever it already had.
    ///
    /// Nothing here is a spelling. A real frame is driven, and what is read
    /// back is the value that ARRIVED at the `VaultFrameEnv::sync` pointer
    /// -- so a session dropped, emptied, defaulted or read from anywhere
    /// but `build_frame`'s own `session_token` fails here whatever the
    /// source says.
    ///
    /// **Both call sites, not one.** The auto-sync is reached by every
    /// scenario in this module; the pill is reached by this one alone, and
    /// pressing it is the only way there is (`sync_in_progress` gates the
    /// click and `draw_toolbar`'s pill is its sole producer). A mutation
    /// that empties only the button's argument therefore dies here too,
    /// which a source count over one call site could not manage.
    ///
    /// **No `bw` child is started.** `counted_sync` is a stub;
    /// `spawn_vault_sync` is behind the seam and is never called. What
    /// happens to the token BELOW the pointer -- that `bw_serve::run_bw_sync`
    /// puts it in the child's environment rather than argv -- is not
    /// asserted here, and is recorded as open in this round's notes.
    ///
    /// **The stub answers a FAILED sync**, and that is not incidental: a
    /// successful one made this test a known flake for about a day. The
    /// mechanism, the measurements and why answering a failure takes nothing
    /// away from what is asserted below are all on [`SYNC_ANSWERS`]. Nothing
    /// in this scenario reads a clock now; the two assertions below are a
    /// count and an equality on recorded tokens.
    #[test]
    fn the_windows_own_session_is_what_reaches_the_bw_sync_child() {
        let outcome = measured("sync-session", Scenario { press_sync: true, ..Scenario::new() });
        assert!(
            HARNESS_SESSION.len() > 8,
            "control: the token this test compares against is too short to be an \
             unmistakable match, so the assertions below could be satisfied by an accident"
        );
        assert_eq!(
            outcome.sync_spawns, 2,
            "this scenario did not reach BOTH `VaultFrameEnv::sync` call sites exactly once \
             each -- the auto-sync on the window's first real frame and the toolbar pill's \
             press -- so whichever it missed is unmeasured here. What was painted: {:?}",
            outcome.painted
        );
        assert_eq!(
            outcome.sync_sessions,
            vec![HARNESS_SESSION.to_string(); 2],
            "a `bw sync` was started without the session this window was opened with. A \
             `bw sync` whose `BW_SESSION` is missing or empty is answered `Locked` by a \
             real vault, so Sync silently stops syncing while the pill still says it \
             worked"
        );
    }

    /// **Visiting the Sends screen starts no further `bw sync`.**
    ///
    /// [`the_windows_own_session_is_what_reaches_the_bw_sync_child`] pins
    /// `sync_spawns == 2` -- but under `press_sync`, a scenario that never
    /// leaves the Vault screen. A third `(spawn_sync)` call site written on
    /// the SENDS arm is therefore never entered there, and the scenario that
    /// does reach Sends read `send_list_sessions` and never looked at the
    /// sync counters at all. Measured on `328996b`: an aliased
    /// `sync_now(sync_tx.clone(), String::new())` under `if on_sends` in the
    /// frame closure was green at 2108 / 0 failed.
    ///
    /// This is the half that does not care how the third site is SPELLED.
    /// `press_sends` drives three further frames on the Sends screen, so a
    /// per-frame `bw sync` there is not one extra spawn but several -- and
    /// in the shipping window it is one per frame for as long as the screen
    /// is up, every one of them an un-jobbed child.
    ///
    /// The expectation is the auto-sync on the window's first real frame and
    /// nothing else, and it is an equality on the SESSIONS as well as the
    /// count, so the one permitted sync still has to carry the window's own
    /// token. `send_list_spawns` is the positive control that the click
    /// landed and the Sends arm really was drawn; without it a scenario that
    /// never left the Vault screen would satisfy this trivially.
    #[test]
    fn visiting_the_sends_screen_starts_no_further_bw_sync() {
        let outcome = measured("sends-sync", Scenario { press_sends: true, ..Scenario::new() });
        assert!(
            outcome.send_list_spawns >= 1,
            "control: the Sends row was pressed and no Sends fetch was started, so this \
             window never reached the Sends screen and a sync call site written on that \
             arm would go unentered here too. What was painted: {:?}",
            outcome.painted
        );
        assert_eq!(
            outcome.sync_sessions,
            vec![HARNESS_SESSION.to_string()],
            "driving the window to the Sends screen started {} `bw sync` children, not the \
             one auto-sync of the window's first real frame. Every frame the Sends screen \
             is up would start another, un-jobbed, and any of them handed a session other \
             than the window's own is answered `Locked` by a real vault",
            outcome.sync_spawns
        );
    }

    /// **The "your vault could not be loaded" page returns promptly.**
    ///
    /// The third early return, added after the loading arm and the one that
    /// once shipped without a repaint schedule of its own. A frame that waits
    /// here is a window that failed to load AND froze.
    ///
    /// Positive control: the page's heading and **the loader's own reason**,
    /// which this test chose ([`HARNESS_FAILURE`]). Requiring both is what
    /// separates "the `Unavailable` arm ran" from "some centred label
    /// happened to be on screen".
    #[test]
    fn the_unavailable_body_returns_promptly() {
        let outcome = measured("unavailable", Scenario { load: load_that_fails, ..Scenario::new() });
        assert_the_body_was_entered("unavailable", &outcome);
        outcome.expect_painted(
            "could not be loaded",
            "the failed load did not reach the `VaultBodyState::Unavailable` arm",
        );
        outcome.expect_painted(
            HARNESS_FAILURE,
            "the error page is up but it is not showing the reason this test handed the \
             loader, so it is not this load's failure being reported",
        );
    }

    /// **The bound is real**, and this is the test that says so.
    ///
    /// Without it, `within` could return `Ok` unconditionally -- or the
    /// budget could be raised past any wall clock -- and every test above
    /// would stay green while holding nothing. So: a body that waits well
    /// past its budget must come back `Err`, and it must come back at all,
    /// which is the other half (a bound that hangs is not a bound).
    #[test]
    fn a_body_that_waits_past_its_budget_is_reported_rather_than_waited_for() {
        let asked_at = Instant::now();
        let answer = within(Duration::from_millis(200), || {
            std::thread::sleep(Duration::from_secs(5));
            Duration::from_secs(5)
        });
        assert!(answer.is_err(), "a five-second body was admitted under a 200ms budget");
        assert!(
            asked_at.elapsed() < Duration::from_secs(4),
            "the bound took {:?} to report -- it waited for the body instead of giving up on \
             it, which is the suite-hanging shape this whole design exists to avoid",
            asked_at.elapsed()
        );
        // And the other direction: a body that answers is not reported as a
        // timeout, or the test above would be green for the wrong reason.
        assert!(
            within(Duration::from_secs(10), || Duration::from_millis(1)).is_ok(),
            "control: an instant body was reported as an overrun"
        );
    }

    /// **A body that PANICS is reported as a panic, not as a timeout.**
    ///
    /// It used to be the other way round: the only signal was the sender
    /// being dropped, so an epaint panic in the frame -- much the commonest
    /// way one of these scenarios goes wrong -- burned the whole twenty
    /// seconds and then produced a message whose first sentence was the wrong
    /// diagnosis. Both halves are asserted: the reason must be the panic's
    /// own words, and it must arrive nowhere near the budget.
    #[test]
    fn a_body_that_panics_is_reported_as_a_panic_rather_than_as_a_timeout() {
        // The default hook would print this deliberate panic and make a green
        // run look like a failed one; restored before the assertions so a
        // real failure below still reports normally.
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let asked_at = Instant::now();
        let answer = within(Duration::from_secs(20), || -> u8 {
            panic!("the harness panicked on purpose")
        });
        std::panic::set_hook(hook);
        match answer {
            Err(Halt::Panicked(message)) => assert!(
                message.contains("on purpose"),
                "the panic was reported without what it said: {message:?}"
            ),
            other => panic!(
                "a body that panicked was reported as {other:?} rather than as a panic, so \
                 every panicking scenario spends its whole budget and then blames a wait"
            ),
        }
        assert!(
            asked_at.elapsed() < Duration::from_secs(5),
            "the panic took {:?} to report -- it was waited out rather than caught, which is \
             the twenty-second silence this catch exists to remove",
            asked_at.elapsed()
        );
    }

    /// **The scratch directory does not survive the run.**
    ///
    /// The reported hygiene bug was that `FillStats::new` and the icons path
    /// create `%TEMP%\deskwarden-frame-harness-<pid>` and nothing removes it,
    /// leaving one directory per test process. **Measured, and it does not
    /// reproduce**: `FillStats::new` stores a `PathBuf` and creates nothing,
    /// and the icons directory is created by `favicon.rs` only when a favicon
    /// is actually written -- which needs a `server_url`, and this harness
    /// hands `None`. No such directory exists in `%TEMP%` on this machine
    /// after any number of suite runs.
    ///
    /// [`Scratch`] is kept anyway, and so is this test, because "nothing
    /// under that path is written today" is a property of the arms currently
    /// driven, not of the window: a scenario added later that reaches the
    /// favicon cache or a `record_fill` would start leaving one behind, and
    /// the guard means nobody has to notice.
    ///
    /// **Both halves are asserted**, because a `Drop` that deleted a
    /// directory nothing ever created would pass the second assertion alone
    /// -- and since the run genuinely creates nothing, the control makes the
    /// directory itself rather than pretending the window did.
    #[test]
    fn the_harness_leaves_no_scratch_directory_behind() {
        let path = {
            let scratch = Scratch::new("hygiene");
            let path = scratch.0.clone();
            let outcome = within(BUDGET, {
                let path = path.clone();
                move || drive(Scenario::new(), &path)
            })
            .unwrap_or_else(|halt| panic!("the hygiene scenario did not come back: {halt:?}"));
            assert!(outcome.load_spawns >= 1, "control: the hygiene scenario built no window");
            // Control: there IS something to delete when the guard drops.
            std::fs::create_dir_all(path.join("icons"))
                .expect("could not create the control directory");
            std::fs::write(path.join("icons").join("probe"), b"probe")
                .expect("could not create the control file");
            assert!(path.exists(), "control: the control directory was not created");
            path
        };
        assert!(
            !path.exists(),
            "the harness left {path:?} behind, contents and all. One abandoned directory per \
             test process is what this drop guard exists to stop"
        );
    }
}

/// The Send list read through this app's `bw` runner, faked.
#[cfg(test)]
mod send_list_through_bw {
    use crate::send::{list_sends, FixedClock, RawOutput, SendError, SendInvocation, SendRunner};
    use std::cell::RefCell;

    const NOW: i64 = 1_786_320_000_000;
    const UTC: crate::local_time::FixedOffset = crate::local_time::FixedOffset(0);
    use crate::vault_window::send_ui::*;

    /// A fake [`SendRunner`], local to this module.
    ///
    /// `send.rs`'s own `FakeRunner` is private to its `#[cfg(test)]` module
    /// and `send.rs` is not this task's file, so it could not be reused; this
    /// is the same shape. **No test in this crate may spawn `bw`**, and this
    /// is what keeps the whole-path tests below off a real process.
    struct FakeRunner {
        answer: RefCell<Option<Result<RawOutput, SendError>>>,
        seen: RefCell<Vec<Vec<String>>>,
        sessions: RefCell<Vec<Option<String>>>,
    }

    impl FakeRunner {
        fn answering(answer: Result<RawOutput, SendError>) -> Self {
            Self {
                answer: RefCell::new(Some(answer)),
                seen: RefCell::new(Vec::new()),
                sessions: RefCell::new(Vec::new()),
            }
        }
        fn ok(stdout: &str) -> Self {
            Self::answering(Ok(RawOutput {
                exit_code: Some(0),
                stdout: stdout.to_string(),
                stderr: String::new(),
            }))
        }
    }

    impl SendRunner for FakeRunner {
        fn run(&self, inv: &SendInvocation) -> Result<RawOutput, SendError> {
            self.seen.borrow_mut().push(inv.args().to_vec());
            self.sessions
                .borrow_mut()
                .push(inv.session_token().map(str::to_string));
            self.answer
                .borrow_mut()
                .take()
                .unwrap_or(Err(SendError::FailedSilently))
        }
    }

    /// Constructed, not captured. No real Send exists to capture from: making
    /// one publishes a real public link, and this step exists to make that
    /// impossible. Field names and the `type` codes come from step 1's
    /// captured `bw send template` output.
    const LIST_JSON: &str = r#"[
      {"object":"send","id":"aaa","name":"notes","type":0,
       "accessUrl":"https://send.bitwarden.com/#/aaa","deletionDate":"2026-08-17T00:00:00.000Z"},
      {"object":"send","id":"bbb","name":"report.pdf","type":1,
       "accessUrl":"https://send.bitwarden.com/#/bbb","deletionDate":"2026-08-11T00:00:00.000Z"}
    ]"#;

    #[test]
    fn a_real_list_answer_becomes_rows_with_the_file_one_kept() {
        let runner = FakeRunner::ok(LIST_JSON);
        let result = list_sends(&runner);
        let state = pane_state(Some(&result), &FixedClock(NOW), &UTC);
        let SendPaneState::Rows(rows) = state else {
            panic!("a clean list did not render as rows")
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "notes");
        assert!(!rows[0].is_file);
        assert_eq!(rows[0].expiry, "Expires in 7 days");
        assert_eq!(rows[1].name, "report.pdf");
        assert!(rows[1].is_file, "the file Send lost its tag on the way through");
        assert_eq!(rows[1].access_url, "https://send.bitwarden.com/#/bbb");
    }

    #[test]
    fn an_unreadable_list_is_a_failure_and_not_an_empty_account() {
        let runner = FakeRunner::ok("this is not json");
        let result = list_sends(&runner);
        let state = pane_state(Some(&result), &FixedClock(NOW), &UTC);
        assert!(
            !state.is_an_answer(),
            "unreadable output from `bw` was painted as `you have no Sends`"
        );
    }
}
