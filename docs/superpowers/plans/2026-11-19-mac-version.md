# Deskwarden for macOS: plan

**Goal:** Deskwarden 1.x on macOS (Apple silicon and Intel), feature-for-feature with Windows where macOS allows it, from ONE codebase: everything that is not about the operating system is shared, and the macOS-only code lives in its own crate beside the Windows-only one.

**Starts after:** 1.0.0 ships on Windows. Nothing here changes Windows behaviour; phase M0–M1 are pure refactors on Windows and must leave every Windows test green.

**Hard rules carried over:** 100% compatible with official Bitwarden (same API, same item format, `deskwarden:*` custom fields only); no secret on disk outside the platform's protected store; every 1.0 feature either works on macOS or is listed below as not possible, with the reason.

## Where the code stands (measured 2026-11-19, production code only)

| | files | lines |
|---|---|---|
| Never calls Windows | 122 | ~75k |
| Calls Windows somewhere | 57 | ~91k |

Most of the 57 are portable logic with a thin Windows edge (`vault_window/mod.rs` 16k lines / 19 Windows references, `theme.rs` 10.8k / 7, `main.rs` 6.5k / 8). The genuinely Windows-shaped code is about 20 files: `panel_draw`, `win32_draw`, `prompt_card`, `picker_prompt`, `generate_prompt`, `unlock_prompt`, `save_login_card`, `notice_card`, `locked_card`, `tray_popup`, `region_overlay`, `screen_capture`, `webcam`, `injector/*`, `foreground`, `window_watch`, `window_list`, `job_object`, `single_instance`, `app_mutex`, `hello`, `autostart_repair`, `clipboard`, `screen_share`, `signature`, `bw_acquire` (installer verification), `file_picker`.

## Target shape: a Cargo workspace

```
deskwarden/                 (workspace)
  core/      deskwarden-core      no UI, no OS: vault model, rest/, crypto, sync, settings,
                                  password_gen, generator_mode, import formats, record/send logic,
                                  app_match rules, sign-in sequence model, health, i18n catalogs
  ui/        deskwarden-ui        egui screens and kit: vault window, settings, sign-in, modals,
                                  theme, previews; talks to the OS only through `platform` traits
  platform/  deskwarden-platform  the traits below + plain data types; no implementations
  win/       deskwarden-win       Windows implementations (today's Win32 code, moved)
  mac/       deskwarden-mac       macOS implementations (new)
  app/       deskwarden (bin)     main: picks win or mac with #[cfg(target_os)], wires processes
```

Rule enforced by a guard test in each shared crate: `core`, `ui` and `platform` contain no `windows::`, `objc2`, `#[cfg(target_os` or `#[cfg(windows)]`. All OS choice happens in `app` and in the two platform crates.

## The platform traits (`deskwarden-platform`)

Each is one Windows module today; each gets a macOS twin.

| Trait | Windows today | macOS |
|---|---|---|
| `FieldReader` — find the focused sign-in field, its app and window | UI Automation (`injector/ui_automation`, `window_watch`) | Accessibility API (`AXUIElement`, `AXObserver`), needs the Accessibility permission |
| `Typist` — type text and keys into the focused app | `SendInput` (`injector/send_input`) | `CGEventPost` keyboard events (same permission) |
| `AppIdentity` — which program is in front, its path, signer | process path + Authenticode (`app_identity`, `signature`) | `NSWorkspace.frontmostApplication`, bundle id, code signature (`SecStaticCode`) |
| `Panels` — the small autofill / picker / save / unlock cards near a field | layered Win32 windows (`panel_draw`, `win32_draw`, `*_prompt`, `*_card`) | borderless non-activating `NSPanel`s drawing the same egui content (one egui viewport per panel) |
| `Tray` — icon, left-click popup, right-click menu | `tray-icon` + `tray_popup` | `NSStatusItem`; the popup is an `NSPanel` under the menu-bar icon (`tray-icon` already supports macOS for the icon and menu) |
| `Hotkeys` | `RegisterHotKey` (`hotkey`) | Carbon `RegisterEventHotKey` (works without extra permission); key names show ⌘ ⇧ ⌥ |
| `BiometricUnlock` | Windows Hello + DPAPI (`hello`, `session_store`) | Touch ID via `LocalAuthentication` + a Keychain item with a biometry access control |
| `SecretStore` | DPAPI files | Keychain (generic password items, this-device-only) |
| `Clipboard` — copy, clear after N s, keep out of history | `clipboard` (exclude-from-history format) | `NSPasteboard` with the `org.nspasteboard.ConcealedType` / `TransientType` markers |
| `ScreenShareGuard` — hide the window from screen sharing | `SetWindowDisplayAffinity` (`screen_share`) | `NSWindow.sharingType = .none` |
| `RegionCapture` — drag a box to read a QR | `region_overlay`, `screen_capture` | ScreenCaptureKit (needs the Screen Recording permission); the overlay is a full-screen transparent panel |
| `Camera` | `webcam` | AVFoundation (via `nokhwa`'s macOS backend if it passes review, else a small `objc2` wrapper) |
| `SingleInstance` | named mutex (`single_instance`, `app_mutex`) | a lock file + Unix socket in `~/Library/Application Support/Deskwarden` |
| `ChildProcesses` — daemon/window processes die together | job objects (`job_object`) | process group + `kqueue NOTE_EXIT` watch on the parent |
| `Autostart` | Run key (`autostart_repair`) | `SMAppService.mainApp` login item |
| `AwayEvents` — lock on sleep / screen lock | WTS session + power messages (`away_lock`) | `NSWorkspace` sleep/screens-did-sleep and `com.apple.screenIsLocked` distributed notifications |
| `FilePicker` | `rfd`/Win32 (`file_picker`) | `rfd` (already portable) |
| `SystemTheme` | registry (`system_theme`) | `NSApp.effectiveAppearance` |
| `Updater` | own downloader + Inno installer (`updater`, `update_panel`) | Sparkle 2 (EdDSA-signed appcast), or the same own downloader replacing the `.app` — decided: our own (M7a) |
| `CliPath` — where `bw` lives / how it is verified | `bw_path`, `bw_acquire` (Authenticode) | `bw` from Bitwarden's macOS zip, verified by its Apple code signature |

## Phases (each ends green on Windows CI; from M2 also on a `macos-15` runner)

- **M0 — Workspace split on Windows, no behaviour change.** Move `core` modules first (they already touch no OS), then `ui`. Guard tests for the no-OS rule. Every existing test moves with its module. Done when `cargo test --workspace` on Windows equals today's counts.
- **M1 — Traits, Windows behind them.** Introduce `deskwarden-platform`; move each Windows module into `deskwarden-win` behind its trait, one trait per commit. `ui` and `app` call traits only. Done when the guard test passes and the 0.x/1.0 behaviour suite is unchanged.
- **M2 — macOS skeleton.** `deskwarden-mac` with stub traits; the app builds as a universal `.app`, opens the vault window, signs in (built-in client and `bw`), syncs, unlocks with the master password, locks. CI builds and runs `core` + `ui` tests on macOS.
- **M3 — Menu bar, hotkeys, single instance, autostart, away-lock, clipboard, screen-share guard.**
- **M4 — Touch ID unlock + Keychain secret store.**
- **M5 — Autofill.** AX field reading, app matching by bundle id (the shared `app_match` rules gain a bundle-id key beside the exe path; stored in the same `deskwarden:*` fields so a login matched on Windows and on Mac lives in one item), typing via CGEvent, the panels. First-run explains and requests the Accessibility permission.
- **M6 — QR from screen (Screen Recording permission), webcam, the rehearsal window.**
- **M7 — Ship.** Developer ID signing, hardened runtime, notarization, DMG, updater, release workflow job, `SCREENSHOTS.md` for macOS.
- **M8 — macOS AutoFill.** Passwords, passkeys and one-time codes offered by macOS itself; detailed below.
- **M9 — Mac App Store edition.** A smaller, sandboxed build around the vault window and M8; detailed below.

### Progress

- **M0a, done 2026-12-16.** `deskwarden-core` exists with the ten modules that depended on nothing else: `app_match`, `card_brand`, `fill_stats`, `http_agent`, `invite_link`, `logging`, `otpauth`, `service_token`, and the test helpers `test_http` and `test_scratch`. The app re-exports them, so no caller changed. CI gained "Shared core on macOS".
- **Where it lives differs from the tree above:** `deskwarden/src/core/`, not `deskwarden/core/`. The app's source guards walk `src/`, so code that moves there stays guarded. `deskwarden/` itself stays the app crate.
- **M0b, done 2026-12-16.** `i18n` (with all 36 languages and the build script that packs them), `local_time`, `password_strength` and `generator_mode` moved. What Windows knows stayed behind in thin app files of the same names: the preferred languages, the regional date format and the machine's time zone. The first run on a real Mac (GitHub, `macos-15`) passed for M0a.
- **M0c, next:** the server client, vault model, caches and settings (about 70k lines) are held back by some 20 links, not by their design. In order:
  1. Small types in the wrong file, to move down: `FillShortcut` and `ItemFacts` (`app`), `Chord` (`hotkey`), `SidebarStyle`, `ThemeChoice` and `TextSize` (`kit::tokens`), `UriMatchChoice` (`vault_window`), `TotpState` and the TOTP code functions (`vault_window`), `DirectRestLogin` (`login_ui`), `MultiAccountAvailability` (`bw_path`), `AwayEvent` (`away_lock`).
     **Done 2026-12-16.** Five became core modules (`chord`, `fill_shortcut`, `look`, `multi_account`, `totp`). The rest depend on the vault model, so they sit in app files that will move with it: `item_facts`, `direct_login`, `uri_match` and `lock_reason`. Colours stay in `kit::tokens` (`Palette::of`, `SidebarPalette::of`), and what a shortcut types stays in `app` (`ShortcutChoice`).
  2. Real system calls, to hand in from the app: `protect` / `unprotect` (`session_store`), the app folders (`app_profile`), the key-credential check (`vault_disk_cache`), `fill_recall::rekey_production`.
     **Done 2026-12-16.** `core::at_rest::AtRest` is the wrapping, passed by value; `session_store::DPAPI` is Windows' and the Mac's will be a Keychain key. `app_profile`'s names, rules and folders are in the core, its kernel objects in the app. `disk_cache_env` holds what the vault cache asks of Windows. `fill_recall` needed no hook: it moved whole, with `window_event`.
  3. `send` mixed what a Send is with the code that runs `bw`.
     **Done 2026-12-16.** `send_model` and `send_words` are in the core; `send` keeps the invocations and the private runner, and waits for M1's `ChildProcesses` with `vault_export`. Every guard on `send` now reads both halves.
- **M0d, done 2026-12-16.** The whole server, vault, cache and settings block is in the core: `accounts`, `backend_policy`, `change_feed`, `daemon_link`, `direct_login`, `favicon`, `item_facts`, `key_sequence`, `password_gen`, `record`, `rest`, `sent_history`, `settings`, `sharing_state`, `uri_match`, `user_key_store`, `vault_backend`, `vault_bridge`, `vault_cache` and `vault_disk_cache`, and with them what followed trivially: `vault_api`, `vault_host`, `service_api`, `service_body`, `service_keys`, `service_host`, `lock_reason`, `receive_history`, `scan_history`. Fifteen more crates joined the core's manifest (`tungstenite`, `webpki-roots`, `resvg`, `aes-gcm`, `argon2`, `png`, `aes`, `cbc`, `hmac`, `hkdf`, `pbkdf2`, `rsa`, `url`, `tiny_http`, `psl`), all already in the lock; no package was added. The core's library now holds 1,631 passing tests and the app's 4,559.
  What the tests asked of the app was the whole of the work. The allocator probe, the brace matcher the source walks use, the fixture vault the fake servers serve, and a stand-in for DPAPI moved down behind `cfg(test)` or `test-support`, and the app's tests reach them under the same paths or under `fixtures`. What could not move is in `src/core_seam_tests.rs`: the shortcut test that registers real chords, the deadline measured against `bw_serve`'s, the word list held open the way only Windows can, and one test each for what `app` and `match_engine` do with a core type. Nothing was deleted; four tests were added to say what a test that moved no longer says.
- **M2a, started 2026-12-16, ahead of M1.** The owner has an Apple-chip MacBook Air on the latest macOS, so a small window to try came before the traits. `deskwarden-mac` (`src/mac/`) is a window of its own over the core: sign in, two-step codes (authenticator, email, YubiKey), list, search, filter, read, copy, one-time codes, sync, lock.
  - **Kept from Windows:** an item marked "ask for the master password again" gives up nothing before it, the vault locks after 15 unused minutes, and a copied value leaves the clipboard after 45 seconds and is marked as concealed for clipboard managers.
  - **Not there yet:** editing, Touch ID and the Keychain, the menu bar, shortcuts, filling, website icons, languages other than English. Nothing secret is stored, so unlocking is a full sign-in, second factor included.
  - **Self-hosted servers only:** bitwarden.com and .eu are refused with a reason, because `bw` serves them on Windows and the built-in client is unproven there.
  - **How it is built:** `scripts/mac/bundle.sh` makes the `.app` and a `.dmg`, signed ad hoc, so macOS warns the first time. CI's "Mac app" job tests it, photographs each screen on a real Mac, starts it and keeps the `.dmg` for 14 days.
- **M0e, done 2026-12-17: the look is shared.** The owner opened M2a on macOS 27.2 and found it plain and its icons wrong, because it drew with a few widgets of its own. `deskwarden-ui` (`src/ui/`) now holds `theme`, the whole `kit`, `item_icon`, and what both windows paint: an item's tile (`item_look`), a list row (`kit::item_row`), the rail's rows (`kit::nav`) and the code ring (`kit::code`). The Windows app re-exports them under their old paths. Its tests of GDI text widths stayed behind in `gdi_text_fit_tests`, and what asks the registry for dark mode is `system_theme::FollowWindows`.
  - The Mac window is redrawn with them: the split sign-in, the lock screen, the six-box code step, the navy rail, the top bar, the list and the open item, with website pictures, card networks and bank marks. Its own title bar is see-through, with macOS's three buttons over the rail.
  - **Still the Mac's own:** how the screens are put together (`auth_view`, `vault_view`). Moving the Windows screens themselves into `ui` is the next step of that half.
  - CI opens the app as a double-click does on macOS 15, 26 and 27 and requires a window on screen.
- **M0f, done 2026-12-17: the vault screens are shared.** Fifteen of `vault_window`'s modules are in `deskwarden-ui/vault_window`: `detail`, `detail_edit`, `sequence_builder`, `sign_in_steps`, `item_list`, `sidebar`, `top_bar`, `send_ui` with `share_ui` and `record_ui`, `password_health` and three modals, with `breach`, `breach_scan`, `kind_mark`, `card_mark` and `brand_mark`. The app name cache (`app_names`) and key-sequence planning (`core::key_plan`) moved under them.
  - What they asked of Windows is handed in once at start: copying a secret (`copy`), the time zone (`local_time::install_zone`), the regional date format (`i18n::install_day_time`), the open windows (`detail_edit::install_running_apps`) and app names and icons (the `Probing` a cache is made with). `vault_window::install_windows_seams` installs Windows'.
  - The tests that need the Windows app live in `vault_window/screen_app_tests`. No test was lost: 2,930 in the app and 1,631 in the look.
- **M2b, done 2026-12-17: editing on the Mac.** The Mac's pane is the shared details screen, and Edit opens the shared edit form; Save writes through the built-in client and reads the vault back. A protected item shows neither screen until the master password is confirmed. Website pictures, card networks, copying, moving to a folder, favourites and opening a website work; Fill, Send, Share, sign-in steps, adding a code and delete say they are not on the Mac yet.
- **M4a, 2026-12-18: Touch ID unlocks the Mac app.** Set up with the password from the lock or sign-in screen, as Windows Hello is. What is kept is the Windows app's own record (the master key and the session's refresh token, `core::user_key_store`), sealed to a key in the Secure Enclave that needs a fingerprint enrolled now.
  - **A file, not the Keychain.** A Keychain item guarded by a fingerprint needs an entitlement only a paid developer account can sign for. CryptoKit's Secure Enclave keys do not, but are Swift only, so `scripts/mac/touch_id.swift` is linked in. The Keychain can be looked at again with M7's signing.
  - Sealing asks for no finger, so the record is renewed after every read, when the server may have handed out a new refresh token. It is deleted when Touch ID is turned off, another account signs in, or the server ends the session.
  - **Only the owner's Mac can prove the finger itself.** CI links it, and `touch_probe` tries what it can without one.
- **M2c, 2026-12-20: Settings on the Mac.** The screen's frame and every row kind are in `deskwarden-ui/settings_screen`; Windows' pages draw with them unchanged. The Mac shows five pages, each with only what works there: the theme, sidebar and text size; the idle lock and its minutes, turning Touch ID off, clipboard clearing (timer, on lock, on quit) and the breach check; site icons, card logos and TOTP secrets; the account, and polling on an interval and on coming back to the window; the version and support links. Saved in the same `settings.json` as on Windows, beside the sign-in file; with no file yet the theme follows macOS. Opened from the rail or with Cmd+comma.
- **M2d, 2026-12-20: deleting on the Mac, and its Trash.** The details screen's Delete and the edit form's Move to trash ask the shared question and move the item to the Trash. The rail's Trash lists what is there, each row saying when it went, and opens an item on the shared out-of-vault screen, whose Restore puts it back and whose Delete forever asks the same question in its permanent words. The Trash is read from the same sync as the vault, so looking at it costs one revision check. A refused delete is said inside the question, which stays open. Emptying the whole Trash is not on the Mac yet.
- **M2e, 2026-12-20: adding a 2FA code on the Mac.** The form's key field, its Digits and Period, the live code that confirms the key, the table of what a link carried and the answers moved to `deskwarden-ui/totp_form`; Windows' `totp_add` keeps its picker, screen scan, image file and webcam around them and reads the form's fields through `Deref`. The Mac opens the form from the details screen's Add 2FA row or menu, and from the edit form's one-time code card, with Cancel as its first answer. It takes a pasted key or `otpauth://` link; Save writes the item as the vault holds it then, with only its code changed, and an edit form underneath stays open holding the new code. Scanning a QR code off the screen or from a picture is not on the Mac yet; the details row says to paste the key instead.
- **M2f, 2026-12-20: Sends on the Mac.** `RestBackend` gained `read_sends`, `publish_send`, `revoke_send` and `extend_send`, which run `rest::send`'s calls on the session the backend holds, with the keys its vault read left; Windows still reaches the same calls through its process-wide login. The Mac's details screen's Share opens the shared composer, whose Create link publishes a text Send and copies its link under the clipboard's clearing; the rail's Shared row opens the shared Shared page in the list's and the pane's place, where a card's detail copies, extends and revokes (after its question). Who each Send went to is kept in `sent_history.json` beside the settings, as on Windows. Changing a Send's password, receiving a Send from a link, and people sharing are not on the Mac yet.
- **M2g, 2026-12-21: Password health on the Mac.** The rail's row counts the items with a finding and opens the shared page over the open vault; a finding opens its item, and Change password goes on to the edit form, after the master password for an item that asks again. The breach scan's card and history moved to `settings_screen/scan`, and `ScanPanel` can be handed its vault, its lookup and its history file with the click (`begin_scan_of`) as well as read them from the process. On the Mac the panel lives with the open vault, so locking stops a running scan and forgets what one found; only the counts stay, in `scan_history.json`. `main` alone names the real lookup. The page's words still point to "Preferences > Breaches", which is Settings > Security in both apps.
- **M2h, 2026-12-21: import and export on the Mac.** The wizard and the readers of other managers' files moved to `deskwarden-ui`; Windows keeps only the launcher that writes through its cache. Settings has an Import and export page. An import runs on the worker, one item at a time through `RestBackend`, holds off the idle lock, and stops after the item in hand if the vault is locked. The export is `rest::export`'s encrypted document on the backend's own session, written beside its destination in a file only this user can read and then renamed, and refused inside the app's own folder. macOS's dialogs are opened from the main queue, so their event loop never runs inside the window's; the Mac demo opens and closes a real one on every CI run.
- **M3a, 2026-12-21: the menu bar, shortcuts, leaving the Mac and opening at login.** `src/mac/desktop.rs` holds all four behind one trait, `System`: `tray-icon` and `global-hotkey` as on Windows, an `NSWorkspace` and a distributed observer, and `SMAppService`.
  - Closing the window or Cmd+W hides the app, as Cmd+H does, so the Dock icon brings it back; Quit is in the app's menu and the menu bar's.
  - Sleep and the screen lock each have their switch and follow Windows' rules, the idle switch included. The CI demo hides the real app, reports each to it and fails unless it locks while hidden.
  - Two shortcuts, in `settings.json` beside Windows' five: `open` (Control+Option+D) and `lock` (unset). Their controls moved to `deskwarden-ui/settings_screen/chords`. No default uses Cmd+Shift+F, which editors use to search a project; decide the Fill shortcut again with M5.
  - Opening at login is off until asked for, is macOS's own answer each time, and starts with no window. **Only the owner's Mac can prove a login.**
- **M5a, 2026-12-21: the Fill shortcut types a login into another app.** Control+Option+B, `settings.json`'s `picker` as on Windows, or the menu bar. The app in front is noted, this window comes forward with the logins that look like that app's (or all, or a search), and the chosen one is typed once that app is back in front.
  - Shared with Windows: which values a login offers and their plan (`core/fill_choice`), the runner that looks again before every step (`key_plan::run`), the ranking (`core/app_candidates`) and reading an address (`core/page_address`).
  - The keys go to the app's own process (`CGEventPostToPid`), so they cannot land in another app; before each step the app must still be in front with the same focused window.
  - A login that asks for the master password again asks before it is typed. Until macOS allows Accessibility the screen says where to switch it on. **An unsigned build loses that permission with every new version**, until M7 signs it.
  - CI types a login into TextEdit on each Mac and reads it back, where the machine allows typing.
- **M5b, 2026-12-21: the website in the browser decides which logins come first.** Fill reads the page's address and ranks by Bitwarden's own match rules, as on Windows.
  - From the element with the keyboard it climbs to the outermost `AXWebArea` and takes its `AXURL`, which the browser sets. Failing that it looks through the window without entering any page, so nothing a page writes can pose as the address bar, and holds the bar's text to the pages found: `document_verdict`, now in the core. A half-typed address names no website.
  - The address is never logged. CI signs in to a made-up page in real Safari and Chrome, whose title and fields claim to be another site.
- **M5c, 2026-12-21: a login can be kept for an app.** A switch under the Fill buttons, "Offer this login first in Slack", writes the app's bundle identifier on the login. That login then comes before every guess; one matched on Windows to `Slack.exe` comes next. Not in a browser, where a login has its websites, and not for an item this account may only read.
  - **A field of its own, `deskwarden:mac-apps`, not a key in `deskwarden:app-match`:** a released Windows build would drop an unknown key when it saved the match, and a login kept only for a Mac app has no executable to name. Every build hides `deskwarden:` fields and writes them back.
- **M5d, 2026-12-21: Fill is a small panel over the app.** The one window there is becomes 600 by 680 over the other app's window, on that app's screen, and gets its size and place back once it is out of sight. Closing it chooses nothing. While locked the window stays large, for the password. CI's pictures fail if the panel is not small or the size does not come back.
  - Not changed: over a full-screen app, macOS still switches to the Space this window is on.
- **M5e, 2026-12-21: in an app, each half of a login goes to its own box.** For "Username + Tab + Password" the window is gone through for its one password box and the name before it (or the one the user is in). Each is given the keyboard, looked at again, and typed into, so it no longer matters where the keyboard was. The password is typed only once its box has the keyboard.
  - **Not by setting the box's value,** as Windows does: AppKit tells an app nothing of a value set that way, so its Sign in button may stay off.
  - Typed as before from where the keyboard is: in a browser or any window with a page in it, with no password box or more than one, and where the window could not be gone through in 0.6 s.
  - CI fills in a made-up window (`sign_in_form.swift`) whose keyboard starts in the wrong box.
  - Secure input was listed next here. It stops an app from reading keys, not from typing them: CI types into Safari's password boxes. Nothing is left to say.
- **M5f, 2026-12-21: the panel is as tall as what is in it,** up to 600 by 680. Its top edge stays where it is.
- **M6a, 2026-12-21: a one-time code's QR code is read off the screens or out of a picture.** Two buttons over the key field: "Scan the screen" (macOS 14 and later, with Deskwarden's own windows left out) and "Open a picture". `scripts/mac/read_qr.swift` reads them with macOS's own detector, so no crate is added. Two different codes in sight are never chosen between. `check-qr.sh` tries both in CI.
- **M6b, 2026-12-22: a one-time code's QR code is read with the camera.** "Use the camera" beside the other two. `scripts/mac/read_camera.swift` runs it and reads the codes with AVFoundation; `src/mac/camera.rs` keeps it on only for as long as a `Camera` lives, so going back, locking and hiding the window turn it off, and with nobody taking its pictures for three seconds it turns itself off. CI's Macs have no camera, so only the refusal is tried there; the picture has to be tried on a real Mac.
- **M7b, 2026-12-22: the Mac app speaks the user's language.** macOS's own until one is chosen in Settings > General; the picker is Windows', moved to `deskwarden-ui`. `theme.rs` names macOS's faces for Greek, Chinese, Japanese and Korean, and a test in `look.rs` checks them on a Mac. The bundle lists the languages, so macOS's dialogs follow and System Settings can give the app its own. What only the Mac app says is `mac.*` in `locales/`, in every language; a test holds each to the full set. The translations are ours: a native speaker may want to change some.
- **M2l, 2026-12-22: sharing with people.** The cards, dialogs and rules are Windows' (`share_ui`), whose `begin` and `answer_dialog_with` now do the bookkeeping without the daemon. `src/mac/people.rs` does the work on the session's worker with the core's sharing engine, which the Windows daemon's routes use too. An item's SHARING card, the Share dialog with invite codes and fingerprints, people on the Shared page, and Shared with me with its box for a pasted invitation. Letting someone back in asks for the master password if anything they would get is protected. The engine's files are beside the app's others, and the fingerprint words are in the bundle's Resources.
- **M6d, 2026-12-22: the sequence builder and trying a sequence out.** A saved item's "Edit sequence" opens the shared builder over the form and hands its steps back to it. The rehearsal's samples and card are now in `deskwarden-ui`, and `src/mac/rehearsal.rs` shows them in a dialog of the Mac's own window: the made-up words go the way a real fill's do, start once the dialog's box has the keyboard, and stop before the next step once it is closed. As on Windows, its button is only in a new item's step editor; the "Test it" on the steps card is a drawing and types nothing. Also: the item page's Fill button, folder chip, Clone and the matched app's Remove.
- **M2m, 2026-12-22: an item's own picture.** One chosen on Windows or here (a file, an address or a colour, in the `deskwarden:icon` field) shows on the Mac, and the edit form's avatar menu sets, refreshes and removes it. The dialog (`icon_modal`) is now in `deskwarden-ui`. The matched app's own icon stays Windows': its file is not on the Mac. So does picking a program's file for a match.
- **M7c, 2026-12-22: the last English-only texts.** macOS's camera question, the menu bar's Quit and the news of an update are in all 36 languages. A small window no longer cuts off the line under "Add 2FA". Still Windows only: picking a program's file, and opening a matched Windows app.
- **M5h, 2026-12-22: the Fill panel does not stay behind a full-screen app.** On macOS 26 `check-full-screen.sh` once found it there: macOS had passed over the request to be in front. The window is now ordered above the other app directly, and the app asks again for up to a second and a half until it is in front.
- **M7d, 2026-12-22: ready to be signed.** Every build now runs under the hardened runtime Apple asks for, with the camera as its one entitlement, so CI tries the app under the same rules a signed one has. A release signs with the Developer ID, notarizes and staples as soon as five secrets exist; `docs/mac-signing.md` tells the owner how. That half has not run: there is no certificate yet.
- **M2n, 2026-12-22:** the list's rows wear Windows' "Shared" and "View only" tags, and a short name is whole in the edit form of a small window, on Windows too.
- **M5f, 2026-12-22: the Fill panel over a full-screen app.** While a login is chosen for an app that has the screen to itself, the window may join that app's space, which macOS allows only to an app that is not in the Dock; it is an ordinary app again once it is out of sight and the typing is over. `scripts/mac/check-full-screen.sh` tries it on CI's Macs.
- **M2k, 2026-12-22: signing in with an API key.** For accounts whose second step the app cannot do (Duo, a security key): one form with both halves of the key and the master password, from the sign-in form and from the step it cannot do. The key is not kept, so it is asked for again after a lock, and Touch ID is not set up with it. The Shared page's Change password opens the record's edit form.
- **M2j, 2026-12-22: making an item, and saving a record from a Send.** The list has Windows' `+` and its menu (`item_list::new_menu`), and Cmd+N asks what to add. The form is the shared one; a refused item keeps it open, and an item that was made but could not be read back is not made twice. The menu's last row opens the shared import form: its link must be this account's own server, and a record that replaces one of the same name is made first, then the old one goes to the Trash. A form with something typed in it now asks before another row, Esc, the Trash or a new item takes its place; before this, all of them threw the typing away.
- **M2i, 2026-12-22: live updates, and emptying the Trash.** While the vault is open and Settings > Account says so, the window holds the core's own connection to the server (`HubListener`) and reads the vault or the Sends again when it tells of a change; the interval and coming back to the window ask only while it is down. The Mac's window sleeps between frames, so the listener wakes it. The Trash has Windows' Empty trash, its question now in `deskwarden-ui`: one item at a time, up to the first refusal or a lock.
- **Hiding from screen sharing is not possible on a current macOS, 2026-12-22.** `NSWindow.sharingType = .none` is ignored by ScreenCaptureKit from macOS 15.4, and Apple says there is no public way (developer forums 792152). The Mac has no switch for it, since one would promise what does not happen.
- **M7a, 2026-12-21: the app updates itself.** Our own downloader, not Sparkle: no framework and no second signing key, with Windows' trust rules (address and SHA-256 from one asset, checked again right before use). Settings > About has the switch and the button. `release.yml` adds `-mac.dmg` for people and `-mac-update.aar` for the app; `scripts/mac/replace_app.swift` unpacks it, checks its signature, name and version, swaps it in and opens it. Once builds are signed, only the same team's are let in. `check-update.sh` tries it in CI, wrong archives included.
  - Needs the Screen Recording permission, which macOS grants only to a restarted app, and which **an unsigned build may lose with every new version**, as Accessibility is.
  - **M6 is done:** the rehearsal window is M6d, above.
  - **Left out until they work:** the rest of autofill.
  - CI keeps each Mac's `.dmg` unzipped, named with the version and the Mac.

## What will differ on macOS

- **Permissions:** Accessibility (autofill) and Screen Recording (QR from screen) are user-granted in System Settings; the app must explain and deep-link (`x-apple.systempreferences:`).
- **Secure input fields:** when an app turns on Secure Event Input (Terminal password prompts, some password fields), macOS blocks synthetic typing; Deskwarden must detect it (`IsSecureEventInputEnabled`) and fall back to copy-to-clipboard with a clear note.
- **Shortcuts** shown with ⌘/⇧/⌥; default Fill shortcut ⌘⇧F per the design's macOS variant.

## M8: macOS AutoFill (the system's own password and passkey suggestions)

Added 2026-12-16 at the owner's request. Deskwarden becomes a choice in System Settings' AutoFill list, so its logins are offered by macOS itself in Safari and in apps whose sign-in fields support AutoFill. It needs no Accessibility permission. It **adds to** M5 and does not replace it: an app that does not support AutoFill still needs M5's panels.

### What macOS allows (Apple's documentation, read 2026-12-16)

| Feature | macOS | Plan |
|---|---|---|
| Fill a username and password | extension class from 11; current request API from 14 | yes |
| Sign in with a passkey | 14 | yes |
| Create a passkey | 14 | yes |
| Fill a one-time code | 15 | yes, hidden on 14 |
| Upgrade a password to a passkey automatically | 15 | later, not in M8 |
| Save a new password from the system prompt | not available (iOS 26.2 only) | not possible; M5's save card covers it in the website edition |
| Insert any text from the vault | not available (iOS only) | not possible |

**Floor:** the extension is offered on macOS 14 and later only. Supporting the older password-only API on 11 to 13 is not worth a second code path.

### Shape

```
mac/autofill/      the extension (.appex): ASCredentialProviderViewController, a small Swift target
                   with native UI; a thin client with no vault logic and no crypto
core/passkey       new, shared: WebAuthn assertion and registration over Bitwarden's fido2Credentials
mac/               fills ASCredentialIdentityStore; answers the extension over an app-group socket
```

- **The daemon still owns the vault.** The extension asks it for one credential by item id and gets that one back. It never holds the vault key and never opens the cache.
- **The daemon checks the caller:** it accepts only a process signed by our team with the extension's bundle id.
- **Capabilities** go in `NSExtension > NSExtensionAttributes > ASCredentialProviderExtensionCapabilities`: `ProvidesPasswords`, `ProvidesPasskeys`, `ProvidesOneTimeCodes`. App and extension both carry `com.apple.developer.authentication-services.autofill-credential-provider`.
- **Suggestions** come from `ASCredentialIdentityStore`, which holds site, username and item id, never a password, code or private key. It is refilled after a sync or edit and emptied on sign-out or account switch.
- **Locked vault:** the no-UI request returns `userInteractionRequired`; macOS then shows our sheet, which unlocks with Touch ID or the master password. Items marked "master password re-prompt" always take this route.
- **Matching** uses the existing Bitwarden URI rules from `core`, including "never". A passkey matches on its relying-party id exactly as WebAuthn defines it.
- **Passkeys keep Bitwarden's own format** (ES256, P-256, PKCS#8 key, the same counter rule as the official clients), so one made here works in every Bitwarden client and the reverse.

### Slices

- **M8a: spike, before anything else.** A signed extension that fills one hard-coded password in Safari. It must answer four questions: does a Developer ID build (not only a store build) get the entitlement; can the sandboxed extension reach the daemon over the app-group socket; what happens when the daemon is not running; which of Chrome, Edge and Firefox show the suggestions. Done when the answers are written here. If the first answer is no, AutoFill exists only in the store edition.
- **M8b: passwords and codes.** Identity store, no-UI fill, the unlock sheet, the search list, one-time codes on 15 and later.
- **M8c: passkeys.** `core/passkey` first, tested on Windows against fixed WebAuthn vectors; then sign-in and creation through the extension. Creation must be proven to save on **both** back ends (`bw serve` and the built-in client); where one cannot write `fido2Credentials`, creation is not offered for that account.
  - **2026-12-22: `core/passkey` is written**, ahead of M8a because it needs no Apple account. It reads and writes Bitwarden's `fido2Credentials`, signs in, makes new ones, and picks which passkeys a website may be offered. The tests use the WebAuthn standard's own ES256 example. A passkey made here does not name its maker (an all-zero AAGUID). The built-in client finds, uses and keeps them (`rest/backend/passkeys.rs`): a count is saved before there is an answer, a new one goes into a login that has none or into a new login, and one the server drops is reported and not used. Bitwarden's apps look only at a login's first passkey, so a second is refused. Still to come after M8a: the extension that calls it, and `bw serve`.
- **M8d: setup and settings.** A first-run step that explains AutoFill and opens the right System Settings page, its on/off state in Preferences, all 35 languages.

### Tests that must exist

- Locked vault, no-UI request: returns `userInteractionRequired` and no credential.
- A re-prompt item is never filled without the prompt, even while unlocked.
- Sign-out and account switch empty the identity store.
- The identity store never receives a password, TOTP secret or passkey private key.
- A look-alike domain (`example.com.evil.net`) is never offered `example.com`'s login or passkey.
- An item deleted since the last refill fails cleanly and is dropped from the store.
- A passkey made here signs in through an official Bitwarden client, and the reverse (by hand, on a test account).

## M9: the Mac App Store edition

Added 2026-12-16 at the owner's request; it replaces the earlier "not planned here". The store requires the App Sandbox, and Apple's developer support states that the sandbox blocks the Accessibility API. So this is a second, smaller edition. **The full app still ships from our own site (M7) and stays the recommended download.**

| Feature | Website edition | Store edition |
|---|---|---|
| Vault window, generator, health, Sends, import and export | yes | yes |
| macOS AutoFill (M8): passwords, passkeys, codes | yes, if M8a confirms it | yes |
| Touch ID, menu-bar icon, hotkey to open the vault | yes | yes |
| Autofill panels in apps without AutoFill support (M5) | yes | no: needs Accessibility |
| Typing sequences, save-login card | yes | no: same reason |
| QR from screen | yes | left out of the first version: a second sensitive permission for review |
| QR from webcam or image file | yes | yes |
| Accounts that run on `bw serve` | yes | no: see below |
| Local API service | yes | no |
| Updates | our updater | the App Store only |

Posting keystrokes without Accessibility may work in a sandbox, but developer reports conflict and at least one such app was rejected under guideline 2.4.5. This edition does not try it.

### The blocker: bitwarden.com and bitwarden.eu accounts

Today those accounts use the official `bw` program as their vault. A sandboxed app cannot run a `bw` the user installed, and guideline 2.4.5(iv) forbids downloading one. Without a fix the store edition would serve **self-hosted servers only**, which is too small a product to list. In order of preference:

1. **Let the built-in client serve bitwarden.com and .eu.** It already signs in to them and does the sync and decryption for self-hosted servers. It needs validation on a real cloud test account. This also helps Windows: no `bw` download, and it removes the same limit from the Microsoft Store edition.
2. **Ship `bw` inside the app**, signed with inherited sandbox rights. Much larger, and unproven in the sandbox.

**M9 does not start until option 1 is done or option 2 is proven.**

### Rules it must meet (App Review guidelines, read 2026-12-16)

- **Sandboxed (2.4.5 i):** entitlements limited to outgoing network, user-selected files, camera, the app group, keychain group and AutoFill.
- **Nothing added after review (2.4.5 iv, 2.5.2):** no `bw` download, no self-updater. The existing `store` cargo feature already turns both off.
- **No running on after Quit, and no login item, without consent (2.4.5 iii):** both off by default, each with its own plain question.
- **Updates through the store only (2.4.5 vii).**
- **Account deletion (5.1.1 v):** required only if the app lets people create an account. Sign-up stays on the server's own web page.
- **Licence:** Deskwarden is AGPL-3.0, and the App Store's terms are widely held to conflict with the GPL family. The owner holds the copyright on Deskwarden's own code and can add a store exception. Before submission, confirm there are no outside contributions without consent and no GPL-family dependency.
- **Name and listing:** "for Bitwarden" only as a compatibility statement, no Bitwarden logo, as in the Microsoft listing.

### Slices

- **M9a: the sandboxed build.** `store` gains its macOS meaning; M5's traits report "not in this edition", and their settings and first-run steps are **absent**, not greyed out. Own bundle id, so both editions can be installed together. Tests: the store build contains no Accessibility or event-posting call, and its entitlements equal the list above.
- **M9b: package and listing.** Signed `.pkg` from CI, TestFlight, privacy answers, screenshots, review notes with a demo account, and text that says plainly what this edition leaves out. **The owner submits**; nothing is uploaded by an agent.

## Estimate

M0–M1 are the bulk of the risk (moving ~166k lines into crates without changing behaviour); M2–M7 are new code of roughly 15–25k lines. Budget in slices of the 1.0 kind: M0 2, M1 4, M2 2, M3 2, M4 1, M5 3, M6 1, M7 2 = 17 slices for the website edition. M8 adds 4 and M9 adds 2, for **23 in all**, not counting the built-in client's bitwarden.com work, which is its own project.

**Order:** M0 to M7, then M8, then M9. The M8a spike is worth doing as early as M2, because its answers can change M7's signing setup. Validating the built-in client on bitwarden.com needs no Mac and can start at any time.

## Open decisions for the owner

1. Updater on macOS: Sparkle 2 (standard, adds a framework) or the own downloader.
2. ~~Whether a store build is wanted~~ Decided 2026-12-16: yes, planned as M9.
3. Apple Developer Program account ($99/year) for signing and notarization: required for any distribution macOS will open without warnings, and for M8 and M9.
4. bitwarden.com in the store edition: built-in client (recommended) or a bundled `bw`.
5. Whether suggestions appear while the vault is locked. macOS keeps the sites and usernames (no passwords) in our app's container for this. Recommended: on, with a switch, because without it AutoFill shows nothing until you unlock.
6. A store exception to the AGPL licence: only the owner can grant it.
7. A Mac to test on, running macOS 15 or later: Touch ID, the permissions and AutoFill cannot be proven on CI.

## Sources for M8 and M9

- [ASCredentialProviderViewController](https://developer.apple.com/documentation/authenticationservices/ascredentialproviderviewcontroller) and its [capability keys](https://developer.apple.com/documentation/bundleresources/information-property-list/nsextension/nsextensionattributes/ascredentialproviderextensioncapabilities)
- [AutoFill entitlement](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.authentication-services.autofill-credential-provider) (does not say whether Developer ID builds get it, hence M8a)
- [App Review guidelines](https://developer.apple.com/app-store/review/guidelines/)
- Apple developer forums: [Accessibility in the sandbox](https://developer.apple.com/forums/thread/749494), [a 2.4.5 rejection for posting events](https://developer.apple.com/forums/thread/820594)
