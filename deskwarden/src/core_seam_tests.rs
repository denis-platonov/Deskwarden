//! Tests of code that lives in `deskwarden-core` and asks something of the
//! app: a Windows chord, a deadline `bw_serve` owns, a decision `app` makes.
//!
//! The modules they exercise moved into the core, which cannot name the app,
//! so these stay on this side of the line. Each says what it was moved from.

#[cfg(test)]
mod tests {
    use crate::settings::{RawShortcuts, Settings, Shortcuts};
    use deskwarden_core::chord::Chord;
    use deskwarden_core::fill_shortcut::FillShortcut;
    use deskwarden_core::vault_bridge::READ_DEADLINE;
    use deskwarden_core::password_gen::{load_wordlist_from, PasswordGenError, WORDLIST_FILE, WORDLIST_WORDS};
    use std::time::Duration;

    // -- from `settings`: the shortcuts record, through the real hotkey pass --

    /// What a fill-hotkey pass under a given `settings.json` tries to
    /// register, through the real `register_fill_hotkeys_with` and a fake
    /// `RegisterHotKey` -- no test may take a real global chord.
    fn registered_by(json: &str, profile: Option<&str>) -> Vec<u32> {
        use std::sync::Mutex;
        static ATTEMPTED: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        static SERIAL: Mutex<()> = Mutex::new(());
        fn attempt(
            held: Option<global_hotkey::GlobalHotKeyManager>,
            hotkey: global_hotkey::hotkey::HotKey,
        ) -> (Option<global_hotkey::GlobalHotKeyManager>, Result<(), global_hotkey::Error>) {
            ATTEMPTED.lock().unwrap().push(hotkey.id());
            (held, Ok(()))
        }
        fn publish(_: FillShortcut, _: Option<Chord>, _: crate::hotkey::HotkeyStatus) {}

        let _serial = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        ATTEMPTED.lock().unwrap().clear();
        let profile = profile.map(|name| {
            crate::app_profile::parse(Some(std::ffi::OsStr::new(name))).unwrap().unwrap()
        });
        let raw: RawShortcuts = serde_json::from_str(json).unwrap();
        let shortcuts = Shortcuts::from_raw_with(raw, Shortcuts::defaults_for(profile.as_ref()));
        let fh = crate::hotkey::register_fill_hotkeys_with(
            shortcuts.as_chords(),
            attempt,
            publish,
            std::time::Instant::now(),
        );
        // A row with no chord is `Unbound`, which is never retried.
        let an_hour = std::time::Duration::from_secs(3600);
        for which in FillShortcut::ALL {
            if fh.chord(which).is_none() {
                assert!(!crate::hotkey::should_retry(fh.availability(which), an_hour));
                assert_eq!(fh.availability(which), crate::hotkey::HotkeyStatus::Unbound);
            }
        }
        std::mem::take(&mut *ATTEMPTED.lock().unwrap())
    }

    /// **A test copy takes no global chord it was not explicitly given.**
    /// With the profile's settings saying nothing, nothing is registered --
    /// so the owner's `CTRL+ALT+B` is never taken -- and with one chord
    /// written in, exactly that one is.
    #[test]
    fn a_profiled_copy_registers_only_the_chords_its_own_settings_name() {
        assert_eq!(registered_by("{}", Some("rc")), Vec::<u32>::new());
        let q = Chord::parse("CTRL+ALT+Q").unwrap();
        assert_eq!(registered_by(r#"{"picker": "CTRL+ALT+Q"}"#, Some("rc")), vec![crate::hotkey::id_of(q)]);
        // An unreadable row falls back to the profile's default, which is
        // nothing -- not to the owner's chord.
        assert_eq!(registered_by(r#"{"picker": "nonsense"}"#, Some("rc")), Vec::<u32>::new());
        // The default copy is unchanged: all five, as shipped.
        assert_eq!(registered_by("{}", None).len(), FillShortcut::COUNT);
        assert_eq!(Shortcuts::defaults_for(None), Shortcuts::default());
    }

    // -- from `settings`: what an old file means to `app` --------------------

    /// **A `settings.json` with no `prompt_on_match` key reads as prompt-on,
    /// and `app` turns that into the prompt.** The first half is `settings`'s
    /// own test (`a_missing_field_takes_its_default...`); this is the half it
    /// used to assert at its end and cannot, because the decision is `app`'s.
    #[test]
    fn an_old_settings_file_without_the_key_is_decided_as_a_prompt_by_the_app() {
        let dir = crate::test_scratch::ScratchDir::new("old-settings");
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"keep_backend_running": false}"#).unwrap();
        let loaded = Settings::load(&path);
        assert!(loaded.prompt_on_match, "control: the file read as prompt-off");
        assert_eq!(
            crate::app::match_disposition(loaded.prompt_on_match),
            crate::app::MatchDisposition::Prompt
        );
    }

    // -- from `vault_host`: what the daemon's engine is rebuilt from ---------

    /// **An item carrying an app match arms the engine, and one that does not
    /// does not.** `vault_host`'s own push test now stops at "the cache holds
    /// the match the engine is rebuilt from"; this is the rest: that
    /// `match_entries` turns it into an entry, and the engine answers for it.
    #[test]
    fn an_app_match_in_the_cache_is_what_the_engine_answers_for() {
        use crate::app_match::{AppMatch, TriggerMode, APP_MATCH_FIELD_NAME};
        use crate::match_engine::MatchEngine;
        use crate::window_watch::ForegroundEvent;

        let matched = AppMatch::for_process("Speedtest.exe", TriggerMode::Hotkey).to_field_value();
        let with: crate::vault_bridge::VaultItem = serde_json::from_value(serde_json::json!({
            "id": "live-1", "name": "A live item", "type": 1,
            "fields": [{ "name": APP_MATCH_FIELD_NAME, "value": matched, "type": 0 }]
        }))
        .expect("an item");
        let without: crate::vault_bridge::VaultItem = serde_json::from_value(serde_json::json!({
            "id": "live-2", "name": "Another", "type": 1
        }))
        .expect("an item");
        let speedtest = ForegroundEvent {
            hwnd: 1,
            pid: 1,
            exe_name: "Speedtest.exe".to_string(),
            title: String::new(),
        };

        let mut engine = MatchEngine::new();
        engine.rebuild(&crate::app::match_entries(std::slice::from_ref(&without)));
        assert!(engine.lookup(&speedtest).is_none(), "control: nothing matched it yet");
        engine.rebuild(&crate::app::match_entries(&[with, without]));
        assert_eq!(
            engine.lookup(&speedtest).map(|(id, _)| id.to_string()),
            Some("live-1".to_string()),
            "the item's app match is not armed"
        );
    }

    // -- from `user_key_store`: the real wrapping -----------------------------

    /// **The stored key round-trips through Windows' own wrapping**, and what
    /// is on disk is not the key. The core's tests use a stand-in wrapping;
    /// this is the one place the real DPAPI is put under the same store.
    #[test]
    fn a_user_key_survives_the_real_dpapi_wrapping() {
        use deskwarden_core::user_key_store::UserKeyStore;
        let dir = crate::test_scratch::ScratchDir::new("userkey-dpapi");
        let path = dir.path().join("userkey.bin");
        let store = UserKeyStore::new(path.clone(), crate::session_store::DPAPI);
        assert!(store.load().is_none(), "control: nothing is stored yet");
        assert!(store.store_a_fixture_key().expect("save"));
        let loaded = store.load().expect("the record reads back");
        assert!(loaded.session.can_refresh(), "the refresh token did not come back");
        let on_disk = std::fs::read(&path).expect("the file");
        assert!(
            !on_disk.windows(8).any(|w| w == [0xA5u8; 8]),
            "the key reached the disk unwrapped"
        );
        store.clear().expect("clear");
    }

    // -- from `password_gen`: a word list held open the way Windows does ------

    /// **A word list that is merely busy must not be reported as a wrong one.**
    ///
    /// The defect this fixes: every `io::Error` from the read collapsed into
    /// [`PasswordGenError::WordlistUnusable`], whose sentence tells the user
    /// the list beside their application is not the one it ships. A sharing
    /// violation -- the installer or the updater holding the file open while
    /// it replaces it, which measurement showed happens on about a quarter of
    /// racing reads -- produced that accusation against a perfectly good
    /// installation.
    ///
    /// # Four outcomes through one function, so the distinction is the claim
    ///
    /// A test that only showed the new variant coming back would prove nothing
    /// about telling the three apart; it would also pass if the loader had
    /// simply been rewired to return it always. So every case runs through
    /// [`load_wordlist_from`] and each of the four possible answers is
    /// required from its own cause:
    ///
    /// 1. **Locked** -- opened `FILE_SHARE_NONE`, which is what a file being
    ///    replaced looks like -- must be [`PasswordGenError::WordlistUnreadable`].
    /// 2. **Not text** -- bytes that are not UTF-8, the one read failure that
    ///    really is a verdict on the contents -- must stay
    ///    [`PasswordGenError::WordlistUnusable`]. This is the control that
    ///    proves the new variant did not just swallow the old one.
    /// 3. **Absent** -- must stay [`PasswordGenError::WordlistMissing`].
    /// 4. **The shipped list** -- must be `Ok`. Without this the other three
    ///    could all be failing for some reason of the harness rather than the
    ///    reason each names, which is this repo's named defect class.
    #[test]
    fn a_busy_word_list_is_not_a_wrong_one() {
        use std::os::windows::fs::OpenOptionsExt;

        let scratch = crate::test_scratch::ScratchDir::new("wordlist");
        let dir = scratch.path().to_path_buf();
        let shipped = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/wordlist.txt"))
            .expect("the shipped word list");

        // 4, first: the harness reads and verifies a real list through the
        // very function the refusals below are asked of.
        let good = dir.join(WORDLIST_FILE);
        std::fs::write(&good, shipped.as_bytes()).unwrap();
        let words = load_wordlist_from(std::slice::from_ref(&good))
            .expect("the shipped list, through the loader under test");
        assert_eq!(words.len(), WORDLIST_WORDS);

        // 1: the same bytes, unreadable only because something else holds the
        // file. The content is byte-for-byte the list that just verified, so
        // any answer about the CONTENT here is provably wrong.
        let lock = std::fs::OpenOptions::new().write(true).share_mode(0).open(&good).unwrap();
        let busy = load_wordlist_from(std::slice::from_ref(&good)).unwrap_err();
        drop(lock);
        assert_eq!(
            busy,
            PasswordGenError::WordlistUnreadable,
            "a word list held open by another writer was reported as one that failed to verify"
        );
        // And it reads as its own answer once the writer lets go, which is the
        // whole claim the sentence makes to the user.
        load_wordlist_from(std::slice::from_ref(&good)).expect("the same file, after the lock was released");

        // 2: not a busy file, a wrong one. `read_to_string` fails this with
        // `InvalidData`, and that must not have been swept into the new
        // variant along with everything else.
        let not_text = dir.join("not-text.txt");
        std::fs::write(&not_text, [0xff, 0xfe, 0x41]).unwrap();
        assert_eq!(
            load_wordlist_from(&[not_text]).unwrap_err(),
            PasswordGenError::WordlistUnusable,
            "a word list whose bytes are not text is a wrong list, not a busy one"
        );

        // 3: absent stays absent even with a real candidate list on the same
        // search path behind it.
        assert_eq!(
            load_wordlist_from(&[dir.join("absent.txt")]).unwrap_err(),
            PasswordGenError::WordlistMissing
        );

        // The three refusals are three values, and the new sentence is the
        // only one that offers the user the retry.
        assert_ne!(PasswordGenError::WordlistUnreadable, PasswordGenError::WordlistUnusable);
        assert_ne!(PasswordGenError::WordlistUnreadable, PasswordGenError::WordlistMissing);
        let sentence = PasswordGenError::WordlistUnreadable.to_string();
        assert!(sentence.contains("could not be read"));
        assert!(sentence.contains("again may work"));
        assert!(
            !sentence.contains("is not the one"),
            "the transient refusal still accuses the file: {sentence}"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    // -- from `vault_bridge`: a deadline measured against `bw_serve`'s -------

    /// Pins [`READ_DEADLINE`] as a UI-thread freeze budget derived from
    /// measured call cost, and specifically *not* re-derived from
    /// `bw_serve`'s constants -- which is how it drifted to 30s and tripled
    /// the worst-case freeze on a fresh connection.
    ///
    /// That the deadline is applied *at all*, and that it survives connection
    /// reuse, is pinned separately and by timing in
    /// `http_agent::a_total_bounded_agent_bounds_a_pooled_connection_that_never_answers`.
    /// That `VaultBridge` cannot hold an agent built any other way is now the
    /// type's job: both fields are `http_agent::TotalBounded`, whose only
    /// constructor is `bounded_total`. The previous version of this comment
    /// claimed that property for a bare `ureq::Agent` field, and a reviewer
    /// disproved it by replacing the constructor call with a bare, unbounded
    /// ureq agent -- which compiled, and left all 747 tests green.
    #[test]
    fn the_ui_thread_read_deadline_is_a_single_call_budget_not_a_backend_lifecycle_one() {
        // The slowest read this bridge makes, measured: /list/object/items
        // over 1654 items, 1.1s cold / 1.2s warm.
        const SLOWEST_MEASURED_CALL: Duration = Duration::from_millis(1_200);

        assert!(
            READ_DEADLINE >= SLOWEST_MEASURED_CALL * 5,
            "not enough headroom over the slowest real call"
        );
        // Both of `bw_serve`'s numbers describe backend *lifecycle* waits --
        // a retry schedule over a Node cold start, and a start-or-sync
        // operation -- neither of which runs through this agent. Borrowing
        // either as this bound is what made the UI freeze longer than it had
        // to; the assertion is that this stays strictly the smaller quantity.
        assert!(READ_DEADLINE < crate::bw_serve::READINESS_DEADLINE);
        assert!(READ_DEADLINE < crate::bw_serve::BACKEND_OP_TIMEOUT);
    }
}

/// The kit's palette, and the vault window's views that read it.
#[cfg(test)]
mod kit_palette {
    use crate::kit::testing;
    use crate::kit::tokens::{set_palette, Palette};
    use eframe::egui::{self, Rect};

    #[test]
    fn the_vault_windows_converted_views_take_their_colours_from_the_dark_palette() {
        let d = Palette::DARK;
        // Send pills.
        assert_eq!(crate::vault_window::send_ui::field_tone(&d).fill, d.blue_wash);
        assert_eq!(crate::vault_window::send_ui::secret_field_tone(&d).ink, d.danger_ink);
        assert_eq!(crate::vault_window::send_ui::state_tone(&d, crate::send::SendState::Used).fill, d.done_wash);
        // The new-item cards.
        assert_eq!(crate::vault_window::new_item_modal::choices(&d)[0].kind, crate::vault_bridge::ItemKind::Login);
        // The splash: the dark ground, not the navy one.
        let ctx = testing::ctx();
        set_palette(&ctx, d);
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        let painted = testing::frame(&ctx, 0.0, egui::vec2(400.0, 300.0), vec![], |ui| {
            crate::vault_window::splash::paint(ui.ctx(), rect, false, 0.0);
        });
        assert!(painted.rects.iter().any(|r| r.fill == d.window_bg && r.rect == rect), "the splash is not on the dark ground");
        assert!(!painted.rects.iter().any(|r| r.fill == Palette::LIGHT.blue_deep), "the navy sheet is still there");
    }
}
